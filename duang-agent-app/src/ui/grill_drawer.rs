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

use crate::codex::{CodexClient, CodexEvent};
use crate::data::ModuleKind;
use crate::grill::{self, persist};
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
    ctx: Option<GrillContext>,
    client: Option<CodexClient>,
    thread_id: Option<String>,
    phase: Phase,
    messages: Vec<ChatMsg>,
    /// 当前流式中的助手消息下标。
    streaming_ix: Option<usize>,
    /// 收敛后的完整助手输出（用于提取 spec 与 name）。
    converged_output: String,
    final_spec: String,
    confirmed_name: Option<String>,
    commit_note: String,
    input: Entity<InputState>,
    /// codex 审批/询问请求（request_id, 显示文本）。
    pending_request: Option<(Value, String)>,
    error: Option<String>,
    focus_handle: FocusHandle,
}

impl GrillDrawer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入你的回答…")
        });
        cx.subscribe(&input, |_this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let _ = input.read(cx);
                cx.notify();
            }
        })
        .detach();
        Self {
            open: false,
            rebuild_requested: None,
            ctx: None,
            client: None,
            thread_id: None,
            phase: Phase::Connecting,
            messages: Vec::new(),
            streaming_ix: None,
            converged_output: String::new(),
            final_spec: String::new(),
            confirmed_name: None,
            commit_note: String::new(),
            input,
            pending_request: None,
            error: None,
            focus_handle: cx.focus_handle(),
        }
    }

    /// 打开抽屉并启动 grill 会话。
    pub fn start(&mut self, ctx: GrillContext, cx: &mut Context<Self>) {
        self.close_inner();
        self.open = true;
        self.ctx = Some(ctx.clone());
        self.phase = Phase::Connecting;
        self.messages.clear();
        self.error = None;
        self.commit_note.clear();
        self.messages.push(ChatMsg {
            role: Role::System,
            text: format!("正在连接 codex，对模块「{}」开始意图拷问…", ctx.module_name.as_deref().unwrap_or(&ctx.module_id)),
        });
        cx.notify();

        let root = ctx.project_root.clone();
        let Ok((client, rx)) = CodexClient::spawn("codex", Some(&root)) else {
            self.error = Some("无法启动 codex app-server（请确认本机已安装 codex-cli）".into());
            cx.notify();
            return;
        };
        self.client = Some(client.clone());
        self.pump_events(rx, cx);

        // 握手 + 起线程 + 首轮追问。
        let first_prompt = grill::build_grill_prompt(
            ctx.kind,
            &ctx.module_id,
            ctx.module_name.as_deref(),
            &ctx.current_spec,
            "请开始拷问我的意图。先确认模块名称，再逐项追问。",
            None,
        );
        let weak = cx.weak_entity();
        let handle = client.run(move |c| async move {
            c.initialize().await?;
            let thread_id = c.start_thread(&root).await?;
            c.start_turn(&thread_id, &first_prompt).await?;
            Ok::<String, String>(thread_id)
        });
        cx.spawn(async move |_this, cx| {
            let result = handle.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok(thread_id) => {
                        this.thread_id = Some(thread_id);
                        this.phase = Phase::WaitingAgent;
                        this.messages.push(ChatMsg { role: Role::Agent, text: String::new() });
                        this.streaming_ix = Some(this.messages.len() - 1);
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

    /// 把 codex 事件通道桥接到 gpui 主循环。
    fn pump_events(&mut self, mut rx: mpsc::UnboundedReceiver<CodexEvent>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Some(event) = rx.recv().await {
                let done = matches!(event, CodexEvent::Disconnected(_));
                let _ = this.update(cx, |this, cx| {
                    this.handle_event(event, cx);
                    cx.notify();
                });
                if done {
                    break;
                }
            }
        })
        .detach();
    }

    fn handle_event(&mut self, event: CodexEvent, cx: &mut Context<Self>) {
        match event {
            CodexEvent::MessageDelta { delta, .. } => {
                if let Some(ix) = self.streaming_ix {
                    self.messages[ix].text.push_str(&delta);
                } else {
                    self.messages.push(ChatMsg { role: Role::Agent, text: delta });
                    self.streaming_ix = Some(self.messages.len() - 1);
                }
            }
            CodexEvent::TurnCompleted(_) => {
                let output = self
                    .streaming_ix
                    .map(|ix| self.messages[ix].text.clone())
                    .unwrap_or_default();
                self.streaming_ix = None;
                if let Some(name) = grill::extract_confirmed_name(&output) {
                    // 收敛：提取新意图与名称，等待用户确认写入。
                    self.converged_output = output;
                    self.final_spec = grill::extract_final_spec(&self.converged_output);
                    self.confirmed_name = Some(name);
                    self.phase = Phase::Converged;
                } else if self.phase == Phase::WaitingAgent {
                    self.phase = Phase::WaitingUser;
                }
            }
            CodexEvent::ItemCompleted(params) => {
                // 命令执行/文件变更等过程项：摘要显示（grill 只读会话通常很少）。
                if let Some(item) = params.get("item") {
                    let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    if kind == "commandExecution" {
                        let cmd = item.get("command").and_then(|v| v.as_str()).unwrap_or("");
                        if !cmd.is_empty() {
                            self.messages.push(ChatMsg {
                                role: Role::System,
                                text: format!("⚙ 执行命令: {cmd}"),
                            });
                        }
                    }
                }
            }
            CodexEvent::ApprovalRequest { request_id, command, .. } => {
                self.pending_request = Some((request_id, format!("codex 请求执行命令：{command}")));
            }
            CodexEvent::UserInputRequest { request_id, params } => {
                let questions = params
                    .get("questions")
                    .and_then(|v| v.as_array())
                    .map(|qs| {
                        qs.iter()
                            .filter_map(|q| q.get("question").and_then(|v| v.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_else(|| "codex 向你提问".into());
                self.pending_request = Some((request_id, questions));
            }
            CodexEvent::OtherRequest { request_id, method, .. } => {
                // 未专门支持的请求：显示并拒绝，避免会话卡死。
                if let Some(client) = &self.client {
                    let c = client.clone();
                    drop(c.run(move |c| async move {
                        let _ = c.respond(request_id, serde_json::json!({"decision": "decline"})).await;
                    }));
                }
                self.messages.push(ChatMsg {
                    role: Role::System,
                    text: format!("（已自动拒绝未支持的请求: {method}）"),
                });
            }
            CodexEvent::Error(msg) => {
                self.error = Some(msg);
            }
            CodexEvent::Disconnected(reason) => {
                if self.open && self.phase != Phase::Persisted {
                    self.error = Some(reason);
                }
            }
            CodexEvent::Ready => {}
        }
        let _ = cx;
    }

    /// 发送用户回答（新一轮 turn）。
    fn send_answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        if text.trim().is_empty() || self.phase != Phase::WaitingUser {
            return;
        }
        let (Some(client), Some(thread_id)) = (self.client.clone(), self.thread_id.clone()) else {
            return;
        };
        self.messages.push(ChatMsg { role: Role::User, text: text.clone() });
        self.messages.push(ChatMsg { role: Role::Agent, text: String::new() });
        self.streaming_ix = Some(self.messages.len() - 1);
        self.phase = Phase::WaitingAgent;
        self.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        let weak = cx.weak_entity();
        let handle = client.run(move |c| async move {
            c.start_turn(&thread_id, &text).await.map(|_| ())
        });
        cx.spawn(async move |_this, cx| {
            if let Err(e) = handle.await.map_err(|e| e.to_string()).and_then(|r| r) {
                let _ = weak.update(cx, |this, cx| {
                    this.error = Some(format!("发送失败: {e}"));
                    this.phase = Phase::WaitingUser;
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// 回复 codex 的审批/询问。
    fn answer_request(&mut self, accept: bool, cx: &mut Context<Self>) {
        let Some((request_id, _)) = self.pending_request.take() else { return };
        let Some(client) = self.client.clone() else { return };
        drop(client.run(move |c| async move {
            let _ = c.respond_approval(request_id, if accept { "accept" } else { "decline" }).await;
        }));
        cx.notify();
    }

    /// 确认写入：落盘 + 仅意图文件 commit。
    fn apply_result(&mut self, cx: &mut Context<Self>) {
        let Some(ctx) = self.ctx.clone() else { return };
        match persist::persist_intent(
            &ctx.project_root,
            &ctx.module_path,
            &ctx.module_id,
            &self.final_spec,
            self.confirmed_name.as_deref(),
        ) {
            Ok(outcome) => {
                self.commit_note = match outcome.commit {
                    Some(persist::CommitOutcome::Committed(hash)) => format!("意图已提交 commit {hash}"),
                    Some(persist::CommitOutcome::NothingToCommit) => "意图与上次提交一致，无新 commit".into(),
                    Some(persist::CommitOutcome::Failed(e)) => format!("已写盘，但 commit 失败: {e}"),
                    None => "已写盘。项目不是 git 仓库，未提交（建议先 git init）".into(),
                };
                self.phase = Phase::Persisted;
                self.messages.push(ChatMsg {
                    role: Role::System,
                    text: format!("✓ 已写入 {}/AGENTS.md，名称「{}」。{}",
                        ctx.module_path,
                        self.confirmed_name.as_deref().unwrap_or(&ctx.module_id),
                        self.commit_note),
                });
            }
            Err(e) => {
                self.error = Some(format!("写入失败: {e}"));
            }
        }
        cx.notify();
    }

    fn close_inner(&mut self) {
        if let Some(client) = self.client.take() {
            client.shutdown();
        }
        self.thread_id = None;
        self.streaming_ix = None;
        self.pending_request = None;
        self.converged_output.clear();
        self.final_spec.clear();
        self.confirmed_name = None;
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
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
        let can_send = phase == Phase::WaitingUser;
        let messages: Vec<_> = self.messages.clone();
        let pending = self.pending_request.clone();
        let error = self.error.clone();
        let commit_note = self.commit_note.clone();
        let final_spec = self.final_spec.clone();

        // 遮罩 + 右侧抽屉（ui1 drawer 布局）。
        h_flex()
            .absolute()
            .inset_0()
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
                    // 收敛：预览新意图 + 写入按钮。
                    .when(phase == Phase::Converged, |d| {
                        d.child(
                            v_flex()
                                .flex_none()
                                .mx_3()
                                .mb_2()
                                .gap_2()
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
                                        .label("写入 AGENTS.md 并提交意图")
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
                                .py_3()
                                .text_size(px(12.))
                                .text_color(tokens::fg_faint())
                                .child("AI 正在思考…"),
                        )
                    }),
            )
            .into_any_element()
    }
}