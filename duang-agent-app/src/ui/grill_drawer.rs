//! Grill Me 抽屉（对照 ui1 grill-drawer）：
//! codex 多轮追问 → 流式聊天 → 收敛后写 AGENTS.md/duang.json → 意图 commit → 询问是否立即开发。
//!
//! 收敛判定：助手输出含 `MODULE_NAME:` 行（追问模板约定的收敛标记）。
//! 落盘由应用自己完成（grill 会话 sandbox 只读），commit 仅意图文件。

use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::text::markdown;
use gpui_kit::component::{Icon};
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::agent::{AgentClient, AgentEvent, AgentKind, AgentQuestion, RequestReply, SessionMode};
use crate::data::{settings, ModuleKind};
use crate::grill;
use crate::ui::theme::tokens;

/// 抽屉打开时传入的模块上下文。
#[derive(Clone)]
pub struct GrillContext {
    pub project_root: PathBuf,
    pub module_id: String,
    pub module_name: Option<String>,
    pub module_path: String,
    pub kind: ModuleKind,
    pub current_spec: String,
    /// Some(父模块路径) 表示新建草稿：id 为占位，需 Grill 确认后创建文件夹并入图。
    pub new_parent_path: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// 正在连接 codex / 等待回复。
    Connecting,
    /// 等待用户回答。
    WaitingUser,
    /// 等待助手回复（流式中）。
    WaitingAgent,
    /// 已收敛，等待用户确认写入。
    Converged,
    /// 已写入并 commit。
    Persisted,
}

#[derive(Clone)]
struct ChatMsg {
    role: Role,
    text: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    User,
    Agent,
    System,
}

pub struct GrillDrawer {
    pub open: bool,
    /// 用户在「是否立即进入开发」中点了立即开发：工作台消费后打开 ReBuild。
    pub rebuild_requested: Option<GrillContext>,
    /// 草稿已转正（落盘成功）：(占位 id, 确认后的新 id)，工作台消费后切换选中并移除草稿。
    pub finalized_draft: Option<(String, String)>,
    /// 草稿会话被放弃（未落盘即关闭）：占位 id，工作台消费后移除草稿。
    pub abandoned_draft: Option<String>,
    ctx: Option<GrillContext>,
    client: Option<AgentClient>,
    /// 本会话使用的智能体（start 时从设置读取，重连沿用）。
    agent: crate::agent::AgentKind,
    thread_id: Option<String>,
    phase: Phase,
    messages: Vec<ChatMsg>,
    /// 当前流式中的助手消息下标。
    streaming_ix: Option<usize>,
    /// 当前流式消息对应的 codex itemId：item 切换时另起新消息，
    /// 避免多条 agentMessage 混写或留下空块。
    streaming_item_id: Option<String>,
    /// 本轮 turn 开始时的消息下标：TurnCompleted 汇总这之后的助手消息。
    turn_start_ix: usize,
    /// 会话代号：每次 start() 递增，用于丢弃旧会话的排队事件。
    generation: u64,
    /// 自动重连尝试次数（TurnCompleted 成功后归零）。
    reconnect_attempts: u32,
    /// 连接已断开：下次发送时自动重连并携带对话历史重放。
    disconnected: bool,
    /// 最近一次已发送但尚未得到回复的用户消息（断线重放/手动重发用）。
    last_user_answer: Option<String>,
    /// 收敛后的完整助手输出（用于提取 spec 与 name）。
    converged_output: String,
    final_spec: String,
    confirmed_name: Option<String>,
    /// 新建草稿收敛后确认的模块 id（MODULE_ID 行）。
    confirmed_id: Option<String>,
    commit_note: String,
    input: Entity<InputState>,
    /// codex 审批请求（request_id, 显示文本）。仅命令/权限类，回 accept/decline。
    pending_request: Option<(Value, String)>,
    /// 智能体的提问（request_id, 结构化问题）。必须按问题 id 真实回答，
    /// 不能当审批处理：回 accept/decline 会让 AI 拿到空答案并重复追问。
    pending_question: Option<(Value, Vec<AgentQuestion>)>,
    /// 已收进对话但尚未发出的用户回答（AI 仍在回复中时排队，本轮结束自动发送）。
    queued_answer: Option<String>,
    error: Option<String>,
    focus_handle: FocusHandle,
}

impl GrillDrawer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入你的回答…")
        });
        cx.subscribe(&input, |_this, _input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        Self {
            open: false,
            rebuild_requested: None,
            finalized_draft: None,
            abandoned_draft: None,
            ctx: None,
            client: None,
            agent: crate::agent::AgentKind::default(),
            thread_id: None,
            phase: Phase::Connecting,
            messages: Vec::new(),
            streaming_ix: None,
            streaming_item_id: None,
            turn_start_ix: 0,
            generation: 0,
            reconnect_attempts: 0,
            disconnected: false,
            last_user_answer: None,
            converged_output: String::new(),
            final_spec: String::new(),
            confirmed_name: None,
            confirmed_id: None,
            commit_note: String::new(),
            input,
            pending_request: None,
            pending_question: None,
            queued_answer: None,
            error: None,
            focus_handle: cx.focus_handle(),
        }
    }

    /// 打开抽屉并启动 grill 会话。
    pub fn start(&mut self, ctx: GrillContext, cx: &mut Context<Self>) {
        // 同一模块的会话正在进行：忽略重复 start，保住多轮对话历史。
        // 重开同一模块应当继续追问，而不是清空历史让 AI 从头再问一遍。
        if self.open
            && self.ctx.as_ref().is_some_and(|c| {
                c.module_id == ctx.module_id && c.project_root == ctx.project_root
            })
        {
            return;
        }
        self.close_inner();
        self.open = true;
        self.ctx = Some(ctx.clone());
        self.phase = Phase::Connecting;
        self.messages.clear();
        self.error = None;
        self.commit_note.clear();
        self.reconnect_attempts = 0;
        self.disconnected = false;
        self.last_user_answer = None;
        self.messages.push(ChatMsg {
            role: Role::System,
            text: format!("正在连接 {}，对模块「{}」开始意图拷问…",
                settings::load_settings().agent.label(),
                ctx.module_name.as_deref().unwrap_or(&ctx.module_id)),
        });
        cx.notify();

        // 握手 + 起线程 + 首轮追问。
        let first_prompt = grill::build_grill_prompt(
            ctx.kind,
            &ctx.module_id,
            ctx.module_name.as_deref(),
            &ctx.current_spec,
            if ctx.new_parent_path.is_some() {
                "这是一个新建的空白模块。请先确认模块 id（文件夹名）与模块名称，再逐项追问。"
            } else {
                "请开始拷问我的意图。先确认模块名称，再逐项追问。"
            },
            None,
            ctx.new_parent_path.as_deref(),
        );
        self.spawn_session(first_prompt, cx);
    }

    /// 拉起智能体会话并发送首轮 prompt（start 与断线重连共用）。
    /// 每次调用递增 generation：旧会话的排队事件（含 Disconnected）一律丢弃。
    /// spawn 可能阻塞（opencode serve 健康等待），整体放后台执行器。
    fn spawn_session(&mut self, first_prompt: String, cx: &mut Context<Self>) {
        let Some(ctx) = self.ctx.clone() else { return };
        self.agent = settings::load_settings().agent;
        self.generation += 1;
        let generation = self.generation;
        let agent = self.agent;
        let root = ctx.project_root.clone();
        let weak = cx.weak_entity();
        cx.spawn(async move |this, cx| {
            // opencode 无 extraRoots 协议：首轮 prompt 附加本地 skill 绝对路径
            // 清单（ADR-0006）；codex 已在 start_session 挂载，不重复附加。
            // 扫描放在后台 executor，不占 gpui 主线程。start 与重连共用此处。
            let mut first_prompt = first_prompt;
            if agent == AgentKind::Opencode {
                first_prompt.push_str(&crate::data::local_skills::local_skills_prompt());
            }
            let spawn_root = root.clone();
            let spawned = cx
                .background_spawn(async move { AgentClient::spawn(agent, Some(&spawn_root)) })
                .await;
            let Ok((client, rx)) = spawned else {
                let _ = weak.update(cx, |this, cx| {
                    if this.generation != generation {
                        return;
                    }
                    this.error = Some(format!(
                        "无法启动 {}（请确认本机已安装并在设置中检测通过）",
                        agent.label()
                    ));
                    cx.notify();
                });
                return;
            };
            let Some(handle) = this
                .update(cx, |this, cx| {
                    if this.generation != generation {
                        client.shutdown();
                        return None; // 会话已被关闭/重启：丢弃
                    }
                    this.client = Some(client.clone());
                    this.pump_events(rx, generation, cx);
                    Some(client.run(move |c| async move {
                        let thread_id = c.start_session(&root, SessionMode::WorkspaceWrite).await?;
                        c.start_turn(&thread_id, &first_prompt).await?;
                        Ok::<String, String>(thread_id)
                    }))
                })
                .ok()
                .flatten()
            else {
                return;
            };
            let result = handle.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |this, cx| {
                if this.generation != generation {
                    return; // 旧会话的启动结果：丢弃
                }
                match result {
                    Ok(thread_id) => {
                        this.thread_id = Some(thread_id);
                        this.phase = Phase::WaitingAgent;
                        // 不预置空消息：首个 delta 到达时再创建，避免空白块。
                        this.turn_start_ix = this.messages.len();
                    }
                    Err(e) => {
                        this.error = Some(format!("grill 会话启动失败: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 把智能体事件通道桥接到 gpui 主循环。
    /// generation：会话代号。start() 每次递增，旧 pump 醒来发现代号不匹配即退出，
    /// 避免旧会话的排队事件（Disconnected 等）污染新会话。
    fn pump_events(
        &mut self,
        mut rx: mpsc::UnboundedReceiver<AgentEvent>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            while let Some(event) = rx.recv().await {
                let done = matches!(event, AgentEvent::Disconnected(_));
                let _ = this.update(cx, |this, cx| {
                    if this.generation != generation {
                        return; // 旧会话事件：丢弃
                    }
                    this.handle_event(event, cx);
                    cx.notify();
                });
                let stale = this
                    .update(cx, |this, _| this.generation != generation)
                    .unwrap_or(true);
                if done || stale {
                    break;
                }
            }
        })
        .detach();
    }

    fn handle_event(&mut self, event: AgentEvent, cx: &mut Context<Self>) {
        match event {
            AgentEvent::MessageDelta { item_id, delta } => {
                // item 切换（一轮里 codex 可能输出多条 agentMessage）→ 另起新消息，
                // 不再把不同 item 的文本混写进同一条。
                let same_item = self.streaming_ix.is_some()
                    && self.streaming_item_id.as_deref() == Some(item_id.as_str());
                if !same_item {
                    self.messages.push(ChatMsg { role: Role::Agent, text: String::new() });
                    self.streaming_ix = Some(self.messages.len() - 1);
                    self.streaming_item_id = Some(item_id);
                }
                if let Some(ix) = self.streaming_ix
                    && let Some(msg) = self.messages.get_mut(ix) {
                        msg.text.push_str(&delta);
                    }
            }
            AgentEvent::TurnCompleted => {
                // 本轮完整收到回复：连接健康，重置重连计数与待重放消息。
                self.reconnect_attempts = 0;
                self.last_user_answer = None;
                self.disconnected = false;
                // 汇总本轮所有助手消息（可能分多个 item），而非只看最后一条。
                let output = self.messages[self.turn_start_ix.min(self.messages.len())..]
                    .iter()
                    .filter(|m| m.role == Role::Agent)
                    .map(|m| m.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                self.streaming_ix = None;
                self.streaming_item_id = None;
                // 清理本轮遗留的空消息（无 delta 的占位块）。
                self.messages.retain(|m| m.role != Role::Agent || !m.text.trim().is_empty());
                let is_draft = self.ctx.as_ref().is_some_and(|c| c.new_parent_path.is_some());
                let confirmed_name = grill::extract_confirmed_name(&output);
                let confirmed_id = if is_draft {
                    grill::extract_confirmed_id(&output)
                } else {
                    None
                };
                // 草稿必须同时确认名称与合法 id 才算收敛。
                let converged = confirmed_name.is_some() && (!is_draft || confirmed_id.is_some());
                if converged {
                    // 收敛：AI 已在可写会话中落盘。预览以磁盘为准（AI 的实际产出），
                    // 读不到才退回从回复正文提取，避免预览与磁盘不一致。
                    self.converged_output = output;
                    self.confirmed_name = confirmed_name;
                    self.confirmed_id = confirmed_id;
                    self.final_spec = self
                        .read_persisted_spec()
                        .unwrap_or_else(|| grill::extract_final_spec(&self.converged_output));
                    self.phase = Phase::Converged;
                } else if self.phase == Phase::WaitingAgent {
                    self.phase = Phase::WaitingUser;
                }
                // 本轮结束：把排队的用户回答补发出去（AI 回复期间用户已输入的内容）。
                if self.phase == Phase::WaitingUser
                    && let Some(queued) = self.queued_answer.take() {
                        self.flush_queued(queued, cx);
                    }
            }
            AgentEvent::MessageCompleted { item_id, text } => {
                // 无 delta 只有完整文本的后端/路径：补进对应消息（避免空块）。
                if !text.trim().is_empty() {
                    let same_item = self.streaming_ix.is_some()
                        && self.streaming_item_id.as_deref() == Some(item_id.as_str());
                    if !same_item {
                        self.messages.push(ChatMsg { role: Role::Agent, text: String::new() });
                        self.streaming_ix = Some(self.messages.len() - 1);
                        self.streaming_item_id = Some(item_id);
                    }
                    if let Some(ix) = self.streaming_ix
                        && let Some(msg) = self.messages.get_mut(ix)
                        && msg.text.trim().is_empty() {
                            msg.text = text;
                        }
                }
            }
            AgentEvent::CommandExecuted { command, .. } => {
                // 命令执行过程项：摘要显示（grill 只读会话通常很少）。
                self.messages.push(ChatMsg {
                    role: Role::System,
                    text: format!("⚙ 执行命令: {command}"),
                });
            }
            AgentEvent::FileChanged { .. } => {}
            AgentEvent::ApprovalRequest { request_id, description } => {
                self.pending_request = Some((request_id, description));
            }
            AgentEvent::UserInputRequest { request_id, questions } => {
                // 提问 ≠ 审批：记下来等用户输入，按问题 id 真实回答。
                // 同时把问题写进对话流，用户能看到 AI 到底问了什么。
                let text = if questions.is_empty() {
                    "智能体向你提问".to_string()
                } else {
                    questions
                        .iter()
                        .map(|q| q.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                if !questions.is_empty() {
                    self.messages.push(ChatMsg { role: Role::Agent, text: text.clone() });
                }
                self.pending_question = Some((request_id, questions));
                // 等用户回答：输入框必须可用，否则回复无处可去。
                self.streaming_ix = None;
                self.streaming_item_id = None;
                self.phase = Phase::WaitingUser;
            }
            AgentEvent::OtherRequest { request_id, method } => {
                // 未专门支持的请求：显示并拒绝，避免会话卡死。
                if let Some(client) = &self.client {
                    let c = client.clone();
                    drop(c.run(move |c| async move {
                        let _ = c.respond(request_id, RequestReply::Decline).await;
                    }));
                }
                self.messages.push(ChatMsg {
                    role: Role::System,
                    text: format!("（已自动拒绝未支持的请求: {method}）"),
                });
            }
            AgentEvent::Error(msg) => {
                self.error = Some(msg);
            }
            AgentEvent::Disconnected(reason) => {
                if self.open && self.phase != Phase::Persisted {
                    self.error = Some(reason);
                    self.disconnected = true;
                    self.streaming_ix = None;
                    self.streaming_item_id = None;
                    // 正在等 AI 回复时断开：自动重连重放（有限次数）。
                    // 等用户输入时断开：不自动重连，用户下次发送时携带历史重连。
                    if self.phase == Phase::WaitingAgent && self.reconnect_attempts < 2 {
                        self.reconnect_attempts += 1;
                        self.messages.push(ChatMsg {
                            role: Role::System,
                            text: format!("连接中断，正在自动重连（第 {} 次）…", self.reconnect_attempts),
                        });
                        self.reconnect(cx);
                    } else {
                        self.phase = Phase::WaitingUser;
                        self.messages.push(ChatMsg {
                            role: Role::System,
                            text: "连接已断开。直接发送消息即可自动重连并继续对话。".into(),
                        });
                    }
                }
            }
        }
        let _ = cx;
    }

    /// 断线重连：用对话历史 + 待重放的用户回答重建会话。
    /// 新 thread 是全新上下文，必须把已有问答带回去，AI 才能接着追问。
    fn reconnect(&mut self, cx: &mut Context<Self>) {
        let Some(ctx) = self.ctx.clone() else { return };
        if let Some(client) = self.client.take() {
            client.shutdown();
        }
        // 旧 thread 的待答提问/审批随会话作废：新 thread 会重新提问，
        // 留着它们会让下一次发送把答案投给已失效的 request_id。
        self.pending_question = None;
        self.pending_request = None;
        self.thread_id = None;
        self.phase = Phase::Connecting;
        let mut prompt = grill::build_grill_prompt(
            ctx.kind,
            &ctx.module_id,
            ctx.module_name.as_deref(),
            &ctx.current_spec,
            "（连接中断后重建会话。以下是此前对话记录，请从中断处继续，不要重复已确认的问题。）",
            None,
            ctx.new_parent_path.as_deref(),
        );
        // 对话历史（只带用户/AI 消息，系统提示不进上下文）。
        // 待重放的用户回答已在 messages 里，随历史一并带回，不重复附加。
        let history: Vec<String> = self
            .messages
            .iter()
            .filter(|m| m.role != Role::System && !m.text.trim().is_empty())
            .map(|m| {
                let who = if m.role == Role::User { "用户" } else { "AI" };
                format!("{who}: {}", m.text)
            })
            .collect();
        if !history.is_empty() {
            prompt.push_str("\n\n## 此前对话记录\n");
            prompt.push_str(&history.join("\n\n"));
            prompt.push_str(
                "\n\n若记录最后一条是用户消息，说明该回答尚未处理：请据此继续追问或收敛，不要重复已确认的问题。",
            );
        }
        self.spawn_session(prompt, cx);
    }

    /// 发送用户回答。
    ///
    /// 三条路径，缺一不可（旧实现只认 WaitingUser，其余一律静默 return，
    /// 用户输入被丢弃且毫无提示，看起来就是「回复丢失、AI 重复追问」）：
    /// 1. 有待答提问 → 按问题 id 真实回答（不是 accept/decline）；
    /// 2. AI 仍在回复 → 收进对话并排队，本轮 TurnCompleted 后自动补发；
    /// 3. 正常等待用户 → 新一轮 turn；断线则携历史重连重放。
    fn send_answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        if text.trim().is_empty() || !self.open {
            return;
        }
        // 已收敛/已落盘：不再接受追问回答，避免污染已确认的结果。
        if matches!(self.phase, Phase::Converged | Phase::Persisted) {
            return;
        }
        self.messages.push(ChatMsg { role: Role::User, text: text.clone() });
        self.last_user_answer = Some(text.clone());
        self.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });

        // 路径 1：AI 通过 requestUserInput / question 表单在等答案。
        if let Some((request_id, questions)) = self.pending_question.take() {
            let Some(client) = self.client.clone() else {
                self.error = Some("连接已断开，无法提交回答。请再发送一次以重连。".into());
                self.disconnected = true;
                self.phase = Phase::WaitingUser;
                cx.notify();
                return;
            };
            self.turn_start_ix = self.messages.len();
            self.streaming_ix = None;
            self.streaming_item_id = None;
            self.phase = Phase::WaitingAgent;
            let generation = self.generation;
            let weak = cx.weak_entity();
            let handle = client.run(move |c| async move {
                c.answer_questions(request_id, &questions, &text).await
            });
            cx.spawn(async move |_this, cx| {
                if let Err(e) = handle.await.map_err(|e| e.to_string()).and_then(|r| r) {
                    let _ = weak.update(cx, |this, cx| {
                        if this.generation != generation {
                            return;
                        }
                        this.error = Some(format!("回答提交失败: {e}"));
                        this.phase = Phase::WaitingUser;
                        cx.notify();
                    });
                }
            })
            .detach();
            cx.notify();
            return;
        }

        // 路径 2：AI 正在回复（含连接中）。排队而不是丢弃。
        if self.phase != Phase::WaitingUser {
            self.queued_answer = Some(text);
            self.messages.push(ChatMsg {
                role: Role::System,
                text: "AI 正在回复，你的回答已记录，本轮结束后自动发送。".into(),
            });
            cx.notify();
            return;
        }

        // 路径 3：正常新一轮 turn。
        self.turn_start_ix = self.messages.len();
        self.streaming_ix = None;
        self.streaming_item_id = None;
        // 连接已断开：重连（历史 + 本次回答已入 messages，reconnect 一并带走）。
        if self.disconnected || self.client.is_none() || self.thread_id.is_none() {
            self.messages.push(ChatMsg {
                role: Role::System,
                text: format!("正在重连 {} 并发送你的回答…", self.agent.label()),
            });
            self.reconnect(cx);
            cx.notify();
            return;
        }
        let (Some(client), Some(thread_id)) = (self.client.clone(), self.thread_id.clone()) else {
            return;
        };
        self.phase = Phase::WaitingAgent;
        let generation = self.generation;
        let weak = cx.weak_entity();
        let handle = client.run(move |c| async move {
            c.start_turn(&thread_id, &text).await
        });
        cx.spawn(async move |_this, cx| {
            if let Err(e) = handle.await.map_err(|e| e.to_string()).and_then(|r| r) {
                let _ = weak.update(cx, |this, cx| {
                    if this.generation != generation {
                        return;
                    }
                    this.error = Some(format!("发送失败: {e}"));
                    this.phase = Phase::WaitingUser;
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// 补发排队的用户回答（消息已入列表，这里只负责投递）。
    fn flush_queued(&mut self, text: String, cx: &mut Context<Self>) {
        self.last_user_answer = Some(text.clone());
        self.turn_start_ix = self.messages.len();
        self.streaming_ix = None;
        self.streaming_item_id = None;
        if self.disconnected || self.client.is_none() || self.thread_id.is_none() {
            self.messages.push(ChatMsg {
                role: Role::System,
                text: format!("正在重连 {} 并发送你的回答…", self.agent.label()),
            });
            self.reconnect(cx);
            return;
        }
        let (Some(client), Some(thread_id)) = (self.client.clone(), self.thread_id.clone()) else {
            return;
        };
        self.phase = Phase::WaitingAgent;
        let generation = self.generation;
        let weak = cx.weak_entity();
        let handle = client.run(move |c| async move { c.start_turn(&thread_id, &text).await });
        cx.spawn(async move |_this, cx| {
            if let Err(e) = handle.await.map_err(|e| e.to_string()).and_then(|r| r) {
                let _ = weak.update(cx, |this, cx| {
                    if this.generation != generation {
                        return;
                    }
                    this.error = Some(format!("发送失败: {e}"));
                    this.phase = Phase::WaitingUser;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 回复命令/权限审批（仅 ApprovalRequest；提问走 send_answer 真实回答）。
    fn answer_request(&mut self, accept: bool, cx: &mut Context<Self>) {
        let Some((request_id, _)) = self.pending_request.take() else { return };
        let Some(client) = self.client.clone() else { return };
        drop(client.run(move |c| async move {
            let _ = c.respond(request_id, if accept { RequestReply::Accept } else { RequestReply::Decline }).await;
        }));
        cx.notify();
    }

    /// 落盘目标的相对路径与真实 id：草稿用确认后的新 id 拼父路径，既有模块沿用原值。
    fn persisted_target(&self) -> Option<(String, String)> {
        let ctx = self.ctx.as_ref()?;
        Some(match (&ctx.new_parent_path, &self.confirmed_id) {
            (Some(parent), Some(new_id)) => (
                if parent == "." { new_id.clone() } else { format!("{parent}/{new_id}") },
                new_id.clone(),
            ),
            _ => (ctx.module_path.clone(), ctx.module_id.clone()),
        })
    }

    /// 读 AI 已落盘的 AGENTS.md（磁盘是权威）。路径未定或文件不存在返回 None。
    fn read_persisted_spec(&self) -> Option<String> {
        let ctx = self.ctx.as_ref()?;
        let (rel_path, _) = self.persisted_target()?;
        let dir = if rel_path == "." {
            ctx.project_root.clone()
        } else {
            ctx.project_root.join(&rel_path)
        };
        crate::data::agents_md::read_spec(&dir).ok().flatten()
    }

    /// 确认 AI 已落盘的结果：核实磁盘 → 刷新意图缓存 → 草稿转正 → 询问是否立即开发。
    ///
    /// 落盘由 AI 在可写会话中直接完成（见 grill 提示词），这里**绝不再写一遍**，
    /// 否则会用应用侧重建的正文覆盖 AI 的实际产出。应用只做校验与状态同步。
    fn apply_result(&mut self, cx: &mut Context<Self>) {
        let Some(ctx) = self.ctx.clone() else { return };
        let Some((rel_path, real_id)) = self.persisted_target() else { return };
        let dir = if rel_path == "." {
            ctx.project_root.clone()
        } else {
            ctx.project_root.join(&rel_path)
        };
        // 以磁盘为准：AI 声称落盘但文件不存在时不转正，避免模块树出现空壳节点。
        match crate::data::agents_md::read_spec(&dir) {
            Ok(Some(spec)) => {
                self.final_spec = spec;
            }
            Ok(None) => {
                self.error = Some(format!(
                    "AI 未真正落盘：{rel_path}/AGENTS.md 不存在。请让它完成写盘后再确认。"
                ));
                cx.notify();
                return;
            }
            Err(e) => {
                self.error = Some(format!("读取落盘结果失败: {e}"));
                cx.notify();
                return;
            }
        }
        self.commit_note = format!("已由 AI 写入 {rel_path}/AGENTS.md 并更新 duang.json");
        // 草稿转正：通知工作台移除占位节点并选中新模块（随后重扫载入真实元数据）。
        if ctx.new_parent_path.is_some() {
            self.finalized_draft = Some((ctx.module_id.clone(), real_id.clone()));
            if let Some(c) = &mut self.ctx {
                c.module_id = real_id;
                c.module_path = rel_path.clone();
                c.module_name = self.confirmed_name.clone();
                c.new_parent_path = None;
            }
        }
        self.phase = Phase::Persisted;
        self.messages.push(ChatMsg {
            role: Role::System,
            text: format!("✓ 已确认落盘 {rel_path}/AGENTS.md，名称「{}」。",
                self.confirmed_name.as_deref().unwrap_or(&ctx.module_id)),
        });
        cx.notify();
    }

    fn close_inner(&mut self) {
        if let Some(client) = self.client.take() {
            client.shutdown();
        }
        self.thread_id = None;
        self.streaming_ix = None;
        self.streaming_item_id = None;
        self.disconnected = false;
        self.last_user_answer = None;
        self.pending_request = None;
        self.pending_question = None;
        self.queued_answer = None;
        self.converged_output.clear();
        self.final_spec.clear();
        self.confirmed_name = None;
        self.confirmed_id = None;
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        // 草稿未落盘就关闭 = 放弃：通知工作台移除占位节点（不落盘、不改 duang.json）。
        if self.phase != Phase::Persisted
            && let Some(ctx) = &self.ctx
            && ctx.new_parent_path.is_some() {
                self.abandoned_draft = Some(ctx.module_id.clone());
            }
        self.close_inner();
        self.open = false;
        cx.notify();
    }

    fn render_message(m: &ChatMsg) -> impl IntoElement {
        let (label, color, bg) = match m.role {
            Role::User => ("你", tokens::sky(), tokens::surface()),
            Role::Agent => ("AI", tokens::violet(), tokens::card()),
            Role::System => ("系统", tokens::fg_faint(), tokens::bg_deep()),
        };
        v_flex()
            .gap_1()
            .px_3()
            .py_2()
            .rounded(px(9.))
            .bg(bg)
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
                    .child(label),
            )
            .child(if m.role == Role::Agent {
                div().text_size(px(13.)).text_color(tokens::fg()).child(markdown(m.text.clone())).into_any_element()
            } else {
                div().text_size(px(13.)).text_color(tokens::fg()).child(m.text.clone()).into_any_element()
            })
    }
}

impl Render for GrillDrawer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let module_label = self
            .ctx
            .as_ref()
            .map(|c| c.module_name.clone().unwrap_or_else(|| c.module_id.clone()))
            .unwrap_or_default();
        let phase = self.phase;
        // AI 回复中也允许输入（回答会排队，本轮结束自动补发），
        // 否则用户此刻打的字无处可去 —— 那正是「回复丢失」的观感来源。
        let can_send = !matches!(phase, Phase::Converged | Phase::Persisted);
        let has_pending_question = self.pending_question.is_some();
        // 空白消息不渲染（流式占位/异常残留），避免对话里出现空块。
        let messages: Vec<_> = self
            .messages
            .iter()
            .filter(|m| !m.text.trim().is_empty())
            .cloned()
            .collect();
        let pending = self.pending_request.clone();
        let error = self.error.clone();
        let commit_note = self.commit_note.clone();
        let final_spec = self.final_spec.clone();

        // 遮罩 + 右侧抽屉（ui1 drawer 布局）。
        // occlude 必须显式声明：gpui 中 absolute + 背景色只是视觉遮挡，
        // 不拦鼠标。缺它时点击会穿透到下层工作台按钮——点抽屉「发送」
        // 会命中底下的「Grill Me」，导致会话重启、整段对话被清空。
        h_flex()
            .absolute()
            .inset_0()
            .occlude()
            .justify_end()
            .bg(gpui_kit::black().opacity(0.45))
            .child(
                v_flex()
                    .track_focus(&self.focus_handle)
                    .w(px(480.))
                    .h_full()
                    .bg(tokens::bg_deep())
                    .border_l_1()
                    .border_color(tokens::border())
                    .child(
                        h_flex()
                            .flex_none()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_3()
                            .border_b_1()
                            .border_color(tokens::border())
                            .child(Icon::new(IconName::Sparkles).size_4().text_color(tokens::violet()))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens::fg())
                                    .child("Grill Me"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(tokens::fg_muted())
                                    .child(module_label),
                            )
                            .child(div().flex_1())
                            .child(
                                Button::new("grill-close")
                                    .ghost()
                                    .compact()
                                    .icon(Icon::new(IconName::X))
                                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px_4()
                            .py_2()
                            .text_size(px(11.5))
                            .text_color(tokens::fg_faint())
                            .child("AI 会连续追问，把模块的输入、输出与边界钉死，最后生成新的 AGENTS.md。"),
                    )
                    .child(
                        div()
                            .id("grill-chat")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px_3()
                            .child(v_flex().gap_2().children(messages.iter().map(Self::render_message))),
                    )
                    .when_some(error, |d, e| {
                        d.child(
                            div()
                                .flex_none()
                                .mx_3()
                                .mb_2()
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .bg(tokens::surface())
                                .text_size(px(12.))
                                .text_color(tokens::danger())
                                .child(e),
                        )
                    })
                    .when_some(pending, |d, (_id, text)| {
                        d.child(
                            v_flex()
                                .flex_none()
                                .mx_3()
                                .mb_2()
                                .gap_2()
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .bg(tokens::surface())
                                .border_1()
                                .border_color(tokens::amber())
                                .child(div().text_size(px(12.5)).text_color(tokens::fg()).child(text))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            Button::new("req-accept").primary().compact().label("允许")
                                                .on_click(cx.listener(|this, _, _, cx| this.answer_request(true, cx))),
                                        )
                                        .child(
                                            Button::new("req-decline").ghost().compact().label("拒绝")
                                                .on_click(cx.listener(|this, _, _, cx| this.answer_request(false, cx))),
                                        ),
                                ),
                        )
                    })
                    // 收敛：AI 已在可写会话中落盘，这里预览结果并请用户确认。
                    .when(phase == Phase::Converged, |d| {
                        let confirmed_id = self.confirmed_id.clone();
                        let is_draft = self.ctx.as_ref().is_some_and(|c| c.new_parent_path.is_some());
                        d.child(
                            v_flex()
                                .flex_none()
                                .mx_3()
                                .mb_2()
                                .gap_2()
                                .when_some(confirmed_id, |col, id| {
                                    col.child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(tokens::accent())
                                            .child(format!("确认模块 id：{id}（同名文件夹）")),
                                    )
                                })
                                .child(
                                    div()
                                        .max_h(px(200.))
                                        .id("grill-final-preview")
                                        .overflow_y_scroll()
                                        .rounded(px(6.))
                                        .bg(tokens::surface())
                                        .p_3()
                                        .child(markdown(final_spec)),
                                )
                                .child(
                                    Button::new("grill-apply")
                                        .primary()
                                        .compact()
                                        .icon(Icon::new(IconName::Check))
                                        .label(if is_draft {
                                            "确认落盘 · 创建模块节点"
                                        } else {
                                            "确认落盘 · 刷新模块意图"
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| this.apply_result(cx))),
                                ),
                        )
                    })
                    // 已写入：询问是否立即开发。
                    .when(phase == Phase::Persisted, |d| {
                        d.child(
                            v_flex()
                                .flex_none()
                                .mx_3()
                                .mb_3()
                                .gap_2()
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .bg(tokens::surface())
                                .child(div().text_size(px(12.)).text_color(tokens::accent()).child(commit_note))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            div().text_size(px(12.5)).text_color(tokens::fg())
                                                .child("是否立即进入开发（ReBuild）？"),
                                        )
                                        .child(
                                            Button::new("grill-to-rebuild").primary().compact()
                                                .icon(Icon::new(IconName::Hammer)).label("立即开发")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.rebuild_requested = this.ctx.clone();
                                                    this.close(cx);
                                                })),
                                        )
                                        .child(
                                            Button::new("grill-later").ghost().compact().label("稍后")
                                                .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                                        ),
                                ),
                        )
                    })
                    .when(can_send, |d| {
                        d.child(
                            h_flex()
                                .flex_none()
                                .items_center()
                                .gap_2()
                                .px_3()
                                .py_3()
                                .border_t_1()
                                .border_color(tokens::border())
                                .child(div().flex_1().child(Input::new(&self.input)))
                                .child(
                                    Button::new("grill-send")
                                        .primary()
                                        .compact()
                                        .icon(Icon::new(IconName::Send))
                                        .on_click(cx.listener(|this, _, window, cx| this.send_answer(window, cx))),
                                ),
                        )
                    })
                    .when(phase == Phase::WaitingAgent || phase == Phase::Connecting, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .px_4()
                                .py_2()
                                .text_size(px(12.))
                                .text_color(tokens::fg_faint())
                                .child(if has_pending_question {
                                    "AI 正在等你的回答：在下方输入后发送。"
                                } else {
                                    "AI 正在思考…（此时输入的回答会在本轮结束后自动发送）"
                                }),
                        )
                    }),
            )
            .into_any_element()
    }
}