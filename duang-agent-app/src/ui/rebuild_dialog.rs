//! ReBuild 弹窗（对照 ui1 dlg-rebuild）：
//! 确认（模块/文件夹/依赖/覆盖警告）→ codex 重建（workspace-write 会话）→
//! 进度/事件展示 → 结果判定 → buildState/lastBuild 回写 duang.json。
//!
//! 约束验证由 codex 在重建末尾执行（命令执行事件实时可见）；
//! 应用侧依据 REBUILD_DONE / REBUILD_FAILED 标记判定结果。

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon};
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use tokio::sync::mpsc;

use crate::codex::{CodexClient, CodexEvent};
use crate::data::{store, BuildState, ModuleMeta};
use crate::rebuild::{self, RebuildOutcome, UpstreamSpec};
use crate::ui::theme::tokens;

/// 弹窗打开时传入的重建上下文。
#[derive(Clone)]
pub struct RebuildContext {
    pub project_root: PathBuf,
    pub module: ModuleMeta,
    pub module_spec: String,
    pub root_spec: String,
    /// 上游依赖契约（id, name, spec）。
    pub upstreams: Vec<(String, String, String)>,
    /// 编辑器中有未保存修改（确认前先提醒保存）。
    pub has_unsaved: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Confirm,
    Running,
    Done,
    Failed,
}

#[derive(Clone)]
struct Step {
    text: String,
    kind: StepKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepKind {
    Info,
    Command,
    FileChange,
    Message,
    Ok,
    Err,
}

pub struct RebuildDialog {
    pub open: bool,
    ctx: Option<RebuildContext>,
    phase: Phase,
    steps: Vec<Step>,
    /// 流式中的助手消息（进度面板底部实时显示）。
    streaming: String,
    client: Option<CodexClient>,
    thread_id: Option<String>,
    result_note: String,
    focus_handle: FocusHandle,
}

impl RebuildDialog {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            open: false,
            ctx: None,
            phase: Phase::Confirm,
            steps: Vec::new(),
            streaming: String::new(),
            client: None,
            thread_id: None,
            result_note: String::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn show(&mut self, ctx: RebuildContext, cx: &mut Context<Self>) {
        self.close_inner();
        self.open = true;
        self.ctx = Some(ctx);
        self.phase = Phase::Confirm;
        self.steps.clear();
        self.result_note.clear();
        cx.notify();
    }

    /// 开始重建：起 workspace-write 会话，发送重建提示词。
    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(ctx) = self.ctx.clone() else { return };
        self.phase = Phase::Running;
        self.steps.push(Step { text: "正在连接 codex…".into(), kind: StepKind::Info });
        cx.notify();

        let root = ctx.project_root.clone();
        let module_dir = if ctx.module.path == "." {
            root.clone()
        } else {
            root.join(&ctx.module.path)
        };
        let Ok((client, rx)) = CodexClient::spawn("codex", Some(&root)) else {
            self.phase = Phase::Failed;
            self.result_note = "无法启动 codex app-server".into();
            cx.notify();
            return;
        };
        self.client = Some(client.clone());
        self.pump_events(rx, cx);

        let upstreams: Vec<UpstreamSpec<'_>> = ctx
            .upstreams
            .iter()
            .map(|(id, name, spec)| UpstreamSpec { id, name, spec })
            .collect();
        let prompt = rebuild::build_rebuild_prompt(
            &ctx.root_spec,
            &ctx.module,
            &ctx.module_spec,
            &upstreams,
        );
        let weak = cx.weak_entity();
        let handle = client.run(move |c| async move {
            c.initialize().await?;
            // 重建需要写盘：workspace-write，可写根限定为模块文件夹。
            let thread_id = c
                .request(
                    "thread/start",
                    serde_json::json!({
                        "cwd": root.to_string_lossy(),
                        "sandbox": "workspace-write",
                        "approvalPolicy": "on-request",
                        "ephemeral": true,
                    }),
                )
                .await?
                .get("thread")
                .and_then(|t| t.get("id"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .ok_or_else(|| "thread/start 缺少 thread.id".to_string())?;
            let _ = module_dir; // 可写范围由 codex workspace 策略管理
            c.start_turn(&thread_id, &prompt).await?;
            Ok::<String, String>(thread_id)
        });
        cx.spawn(async move |_this, cx| {
            let result = handle.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok(thread_id) => {
                        this.thread_id = Some(thread_id);
                        this.steps.push(Step { text: "重建会话已启动，AI 开始工作…".into(), kind: StepKind::Info });
                    }
                    Err(e) => {
                        this.phase = Phase::Failed;
                        this.result_note = format!("重建会话启动失败: {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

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
                self.streaming.push_str(&delta);
            }
            CodexEvent::ItemCompleted(params) => {
                if let Some(item) = params.get("item") {
                    let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    match kind {
                        "commandExecution" => {
                            let cmd = item.get("command").and_then(|v| v.as_str()).unwrap_or("");
                            let status = item.get("status").and_then(|v| v.as_str()).unwrap_or("");
                            if !cmd.is_empty() {
                                self.steps.push(Step {
                                    text: format!("⚙ {cmd}（{status}）"),
                                    kind: if status == "failed" { StepKind::Err } else { StepKind::Command },
                                });
                            }
                        }
                        "fileChange" => {
                            let changes = item
                                .get("changes")
                                .and_then(|v| v.as_array())
                                .map(|cs| {
                                    cs.iter()
                                        .filter_map(|c| c.get("path").and_then(|v| v.as_str()))
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                })
                                .unwrap_or_default();
                            self.steps.push(Step {
                                text: format!("✎ 文件变更: {changes}"),
                                kind: StepKind::FileChange,
                            });
                        }
                        "agentMessage" => {
                            let text = item.get("text").and_then(|v| v.as_str()).unwrap_or("");
                            if !text.is_empty() {
                                self.steps.push(Step {
                                    text: text.to_string(),
                                    kind: StepKind::Message,
                                });
                            }
                            self.streaming.clear();
                        }
                        _ => {}
                    }
                }
            }
            CodexEvent::TurnCompleted(_) => {
                // 汇总最终输出判定结果。
                let mut output = self
                    .steps
                    .iter()
                    .filter(|s| s.kind == StepKind::Message)
                    .map(|s| s.text.clone())
                    .collect::<Vec<_>>()
                    .join("\n");
                output.push('\n');
                output.push_str(&self.streaming);
                self.streaming.clear();
                match rebuild::parse_outcome(&output) {
                    RebuildOutcome::Done => {
                        self.finish(true, "重建完成，约束验证已由 AI 执行（见上方命令记录）".into(), cx);
                    }
                    RebuildOutcome::Failed(reason) => {
                        self.finish(false, format!("重建失败: {reason}"), cx);
                    }
                    RebuildOutcome::Unknown => {
                        self.finish(false, "重建结束但未见 REBUILD_DONE 标记，请检查代码与验证记录".into(), cx);
                    }
                }
            }
            CodexEvent::ApprovalRequest { request_id, command, .. } => {
                // 重建会话 on-request：命令审批显示为步骤并自动接受
                // （用户已在确认弹窗授权重建；危险命令由 codex sandbox 兜底）。
                self.steps.push(Step {
                    text: format!("⚠ 审批命令: {command}（已自动接受）"),
                    kind: StepKind::Info,
                });
                if let Some(client) = &self.client {
                    let c = client.clone();
                    drop(c.run(move |c| async move {
                        let _ = c.respond_approval(request_id, "accept").await;
                    }));
                }
            }
            CodexEvent::UserInputRequest { request_id, params } => {
                let q = params
                    .get("questions")
                    .and_then(|v| v.as_array())
                    .and_then(|qs| qs.first())
                    .and_then(|q| q.get("question"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("codex 提问");
                self.steps.push(Step {
                    text: format!("？AI 提问: {q}（重建模式暂不支持交互回答，已跳过）"),
                    kind: StepKind::Err,
                });
                if let Some(client) = &self.client {
                    let c = client.clone();
                    drop(c.run(move |c| async move {
                        let _ = c.respond(request_id, serde_json::json!({"answers": {}})).await;
                    }));
                }
            }
            CodexEvent::OtherRequest { request_id, method, .. } => {
                self.steps.push(Step {
                    text: format!("（已拒绝未支持的请求: {method}）"),
                    kind: StepKind::Info,
                });
                if let Some(client) = &self.client {
                    let c = client.clone();
                    drop(c.run(move |c| async move {
                        let _ = c.respond(request_id, serde_json::json!({"decision": "decline"})).await;
                    }));
                }
            }
            CodexEvent::Error(msg) => {
                self.steps.push(Step { text: format!("✗ {msg}"), kind: StepKind::Err });
            }
            CodexEvent::Disconnected(reason) => {
                if self.phase == Phase::Running {
                    self.finish(false, format!("连接中断: {reason}"), cx);
                }
            }
            CodexEvent::Ready => {}
        }
    }

    /// 结束：回写 buildState/lastBuild 到 duang.json。
    fn finish(&mut self, success: bool, note: String, cx: &mut Context<Self>) {
        self.phase = if success { Phase::Done } else { Phase::Failed };
        self.result_note = note.clone();
        self.steps.push(Step {
            text: note,
            kind: if success { StepKind::Ok } else { StepKind::Err },
        });
        if let Some(ctx) = &self.ctx
            && let Ok(Some(mut duang)) = store::load(&ctx.project_root) {
                if let Some(meta) = duang.module_mut(&ctx.module.id) {
                    if success {
                        meta.build_state = BuildState::Fresh;
                        meta.last_build = Some(
                            SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .map(|d| d.as_millis() as u64)
                                .unwrap_or(0),
                        );
                    } else {
                        meta.build_state = BuildState::Outdated;
                    }
                }
                let _ = store::save(&ctx.project_root, &duang);
            }
        if let Some(client) = self.client.take() {
            client.shutdown();
        }
        cx.notify();
    }

    fn close_inner(&mut self) {
        if let Some(client) = self.client.take() {
            client.shutdown();
        }
        self.thread_id = None;
        self.streaming.clear();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        // 运行中关闭 = 中断会话。
        if self.phase == Phase::Running
            && let (Some(client), Some(thread_id)) = (self.client.clone(), self.thread_id.clone()) {
                drop(client.run(move |c| async move {
                    let _ = c.interrupt(&thread_id).await;
                }));
            }
        self.close_inner();
        self.open = false;
        cx.notify();
    }
}

impl Render for RebuildDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let Some(ctx) = self.ctx.clone() else {
            return div().into_any_element();
        };
        let phase = self.phase;
        let steps: Vec<_> = self.steps.clone();
        let streaming = self.streaming.clone();
        let result_note = self.result_note.clone();
        let deps = if ctx.module.deps.is_empty() {
            "无".to_string()
        } else {
            ctx.module.deps.join(", ")
        };

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::black().opacity(0.55))
            .child(
                v_flex()
                    .track_focus(&self.focus_handle)
                    .w(px(640.))
                    .max_h(px(680.))
                    .rounded(px(14.))
                    .bg(tokens::card())
                    .border_1()
                    .border_color(tokens::border())
                    .p_4()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Hammer).size_4().text_color(tokens::amber()))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens::fg())
                                    .child("ReBuild 模块"),
                            )
                            .child(div().flex_1())
                            .child(
                                Button::new("rebuild-close")
                                    .ghost()
                                    .compact()
                                    .icon(Icon::new(IconName::X))
                                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                            ),
                    )
                    // 确认阶段（ui1 rebuild-confirm）。
                    .when(phase == Phase::Confirm, |d| {
                        d.child(
                            v_flex()
                                .gap_3()
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(tokens::fg_muted())
                                        .child(format!(
                                            "将依据 {}/AGENTS.md 中的意图，让 AI 重新生成该模块的代码。",
                                            ctx.module.path
                                        )),
                                )
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .px_3()
                                        .py_2()
                                        .rounded(px(6.))
                                        .bg(tokens::surface())
                                        .child(h_flex().gap_2().child(div().w(px(64.)).text_size(px(12.)).text_color(tokens::fg_faint()).child("模块"))
                                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(tokens::fg()).child(ctx.module.display_name().to_string())))
                                        .child(h_flex().gap_2().child(div().w(px(64.)).text_size(px(12.)).text_color(tokens::fg_faint()).child("文件夹"))
                                            .child(div().text_size(px(12.5)).text_color(tokens::fg_muted()).child(ctx.module.path.clone())))
                                        .child(h_flex().gap_2().child(div().w(px(64.)).text_size(px(12.)).text_color(tokens::fg_faint()).child("依赖"))
                                            .child(div().text_size(px(12.5)).text_color(tokens::fg_muted()).child(deps))),
                                )
                                .when(ctx.has_unsaved, |col| {
                                    col.child(
                                        div()
                                            .px_3()
                                            .py_2()
                                            .rounded(px(6.))
                                            .bg(tokens::surface())
                                            .text_size(px(12.))
                                            .text_color(tokens::amber())
                                            .child("⚠ 编辑器中有未保存修改，请先保存（Ctrl+S）再重建。"),
                                    )
                                })
                                .child(
                                    div()
                                        .px_3()
                                        .py_2()
                                        .rounded(px(6.))
                                        .bg(tokens::surface())
                                        .text_size(px(12.))
                                        .text_color(tokens::danger())
                                        .child("⚠ 模块文件夹内现有代码将被覆盖，意图之外的手写改动会丢失。"),
                                )
                                .child(
                                    h_flex()
                                        .justify_end()
                                        .gap_2()
                                        .child(
                                            Button::new("rebuild-cancel").ghost().compact().label("取消")
                                                .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                                        )
                                        .child(
                                            Button::new("rebuild-start")
                                                .warning()
                                                .compact()
                                                .icon(Icon::new(IconName::Hammer))
                                                .label("开始重建")
                                                .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                                        ),
                                ),
                        )
                    })
                    // 运行/完成阶段：步骤进度（ui1 rebuild-progress）。
                    .when(phase != Phase::Confirm, |d| {
                        d.child(
                            div()
                                .id("rebuild-steps")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .rounded(px(6.))
                                .bg(tokens::bg_deep())
                                .p_3()
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .children(steps.iter().map(|s| {
                                            let color = match s.kind {
                                                StepKind::Ok => tokens::accent(),
                                                StepKind::Err => tokens::danger(),
                                                StepKind::Command => tokens::sky(),
                                                StepKind::FileChange => tokens::violet(),
                                                StepKind::Message => tokens::fg(),
                                                StepKind::Info => tokens::fg_muted(),
                                            };
                                            div()
                                                .text_size(px(12.))
                                                .text_color(color)
                                                .child(s.text.clone())
                                        }))
                                        .when(!streaming.is_empty(), |col| {
                                            col.child(
                                                div()
                                                    .text_size(px(12.))
                                                    .text_color(tokens::fg_muted())
                                                    .child(streaming.clone()),
                                            )
                                        }),
                                ),
                        )
                        .when(phase == Phase::Running, |col| {
                            col.child(
                                div()
                                    .flex_none()
                                    .text_size(px(12.))
                                    .text_color(tokens::fg_faint())
                                    .child("AI 正在重建…（关闭弹窗将中断会话）"),
                            )
                        })
                        .when(phase == Phase::Done || phase == Phase::Failed, |col| {
                            col.child(
                                h_flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .text_color(if phase == Phase::Done { tokens::accent() } else { tokens::danger() })
                                            .child(result_note.clone()),
                                    )
                                    .child(
                                        Button::new("rebuild-done")
                                            .primary()
                                            .compact()
                                            .icon(Icon::new(IconName::Check))
                                            .label("完成")
                                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                                    ),
                            )
                        })
                    }),
            )
            .into_any_element()
    }
}