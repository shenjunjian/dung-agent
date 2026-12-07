//! 多智能体后端抽象（借鉴 wu/crates/agent_harness 的 Harness trait 设计）：
//! - [`AgentKind`]：用户可选的智能体（codex-cli / opencode-cli），持久化在设置中；
//! - [`AgentEvent`]：统一事件流，UI（grillMe / ReBuild）只面向它编程；
//! - [`AgentClient`]：按 AgentKind 分发到具体客户端，接口对齐
//!   「建会话 → 发一轮消息 → 收事件 → 回审批 → 中断 → 关闭」的最小契约。
//!
//! 各后端协议差异封装在自己的模块里：
//! - codex：`codex app-server` stdio JSON-RPC（见 [`codex`]）；
//! - opencode：私有 `opencode serve` 本地 HTTP + SSE（见 [`opencode`]）。

pub mod codex;
pub mod opencode;
mod runtime;

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;

pub use runtime::SharedRuntime;

/// 用户可选的智能体后端。默认 codex（兼容既有 settings.json）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    #[default]
    Codex,
    Opencode,
}

impl AgentKind {
    /// 界面显示名。
    pub fn label(&self) -> &'static str {
        match self {
            Self::Codex => "codex-cli",
            Self::Opencode => "opencode-cli",
        }
    }
}

/// 会话工作模式：grill 只读拷问；rebuild 需要写盘。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionMode {
    /// 只读（grill 阶段不写盘，落盘由应用自己完成）。
    ReadOnly,
    /// 可写工作区（ReBuild 重建代码）。
    WorkspaceWrite,
}

/// 智能体向用户提出的一个问题（结构化，便于按 id 精确回答）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentQuestion {
    /// 协议侧的问题 id（codex question.id / opencode field.key）：回答必须按它映射。
    pub id: String,
    /// 问题正文（界面显示）。
    pub text: String,
    /// 可选项 label（无选项时为空，用户自由输入）。
    pub options: Vec<String>,
}

/// 对服务端请求（审批/提问）的统一回复。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestReply {
    /// 允许（codex: accept；opencode: once）。
    Accept,
    /// 拒绝（codex: decline；opencode: reject）。
    Decline,
    /// 跳过提问（不回答，让服务端继续；codex 回空 answers）。
    Dismiss,
}

/// 统一事件流：两个后端的协议事件都归一化到这里，UI 不感知后端差异。
#[derive(Debug, Clone)]
pub enum AgentEvent {
    /// 流式助手消息增量。item_id 切换时应另起一条消息。
    MessageDelta { item_id: String, delta: String },
    /// 一条助手消息完整结束（codex item/completed；opencode text.ended）。
    MessageCompleted { item_id: String, text: String },
    /// 一次命令执行结束（进度展示用）。
    CommandExecuted { command: String, status: String },
    /// 文件变更（进度展示用）。
    FileChanged { paths: Vec<String> },
    /// 本轮 turn 完成。
    TurnCompleted,
    /// 请求用户审批（命令执行 / 权限），界面显示后回 [`RequestReply`]。
    ApprovalRequest { request_id: Value, description: String },
    /// 智能体向用户提问。questions 带协议 id，回答须经 [`AgentClient::answer_questions`]。
    UserInputRequest { request_id: Value, questions: Vec<AgentQuestion> },
    /// 其它未专门支持的服务端请求（界面显示原文并拒绝）。
    OtherRequest { request_id: Value, method: String },
    /// 服务端错误。
    Error(String),
    /// 连接断开 / 子进程退出（附诊断信息）。
    Disconnected(String),
}

/// 把用户的一段自由回答分配给各个问题（纯函数，便于单测）。
///
/// 界面只有一个输入框，用户一句话往往同时回答本轮全部问题（如
/// 「id 为 login_container，名称为登录模块容器」）。因此把完整回答
/// 交给每个问题，由 AI 自行提取——绝不只给第一个问题而让其余拿空答案，
/// 那正是「AI 重复追问」的成因。空回答返回空表（调用方应改用 Dismiss）。
pub fn answers_for_questions(
    questions: &[AgentQuestion],
    answer_text: &str,
) -> Vec<(String, Vec<String>)> {
    let text = answer_text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    questions
        .iter()
        .map(|q| (q.id.clone(), vec![text.to_string()]))
        .collect()
}

/// 客户端句柄：clone 后可在任意线程发送请求。
#[derive(Clone)]
pub enum AgentClient {
    Codex(codex::CodexClient),
    Opencode(opencode::OpencodeClient),
}

impl AgentClient {
    /// 按智能体类型拉起后端进程。调用方负责把 events 接收端桥接到 gpui。
    pub fn spawn(
        kind: AgentKind,
        cwd: Option<&Path>,
    ) -> std::io::Result<(Self, mpsc::UnboundedReceiver<AgentEvent>)> {
        match kind {
            AgentKind::Codex => {
                let (client, rx) = codex::CodexClient::spawn("codex", cwd)?;
                let (tx, out) = mpsc::unbounded_channel();
                // 协议事件 → 统一事件的转发泵（活在客户端自己的 runtime 上）。
                drop(client.run(move |_c| async move {
                    let mut rx = rx;
                    while let Some(event) = rx.recv().await {
                        let done = matches!(event, codex::CodexEvent::Disconnected(_));
                        for unified in codex::to_agent_events(event) {
                            if tx.send(unified).is_err() {
                                return;
                            }
                        }
                        if done {
                            break;
                        }
                    }
                }));
                Ok((Self::Codex(client), out))
            }
            AgentKind::Opencode => {
                let (client, rx) = opencode::OpencodeClient::spawn(cwd)?;
                Ok((Self::Opencode(client), rx))
            }
        }
    }

    /// 在客户端自己的 tokio runtime 上执行异步操作（gpui 侧调用，
    /// 返回的 future 可在任意 executor 上 await）。
    pub fn run<F, Fut, R>(&self, f: F) -> tokio::task::JoinHandle<R>
    where
        F: FnOnce(Self) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        match self {
            Self::Codex(c) => c.run(move |c| f(Self::Codex(c))),
            Self::Opencode(c) => c.run(move |c| f(Self::Opencode(c))),
        }
    }

    /// 握手 + 建会话，返回会话 id（codex threadId / opencode sessionID）。
    pub async fn start_session(&self, cwd: &Path, mode: SessionMode) -> Result<String, String> {
        match self {
            Self::Codex(c) => {
                c.initialize().await?;
                // 挂载应用本地 skills（exe 旁 skills/ 目录，ADR-0006）：
                // initialize 之后、thread/start 之前。codex 根扫描递归
                // （MAX_SCAN_DEPTH=6），单根即覆盖 ui-ux-pro 嵌套子技能。
                // 缺目录跳过；旧版 codex 无 skills/extraRoots/set 时仅警告，
                // 会话照常继续（退回依赖用户环境安装的 skill）。
                if let Some(root) = crate::data::local_skills::resolve_skills_dir() {
                    if let Err(e) = c.set_extra_skill_roots(&[root]).await {
                        eprintln!("本地 skills 挂载失败（旧版 codex 可能不支持）: {e}");
                    }
                }
                match mode {
                    SessionMode::ReadOnly => c.start_thread(cwd).await,
                    SessionMode::WorkspaceWrite => c.start_thread_write(cwd).await,
                }
            }
            Self::Opencode(c) => c.start_session(cwd, mode).await,
        }
    }

    /// 发送一轮用户消息（多轮对话复用同一会话 id）。
    pub async fn start_turn(&self, session_id: &str, text: &str) -> Result<(), String> {
        match self {
            Self::Codex(c) => c.start_turn(session_id, text).await.map(|_| ()),
            Self::Opencode(c) => c.start_turn(session_id, text).await,
        }
    }

    /// 中断当前 turn。
    pub async fn interrupt(&self, session_id: &str) -> Result<(), String> {
        match self {
            Self::Codex(c) => c.interrupt(session_id).await,
            Self::Opencode(c) => c.interrupt(session_id).await,
        }
    }

    /// 回复服务端请求（审批/提问）。
    pub async fn respond(&self, request_id: Value, reply: RequestReply) -> Result<(), String> {
        match self {
            Self::Codex(c) => c.respond_reply(request_id, reply).await,
            Self::Opencode(c) => c.respond_reply(request_id, reply).await,
        }
    }

    /// 真实回答智能体的提问（`UserInputRequest`）。
    ///
    /// 不能用 [`Self::respond`] 代替：审批的 accept/decline 在提问语义下
    /// 会让服务端拿到空答案（codex 反序列化失败回空 answers；opencode
    /// DELETE form 等于取消提问），AI 收不到内容就会重复问同一个问题。
    /// `answers` 按 [`AgentQuestion::id`] 对齐，缺省的问题回空列表。
    pub async fn answer_questions(
        &self,
        request_id: Value,
        questions: &[AgentQuestion],
        answer_text: &str,
    ) -> Result<(), String> {
        let answers = answers_for_questions(questions, answer_text);
        match self {
            Self::Codex(c) => c.respond_user_input(request_id, answers).await,
            Self::Opencode(c) => c.reply_question(request_id, questions, answers).await,
        }
    }

    /// 关闭后端进程。
    pub fn shutdown(&self) {
        match self {
            Self::Codex(c) => c.shutdown(),
            Self::Opencode(c) => c.shutdown(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_cover_every_question_so_none_gets_empty() {
        let qs = vec![
            AgentQuestion { id: "module_id".into(), text: "id？".into(), options: vec![] },
            AgentQuestion { id: "module_name".into(), text: "名称？".into(), options: vec![] },
        ];
        let answer = "id为 login_container, 名称为：登录模块容器";
        let got = answers_for_questions(&qs, answer);
        // 两个问题都必须拿到内容：只答第一个会让 AI 重复追问名称。
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, "module_id");
        assert_eq!(got[1].0, "module_name");
        assert!(got.iter().all(|(_, v)| v == &vec![answer.to_string()]));
        // 空白回答 → 空表（调用方改用 Dismiss，不提交空答案）。
        assert!(answers_for_questions(&qs, "   ").is_empty());
        assert!(answers_for_questions(&[], answer).is_empty());
    }

    #[test]
    fn agent_kind_serde_roundtrip_and_default() {
        assert_eq!(AgentKind::default(), AgentKind::Codex);
        let json = serde_json::to_string(&AgentKind::Opencode).unwrap();
        assert_eq!(json, "\"opencode\"");
        assert_eq!(serde_json::from_str::<AgentKind>(&json).unwrap(), AgentKind::Opencode);
        assert_eq!(serde_json::from_str::<AgentKind>("\"codex\"").unwrap(), AgentKind::Codex);
    }
}