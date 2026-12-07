//! codex app-server 接入：tokio 拉起 `codex app-server` 子进程，stdin/stdout JSONL
//! （JSON-RPC 2.0）通信，事件经 unbounded channel 桥接 gpui 主循环。
//!
//! 协议依据本机 codex-cli 0.172.0 生成的 JSON Schema
//! （`codex app-server generate-json-schema`）。原计划的 git 依赖
//! codex-app-server-protocol 因网络无法克隆，按计划声明的降级路线
//! 改为手写最小客户端：只覆盖本应用用到的方法，未知消息宽容忽略。
//!
//! 进程链约定（实测教训）：PATH 中的 `codex` 往往是包管理器 shim
//! （vite-plus shim exe / pnpm codex.cmd → node codex.js → 原生 exe）。
//! GUI 无控制台环境下 shim 链的 stdio 转发会中途断开（app-server 收不到
//! 第二轮 turn/start，UI 却读到 stdout EOF）。因此优先解析并直连原生
//! codex.exe；stderr 保留环形缓冲，断开时随原因上报，便于诊断。

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};

use super::{AgentEvent, RequestReply, SharedRuntime};

/// 桥接到 UI 的事件（gpui 侧经 channel 接收后 cx.notify）。
#[derive(Debug, Clone)]
pub enum CodexEvent {
    /// initialize 握手完成。
    Ready,
    /// 流式助手消息增量。
    MessageDelta { thread_id: String, item_id: String, delta: String },
    /// 一个 item 完成（命令执行、文件变更、消息等），params 原样透传。
    ItemCompleted(Value),
    /// turn 完成，params 原样透传。
    TurnCompleted(Value),
    /// codex 请求用户审批命令执行（界面显示后回传 decision）。
    ApprovalRequest { request_id: Value, thread_id: String, command: String, params: Value },
    /// codex 向用户提问（request_user_input）。
    UserInputRequest { request_id: Value, params: Value },
    /// 其它服务端请求（未专门支持的，界面可显示原文并拒绝）。
    OtherRequest { request_id: Value, method: String, params: Value },
    /// 服务端错误通知。
    Error(String),
    /// 子进程退出 / IO 断开（附退出码与 stderr 尾部，便于诊断）。
    Disconnected(String),
}

/// 客户端句柄：clone 后可在任意线程发送请求。
#[derive(Clone)]
pub struct CodexClient {
    inner: Arc<Inner>,
}

struct Inner {
    stdin: tokio::sync::Mutex<Option<ChildStdin>>,
    pending: Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>,
    next_id: AtomicI64,
    runtime: SharedRuntime,
    _child: Mutex<Child>,
    /// stderr 环形缓冲（最多 STDERR_TAIL 行），断开时随原因上报。
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

const STDERR_TAIL: usize = 40;

impl CodexClient {
    /// 拉起 `codex app-server`（stdio JSONL）。调用方负责把 events 接收端
    /// 桥接到 gpui（见 ui 层的 pump）。
    pub fn spawn(
        codex_bin: &str,
        cwd: Option<&Path>,
    ) -> std::io::Result<(Self, mpsc::UnboundedReceiver<CodexEvent>)> {
        let runtime = SharedRuntime::build()?;
        // 传入 "codex" 时解析原生 exe，避开包管理器 shim 链（见模块注释）。
        let bin = if codex_bin == "codex" {
            resolve_codex_bin()
        } else {
            PathBuf::from(codex_bin)
        };
        let mut cmd = Command::new(&bin);
        cmd.arg("app-server")
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        // Windows：GUI 应用（无控制台）下拉起 codex.cmd 这类控制台子进程，
        // 系统会为其新建可见终端；CREATE_NO_WINDOW 抑制该窗口。
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        let mut child = runtime.block_on(async { cmd.spawn() })?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");

        let (tx, rx) = mpsc::unbounded_channel();
        let stderr_tail: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
        let inner = Arc::new(Inner {
            stdin: tokio::sync::Mutex::new(Some(stdin)),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(1),
            runtime,
            _child: Mutex::new(child),
            stderr_tail: stderr_tail.clone(),
        });

        // stderr 读循环：只留尾部若干行，供断开诊断（不阻塞、不透传 UI）。
        inner.runtime.spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut tail = stderr_tail.lock().unwrap();
                if tail.len() >= STDERR_TAIL {
                    tail.pop_front();
                }
                tail.push_back(line);
            }
        });

        // 读循环：逐行解析 JSONL，分发响应/通知/服务端请求。
        let reader_inner = inner.clone();
        inner.runtime.spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            let disconnect = loop {
                match lines.next_line().await {
                    Ok(Some(line)) => {
                        if line.trim().is_empty() {
                            continue;
                        }
                        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                            continue;
                        };
                        dispatch(&reader_inner, &tx, msg);
                    }
                    Ok(None) => break disconnect_reason(&reader_inner, "app-server 已退出"),
                    Err(e) => break disconnect_reason(&reader_inner, &format!("读取失败: {e}")),
                }
            };
            fail_pending(&reader_inner, &disconnect);
            let _ = tx.send(CodexEvent::Disconnected(disconnect));
        });

        Ok((Self { inner }, rx))
    }

    /// 发送请求并等待响应（在 tokio 线程上 await；gpui 侧用 cx.spawn 包裹）。
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.inner.pending.lock().unwrap().insert(id, tx);
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        if let Err(e) = self.write_line(&msg).await {
            self.inner.pending.lock().unwrap().remove(&id);
            return Err(e);
        }
        match rx.await {
            Ok(result) => result,
            Err(_) => Err("响应通道关闭（app-server 可能已退出）".into()),
        }
    }

    /// 发送通知（无 id，不等待响应）。
    pub async fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        let msg = json!({"jsonrpc": "2.0", "method": method, "params": params});
        self.write_line(&msg).await
    }

    /// 回复服务端请求（审批/询问）。
    pub async fn respond(&self, request_id: Value, result: Value) -> Result<(), String> {
        let msg = json!({"jsonrpc": "2.0", "id": request_id, "result": result});
        self.write_line(&msg).await
    }

    async fn write_line(&self, msg: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(msg).map_err(|e| e.to_string())?;
        line.push('\n');
        let inner = self.inner.clone();
        let runtime = inner.runtime.clone();
        runtime
            .spawn(async move {
                let mut guard = inner.stdin.lock().await;
                let Some(stdin) = guard.as_mut() else {
                    return Err("stdin 已关闭".to_string());
                };
                stdin.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
                stdin.flush().await.map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())?
    }

    /// initialize 握手：initialize 请求 + initialized 通知。
    pub async fn initialize(&self) -> Result<Value, String> {
        let result = self
            .request(
                "initialize",
                json!({
                    "clientInfo": {
                        "name": "duang-agent-app",
                        "title": "duang-agent",
                        "version": env!("CARGO_PKG_VERSION"),
                    }
                }),
            )
            .await?;
        self.notify("initialized", json!({})).await?;
        Ok(result)
    }

    /// 启动只读会话线程。cwd = 目标项目根；sandbox read-only +
    /// approvalPolicy never。仅探针/查证类用途；grill 与 ReBuild 都需要写盘，
    /// 走 [`Self::start_thread_write`]。
    pub async fn start_thread(&self, cwd: &Path) -> Result<String, String> {
        let result = self
            .request(
                "thread/start",
                json!({
                    "cwd": cwd.to_string_lossy(),
                    "sandbox": "read-only",
                    "approvalPolicy": "never",
                    "ephemeral": true,
                }),
            )
            .await?;
        result
            .get("thread")
            .and_then(|t| t.get("id"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| format!("thread/start 响应缺少 thread.id: {result}"))
    }

    /// 启动会话线程（可写工作区，ReBuild 用）。approvalPolicy on-request：
    /// 命令审批经 ApprovalRequest 事件回传界面处理。
    pub async fn start_thread_write(&self, cwd: &Path) -> Result<String, String> {
        let result = self
            .request(
                "thread/start",
                json!({
                    "cwd": cwd.to_string_lossy(),
                    "sandbox": "workspace-write",
                    "approvalPolicy": "on-request",
                    "ephemeral": true,
                }),
            )
            .await?;
        result
            .get("thread")
            .and_then(|t| t.get("id"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| format!("thread/start 响应缺少 thread.id: {result}"))
    }

    /// 发送一轮用户消息（多轮对话复用同一 threadId）。
    pub async fn start_turn(&self, thread_id: &str, text: &str) -> Result<Value, String> {
        self.request(
            "turn/start",
            json!({
                "threadId": thread_id,
                "input": [{"type": "text", "text": text}],
            }),
        )
        .await
    }

    /// 中断当前 turn。
    pub async fn interrupt(&self, thread_id: &str) -> Result<(), String> {
        self.request("turn/interrupt", json!({"threadId": thread_id}))
            .await
            .map(|_| ())
    }

    /// 启用/禁用 skill（持久化到 codex 配置；设置页开关调用）。
    pub async fn set_skill_enabled(&self, name: &str, enabled: bool) -> Result<(), String> {
        self.request("skills/config/write", json!({"name": name, "enabled": enabled}))
            .await
            .map(|_| ())
    }

    /// 挂载额外 skill 根目录（应用本地 skills/，见 data/local_skills.rs）。
    ///
    /// 协议依据：app-server `skills/extraRoots/set`（v2 SkillsExtraRootsSetParams
    /// {extraRoots}）。挂载后这些根与 ~/.codex/skills 同属 User scope，codex
    /// 根扫描递归（MAX_SCAN_DEPTH=6），一个根即可覆盖嵌套子技能包。
    /// 必须在 initialize 之后、thread/start 之前调用；旧版 codex 无此方法时
    /// 返回 Err，调用方降级为警告继续会话（不中断 grill/rebuild）。
    pub async fn set_extra_skill_roots(&self, roots: &[PathBuf]) -> Result<(), String> {
        self.request("skills/extraRoots/set", extra_roots_params(roots))
            .await
            .map(|_| ())
    }

    /// 枚举 codex 已发现的 skill（skills/list，挂载后核实/诊断用）。
    /// cwds 传目标项目根：skills/list 按 cwd 解析项目层配置。
    pub async fn list_skills(&self, cwd: &Path) -> Result<Value, String> {
        self.request(
            "skills/list",
            json!({"cwds": [cwd.to_string_lossy()], "forceReload": true}),
        )
        .await
    }

    /// 回复服务端请求（统一语义）：审批 accept/decline；提问 Dismiss 回空 answers。
    pub async fn respond_reply(&self, request_id: Value, reply: RequestReply) -> Result<(), String> {
        match reply {
            RequestReply::Accept => self.respond_approval(request_id, "accept").await,
            RequestReply::Decline => {
                self.respond(request_id, json!({"decision": "decline"})).await
            }
            RequestReply::Dismiss => {
                self.respond(request_id, json!({"answers": {}})).await
            }
        }
    }

    /// 回复命令执行审批。decision: accept | acceptForSession | decline | cancel。
    pub async fn respond_approval(&self, request_id: Value, decision: &str) -> Result<(), String> {
        self.respond(request_id, json!({"decision": decision})).await
    }

    /// 回复 request_user_input：question id → 答案列表。
    ///
    /// 协议要求 `{"answers": {<questionId>: {"answers": [...]}}}`；
    /// 回审批用的 `{"decision": ...}` 会让 codex 反序列化失败并回空答案，
    /// AI 收不到内容就会重复问同一个问题（实测教训）。
    pub async fn respond_user_input(
        &self,
        request_id: Value,
        answers: Vec<(String, Vec<String>)>,
    ) -> Result<(), String> {
        let map: Value = answers
            .into_iter()
            .map(|(k, v)| (k, json!({"answers": v})))
            .collect::<serde_json::Map<String, Value>>()
            .into();
        self.respond(request_id, json!({"answers": map})).await
    }

    /// 在客户端自己的 tokio runtime 上执行异步操作（gpui 侧调用，
    /// 返回的 future 可在任意 executor 上 await）。
    pub fn run<F, Fut, R>(&self, f: F) -> tokio::task::JoinHandle<R>
    where
        F: FnOnce(Self) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        let client = self.clone();
        self.inner.runtime.spawn(async move { f(client).await })
    }

    /// 关闭子进程。
    pub fn shutdown(&self) {
        let mut guard = self.inner._child.lock().unwrap();
        let _ = guard.start_kill();
        if let Ok(mut stdin) = self.inner.stdin.try_lock() {
            *stdin = None;
        }
    }
}

/// `skills/extraRoots/set` 参数（纯函数，便于单测）。
/// 协议要求 extraRoots 为绝对路径数组（AbsolutePathBuf）；调用方传入的
/// 本地 skills 根来自 resolve_skills_dir()，已是绝对路径。
fn extra_roots_params(roots: &[PathBuf]) -> Value {
    json!({"extraRoots": roots.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>()})
}

/// 断开原因：基础描述 + 退出码 + stderr 尾部（诊断 shim/配置/网络问题）。
fn disconnect_reason(inner: &Arc<Inner>, base: &str) -> String {
    let mut reason = base.to_string();
    if let Ok(mut child) = inner._child.lock()
        && let Ok(Some(status)) = child.try_wait() {
            reason.push_str(&format!("（退出码 {status}）"));
        }
    let tail = inner.stderr_tail.lock().unwrap();
    if !tail.is_empty() {
        // 只取最后 5 行，避免状态条过长。
        let lines: Vec<&str> = tail.iter().rev().take(5).rev().map(String::as_str).collect();
        reason.push_str(&format!("；stderr: {}", lines.join(" | ")));
    }
    reason
}

/// 断开时让所有等待中的请求立刻失败，避免 UI 侧永远挂起。
fn fail_pending(inner: &Arc<Inner>, reason: &str) {
    let drained: Vec<_> = inner.pending.lock().unwrap().drain().collect();
    for (_, sender) in drained {
        let _ = sender.send(Err(reason.to_string()));
    }
}

/// 分发一条 JSONL 消息：响应 → pending；通知 → 事件；服务端请求 → 事件。
fn dispatch(inner: &Arc<Inner>, tx: &mpsc::UnboundedSender<CodexEvent>, msg: Value) {
    // 响应（有 id 且无 method）。
    if msg.get("method").is_none() {
        if let Some(id) = msg.get("id").and_then(|v| v.as_i64())
            && let Some(sender) = inner.pending.lock().unwrap().remove(&id) {
                let result = if let Some(err) = msg.get("error") {
                    Err(err
                        .get("message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("未知错误")
                        .to_string())
                } else {
                    Ok(msg.get("result").cloned().unwrap_or(Value::Null))
                };
                let _ = sender.send(result);
            }
        return;
    }

    let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let str_field = |v: &Value, k: &str| {
        v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
    };

    // 服务端请求（有 id + method）：需要客户端回复。
    if let Some(request_id) = msg.get("id").cloned() {
        let event = match method {
            "item/commandExecution/requestApproval" => CodexEvent::ApprovalRequest {
                request_id,
                thread_id: str_field(&params, "threadId"),
                command: str_field(&params, "command"),
                params,
            },
            "item/tool/requestUserInput" => CodexEvent::UserInputRequest { request_id, params },
            _ => CodexEvent::OtherRequest { request_id, method: method.to_string(), params },
        };
        let _ = tx.send(event);
        return;
    }

    // 通知。
    let event = match method {
        "item/agentMessage/delta" => Some(CodexEvent::MessageDelta {
            thread_id: str_field(&params, "threadId"),
            item_id: str_field(&params, "itemId"),
            delta: str_field(&params, "delta"),
        }),
        "item/completed" => Some(CodexEvent::ItemCompleted(params)),
        "turn/completed" => Some(CodexEvent::TurnCompleted(params)),
        "error" => Some(CodexEvent::Error(
            params
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("codex 报告错误")
                .to_string(),
        )),
        _ => None, // 未知通知宽容忽略（协议演进不致命）。
    };
    if let Some(event) = event {
        let _ = tx.send(event);
    }
}

/// 协议事件 → 统一 [`AgentEvent`]（一个协议事件可能拆出多个统一事件）。
pub fn to_agent_events(event: CodexEvent) -> Vec<AgentEvent> {
    match event {
        CodexEvent::Ready => Vec::new(),
        CodexEvent::MessageDelta { item_id, delta, .. } => {
            vec![AgentEvent::MessageDelta { item_id, delta }]
        }
        CodexEvent::ItemCompleted(params) => {
            let Some(item) = params.get("item") else { return Vec::new() };
            let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let str_field = |k: &str| {
                item.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()
            };
            match kind {
                "commandExecution" => {
                    let command = str_field("command");
                    if command.is_empty() {
                        return Vec::new();
                    }
                    vec![AgentEvent::CommandExecuted { command, status: str_field("status") }]
                }
                "fileChange" => {
                    let paths = item
                        .get("changes")
                        .and_then(|v| v.as_array())
                        .map(|cs| {
                            cs.iter()
                                .filter_map(|c| c.get("path").and_then(|v| v.as_str()))
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    vec![AgentEvent::FileChanged { paths }]
                }
                "agentMessage" => {
                    vec![AgentEvent::MessageCompleted {
                        item_id: str_field("id"),
                        text: str_field("text"),
                    }]
                }
                _ => Vec::new(),
            }
        }
        CodexEvent::TurnCompleted(_) => vec![AgentEvent::TurnCompleted],
        CodexEvent::ApprovalRequest { request_id, command, .. } => {
            vec![AgentEvent::ApprovalRequest {
                request_id,
                description: format!("请求执行命令：{command}"),
            }]
        }
        CodexEvent::UserInputRequest { request_id, params } => {
            let questions = params
                .get("questions")
                .and_then(|v| v.as_array())
                .map(|qs| {
                    qs.iter()
                        .enumerate()
                        .map(|(ix, q)| {
                            let field = |k: &str| {
                                q.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()
                            };
                            let id = field("id");
                            super::AgentQuestion {
                                // 协议 id 缺失时按序号兜底，保证回答仍能映射回去。
                                id: if id.is_empty() { format!("q{ix}") } else { id },
                                text: {
                                    let t = field("question");
                                    if t.is_empty() { field("header") } else { t }
                                },
                                options: q
                                    .get("options")
                                    .and_then(|v| v.as_array())
                                    .map(|os| {
                                        os.iter()
                                            .filter_map(|o| {
                                                o.get("label").and_then(|v| v.as_str())
                                            })
                                            .map(str::to_string)
                                            .collect()
                                    })
                                    .unwrap_or_default(),
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            vec![AgentEvent::UserInputRequest { request_id, questions }]
        }
        CodexEvent::OtherRequest { request_id, method, .. } => {
            vec![AgentEvent::OtherRequest { request_id, method }]
        }
        CodexEvent::Error(msg) => vec![AgentEvent::Error(msg)],
        CodexEvent::Disconnected(reason) => vec![AgentEvent::Disconnected(reason)],
    }
}

/// 本机 codex 原生可执行文件的 target triple（vendor 目录名）。
fn vendor_triple() -> &'static str {
    #[cfg(all(windows, target_arch = "x86_64"))]
    { "x86_64-pc-windows-msvc" }
    #[cfg(all(windows, target_arch = "aarch64"))]
    { "aarch64-pc-windows-msvc" }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    { "aarch64-apple-darwin" }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    { "x86_64-apple-darwin" }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    { "x86_64-unknown-linux-musl" }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    { "aarch64-unknown-linux-musl" }
}

/// 从 pnpm 的 codex.cmd 脚本文本推导原生 exe 路径。
///
/// 复刻 codex.js 的查找顺序：主包根/vendor/<triple>/bin →
/// 平台包 @openai/codex-<os>-<arch>/vendor/<triple>/bin（pnpm 实际布局）。
/// 路径经 canonicalize：pnpm 主包是符号链接，且脚本路径含 `..`。
fn native_from_cmd_script(text: &str, cmd_dir: &Path) -> Option<PathBuf> {
    // cmd 语义：%~dp0 总带尾分隔符。
    let dir_str = format!("{}{}", cmd_dir.to_string_lossy(), std::path::MAIN_SEPARATOR);
    let expanded = text.replace("%~dp0", &dir_str);
    let idx = expanded.find("codex.js")?;
    let start = expanded[..idx].rfind('"')? + 1;
    let js = PathBuf::from(format!("{}codex.js", &expanded[start..idx]));
    // js = <包根>/bin/codex.js
    let pkg = js.parent()?.parent()?.canonicalize().ok()?;
    let exe_name = if cfg!(windows) { "codex.exe" } else { "codex" };
    let vendor_exe = |root: &Path| {
        root.join("vendor")
            .join(vendor_triple())
            .join("bin")
            .join(exe_name)
    };
    // 1) 主包自带 vendor（npm/bun 布局）。
    let direct = vendor_exe(&pkg);
    if direct.is_file() {
        return Some(direct);
    }
    // 2) 平台包（pnpm 布局）：按 Node require.resolve 语义从主包向上
    //    逐级找 node_modules/@openai/codex-<os>-<arch>（pnpm 把平台包
    //    放在 .pnpm/<主包>/node_modules 下，与主包同级而非其内部）。
    let platform_pkg = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "codex-win32-x64",
        ("windows", "aarch64") => "codex-win32-arm64",
        ("linux", "x86_64") => "codex-linux-x64",
        ("linux", "aarch64") => "codex-linux-arm64",
        ("macos", "x86_64") => "codex-darwin-x64",
        ("macos", "aarch64") => "codex-darwin-arm64",
        _ => return None,
    };
    let mut cur: &Path = &pkg;
    loop {
        let platform = cur.join("node_modules").join("@openai").join(platform_pkg);
        let exe = vendor_exe(&platform);
        if exe.is_file() {
            return Some(exe);
        }
        match cur.parent() {
            Some(parent) if parent != cur => cur = parent,
            _ => return None,
        }
    }
}

/// 解析原生 codex 可执行文件，避开包管理器 shim 链。
///
/// 顺序：PATH 中各目录的 codex.cmd（pnpm）推导 vendor 原生 exe →
/// PATH 中直接摆放的 codex.exe（同目录无 shim 标记）→ 回退 "codex"。
pub fn resolve_codex_bin() -> PathBuf {
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let cmd = dir.join("codex.cmd");
            if let Ok(text) = std::fs::read_to_string(&cmd)
                && let Some(exe) = native_from_cmd_script(&text, &dir) {
                    return exe;
                }
            let exe = dir.join(if cfg!(windows) { "codex.exe" } else { "codex" });
            // 同目录有 shim 标记说明 exe 只是转发器，跳过。
            if exe.is_file() && !dir.join("codex.shim").exists() && !cmd.exists() {
                return exe;
            }
        }
    }
    PathBuf::from("codex")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_inner() -> Arc<Inner> {
        // 仅测试 dispatch 的纯逻辑，不拉起真实进程。
        Arc::new(Inner {
            stdin: tokio::sync::Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(1),
            runtime: SharedRuntime::new(
                tokio::runtime::Builder::new_current_thread().build().unwrap(),
            ),
            _child: Mutex::new(
                Command::new("cmd").arg("/c").arg("exit").spawn().expect("spawn test child"),
            ),
            stderr_tail: Arc::new(Mutex::new(VecDeque::new())),
        })
    }

    #[test]
    fn extra_roots_params_serializes_absolute_paths() {
        // 协议（v2 SkillsExtraRootsSetParams）：{"extraRoots": [绝对路径…]}，
        // camelCase 键名；空表也要能序列化（挂载清空语义）。
        let roots = [PathBuf::from("D:/app/skills")];
        let params = extra_roots_params(&roots);
        assert_eq!(params, json!({"extraRoots": ["D:/app/skills"]}));
        assert_eq!(extra_roots_params(&[]), json!({"extraRoots": []}));
    }

    #[test]
    fn dispatch_response_resolves_pending() {
        let inner = test_inner();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (otx, orx) = oneshot::channel();
        inner.pending.lock().unwrap().insert(7, otx);
        dispatch(
            &inner,
            &tx,
            json!({"jsonrpc":"2.0","id":7,"result":{"ok":true}}),
        );
        assert_eq!(orx.blocking_recv().unwrap().unwrap()["ok"], true);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn dispatch_error_response() {
        let inner = test_inner();
        let (tx, _rx) = mpsc::unbounded_channel();
        let (otx, orx) = oneshot::channel();
        inner.pending.lock().unwrap().insert(3, otx);
        dispatch(
            &inner,
            &tx,
            json!({"jsonrpc":"2.0","id":3,"error":{"message":"boom"}}),
        );
        assert_eq!(orx.blocking_recv().unwrap().unwrap_err(), "boom");
    }

    #[test]
    fn dispatch_delta_notification() {
        let inner = test_inner();
        let (tx, mut rx) = mpsc::unbounded_channel();
        dispatch(
            &inner,
            &tx,
            json!({"jsonrpc":"2.0","method":"item/agentMessage/delta",
                   "params":{"threadId":"t1","itemId":"i1","delta":"你好"}}),
        );
        match rx.try_recv().unwrap() {
            CodexEvent::MessageDelta { thread_id, delta, .. } => {
                assert_eq!(thread_id, "t1");
                assert_eq!(delta, "你好");
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn dispatch_approval_request() {
        let inner = test_inner();
        let (tx, mut rx) = mpsc::unbounded_channel();
        dispatch(
            &inner,
            &tx,
            json!({"jsonrpc":"2.0","id":"req-1","method":"item/commandExecution/requestApproval",
                   "params":{"threadId":"t1","itemId":"i1","command":"ls -la"}}),
        );
        match rx.try_recv().unwrap() {
            CodexEvent::ApprovalRequest { request_id, command, .. } => {
                assert_eq!(request_id, json!("req-1"));
                assert_eq!(command, "ls -la");
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn dispatch_unknown_notification_ignored() {
        let inner = test_inner();
        let (tx, mut rx) = mpsc::unbounded_channel();
        dispatch(
            &inner,
            &tx,
            json!({"jsonrpc":"2.0","method":"some/future/notification","params":{}}),
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn dispatch_user_input_request() {
        let inner = test_inner();
        let (tx, mut rx) = mpsc::unbounded_channel();
        dispatch(
            &inner,
            &tx,
            json!({"jsonrpc":"2.0","id":9,"method":"item/tool/requestUserInput",
                   "params":{"threadId":"t","turnId":"u","itemId":"i","isBlocking":true,
                             "questions":[{"id":"q1","header":"名称","question":"模块名称？"}]}}),
        );
        match rx.try_recv().unwrap() {
            CodexEvent::UserInputRequest { request_id, params } => {
                assert_eq!(request_id, json!(9));
                assert_eq!(params["questions"][0]["id"], "q1");
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn to_agent_events_normalizes_items_and_turn() {
        // agentMessage → MessageCompleted；commandExecution → CommandExecuted。
        let events = to_agent_events(CodexEvent::ItemCompleted(json!({
            "item": {"type": "agentMessage", "id": "i1", "text": "你好"}
        })));
        assert!(matches!(&events[0], AgentEvent::MessageCompleted { item_id, text }
            if item_id == "i1" && text == "你好"));
        let events = to_agent_events(CodexEvent::ItemCompleted(json!({
            "item": {"type": "commandExecution", "command": "cargo test", "status": "completed"}
        })));
        assert!(matches!(&events[0], AgentEvent::CommandExecuted { command, status }
            if command == "cargo test" && status == "completed"));
        let events = to_agent_events(CodexEvent::ItemCompleted(json!({
            "item": {"type": "fileChange", "changes": [{"path": "a.rs"}, {"path": "b.rs"}]}
        })));
        assert!(matches!(&events[0], AgentEvent::FileChanged { paths } if paths == &["a.rs", "b.rs"]));
        assert!(matches!(
            to_agent_events(CodexEvent::TurnCompleted(json!({})))[0],
            AgentEvent::TurnCompleted
        ));
        // 未知 item 类型宽容忽略。
        assert!(to_agent_events(CodexEvent::ItemCompleted(json!({"item": {"type": "future"}}))).is_empty());
    }

    #[test]
    fn to_agent_events_maps_requests_and_disconnect() {
        let events = to_agent_events(CodexEvent::ApprovalRequest {
            request_id: json!(1),
            thread_id: "t".into(),
            command: "rm -rf x".into(),
            params: json!({}),
        });
        assert!(matches!(&events[0], AgentEvent::ApprovalRequest { description, .. }
            if description.contains("rm -rf x")));
        let events = to_agent_events(CodexEvent::UserInputRequest {
            request_id: json!(2),
            params: json!({"questions": [{"id": "module_name", "question": "模块名称？"}]}),
        });
        assert!(matches!(&events[0], AgentEvent::UserInputRequest { questions, .. }
            if questions.len() == 1
                && questions[0].id == "module_name"
                && questions[0].text == "模块名称？"));
        // 缺 id 时按序号兜底；缺 question 时退回 header；options 提取 label。
        let events = to_agent_events(CodexEvent::UserInputRequest {
            request_id: json!(3),
            params: json!({"questions": [
                {"header": "名称"},
                {"id": "q2", "question": "选哪个？", "options": [{"label": "甲"}, {"label": "乙"}]}
            ]}),
        });
        let AgentEvent::UserInputRequest { questions, .. } = &events[0] else { panic!() };
        assert_eq!(questions[0].id, "q0");
        assert_eq!(questions[0].text, "名称");
        assert_eq!(questions[1].options, vec!["甲".to_string(), "乙".to_string()]);
        assert!(matches!(
            to_agent_events(CodexEvent::Disconnected("boom".into()))[0],
            AgentEvent::Disconnected(_)
        ));
    }

    #[test]
    fn native_exe_derived_from_pnpm_cmd_script() {
        // 模拟 pnpm codex.cmd 的真实文本（%~dp0 变量 + 引号路径 + .. 段）。
        let dir = std::env::temp_dir().join("duang-codex-resolve-test");
        let _ = std::fs::remove_dir_all(&dir);
        let pkg = dir.join("global/v11/hash/node_modules/@openai/codex");
        // pnpm 布局：vendor 在平台包里，主包只有 bin/node_modules。
        let platform = pkg.join("node_modules/@openai").join(match (std::env::consts::OS, std::env::consts::ARCH) {
            ("windows", "x86_64") => "codex-win32-x64",
            ("windows", "aarch64") => "codex-win32-arm64",
            ("linux", "x86_64") => "codex-linux-x64",
            ("linux", "aarch64") => "codex-linux-arm64",
            ("macos", "x86_64") => "codex-darwin-x64",
            ("macos", "aarch64") => "codex-darwin-arm64",
            _ => unreachable!(),
        });
        let exe = platform.join("vendor").join(vendor_triple()).join("bin").join(if cfg!(windows) { "codex.exe" } else { "codex" });
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"stub").unwrap();
        std::fs::create_dir_all(pkg.join("bin")).unwrap();
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let script = format!(
            "@SETLOCAL\n@IF EXIST \"%~dp0node.exe\" (\n  \"%~dp0node.exe\"  \"%~dp0..\\global\\v11\\hash\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\n) ELSE (\n  node  \"%~dp0..\\global\\v11\\hash\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\n)\n"
        );
        let got = native_from_cmd_script(&script, &bin_dir).expect("应推导出原生 exe");
        assert_eq!(got.canonicalize().unwrap(), exe.canonicalize().unwrap());
        // 脚本指向的包不存在 → None（回退 shim）。
        let missing = native_from_cmd_script("\"%~dp0..\\nope\\codex.js\"", &bin_dir);
        assert!(missing.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn disconnect_reason_includes_stderr_tail() {
        let inner = test_inner();
        {
            let mut tail = inner.stderr_tail.lock().unwrap();
            for i in 0..(STDERR_TAIL + 10) {
                if tail.len() >= STDERR_TAIL {
                    tail.pop_front();
                }
                tail.push_back(format!("line {i}"));
            }
        }
        let reason = disconnect_reason(&inner, "app-server 已退出");
        assert!(reason.starts_with("app-server 已退出"));
        assert!(reason.contains("stderr:"));
        assert!(reason.contains(&format!("line {}", STDERR_TAIL + 9)));
        assert!(!reason.contains("line 0"));
    }
}