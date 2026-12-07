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
    /// 智能体向用户提问。
    UserInputRequest { request_id: Value, questions: Vec<String> },
    /// 其它未专门支持的服务端请求（界面显示原文并拒绝）。
    OtherRequest { request_id: Value, method: String },
    /// 服务端错误。
    Error(String),
    /// 连接断开 / 子进程退出（附诊断信息）。
    Disconnected(String),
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
    fn agent_kind_serde_roundtrip_and_default() {
        assert_eq!(AgentKind::default(), AgentKind::Codex);
        let json = serde_json::to_string(&AgentKind::Opencode).unwrap();
        assert_eq!(json, "\"opencode\"");
        assert_eq!(serde_json::from_str::<AgentKind>(&json).unwrap(), AgentKind::Opencode);
        assert_eq!(serde_json::from_str::<AgentKind>("\"codex\"").unwrap(), AgentKind::Codex);
    }
}