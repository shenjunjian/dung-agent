//! codex app-server 接入：tokio 拉起 `codex app-server` 子进程，stdin/stdout JSONL
//! （JSON-RPC 2.0）通信，事件经 unbounded channel 桥接 gpui 主循环。
//!
//! 协议依据本机 codex-cli 0.172.0 生成的 JSON Schema
//! （`codex app-server generate-json-schema`）。原计划的 git 依赖
//! codex-app-server-protocol 因网络无法克隆，按计划声明的降级路线
//! 改为手写最小客户端：只覆盖本应用用到的方法，未知消息宽容忽略。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};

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
    /// 子进程退出 / IO 断开。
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
    /// Arc 持有：pending 的异步任务也持有一份。若直接内嵌 Runtime，
    /// 最后一个克隆在 tokio worker 上被丢弃时会触发
    /// 「Cannot drop a runtime in a context where blocking is not allowed」panic，
    /// 直接闪退整个应用。Arc 保证 Runtime 只在 gpui 主线程释放。
    runtime: Arc<tokio::runtime::Runtime>,
    _child: Mutex<Child>,
}

impl CodexClient {
    /// 拉起 `codex app-server`（stdio JSONL）。调用方负责把 events 接收端
    /// 桥接到 gpui（见 ui 层的 pump）。
    pub fn spawn(
        codex_bin: &str,
        cwd: Option<&Path>,
    ) -> std::io::Result<(Self, mpsc::UnboundedReceiver<CodexEvent>)> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let runtime = Arc::new(runtime);
        let mut cmd = Command::new(codex_bin);
        cmd.arg("app-server")
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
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

        let (tx, rx) = mpsc::unbounded_channel();
        let inner = Arc::new(Inner {
            stdin: tokio::sync::Mutex::new(Some(stdin)),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(1),
            runtime,
            _child: Mutex::new(child),
        });

        // 读循环：逐行解析 JSONL，分发响应/通知/服务端请求。
        let reader_inner = inner.clone();
        let reader_keepalive = inner.runtime.clone();
        inner.runtime.spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            loop {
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
                    Ok(None) => {
                        fail_pending(&reader_inner, "app-server 已退出");
                        let _ = tx.send(CodexEvent::Disconnected("app-server 已退出".into()));
                        break;
                    }
                    Err(e) => {
                        fail_pending(&reader_inner, &format!("读取失败: {e}"));
                        let _ = tx.send(CodexEvent::Disconnected(format!("读取失败: {e}")));
                        break;
                    }
                }
            }
            // reader_inner 先于 keepalive 释放：Runtime 不会在 worker 上 Drop。
            drop(reader_inner);
            drop(reader_keepalive);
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
        let handle = inner.runtime.handle().clone();
        // 任务持有 runtime 的 Arc：即使 UI 侧已释放全部句柄，
        // Runtime 也不会恰好在 worker 线程上被 Drop（那会 panic 闪退）。
        let runtime_keepalive = inner.runtime.clone();
        handle
            .spawn(async move {
                let write_result = async {
                    let mut guard = inner.stdin.lock().await;
                    let Some(stdin) = guard.as_mut() else {
                        return Err("stdin 已关闭".to_string());
                    };
                    stdin.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
                    stdin.flush().await.map_err(|e| e.to_string())
                }
                .await;
                // 显式顺序释放：Inner 先走，keepalive 最后走，
                // Runtime 不会恰好在 worker 线程上 Drop（那会 abort 闪退）。
                drop(inner);
                drop(runtime_keepalive);
                write_result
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

    /// 启动会话线程。cwd = 目标项目根；sandbox 只读（grill 阶段不写盘，
    /// 落盘由应用自己完成）；approvalPolicy never（只读无需审批）。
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

    /// 回复命令执行审批。decision: accept | acceptForSession | decline | cancel。
    pub async fn respond_approval(&self, request_id: Value, decision: &str) -> Result<(), String> {
        self.respond(request_id, json!({"decision": decision})).await
    }

    /// 回复 request_user_input：question id → 答案列表。
    pub async fn respond_user_input(
        &self,
        request_id: Value,
        answers: HashMap<String, Vec<String>>,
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
        // 任务额外持有 runtime 的 Arc：任务结束时 client 在 worker 上被 Drop，
        // 若它是最后一个 Inner 引用，内嵌 Runtime 会在异步上下文里 Drop → panic 闪退。
        // keepalive 保证 Inner 先于这份 Arc 释放，Runtime 最终只在主线程 Drop。
        let runtime_keepalive = self.inner.runtime.clone();
        self.inner.runtime.spawn(async move {
            let result = f(client).await;
            drop(runtime_keepalive);
            result
        })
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

/// 查找本机 codex 可执行文件（PATH 中的 codex；Windows 下 codex.cmd 由
/// Command 自动解析）。找不到时返回 "codex" 让 spawn 报错给界面。
pub fn codex_bin() -> PathBuf {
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
            runtime: Arc::new(
                tokio::runtime::Builder::new_current_thread().build().unwrap(),
            ),
            _child: Mutex::new(
                Command::new("cmd").arg("/c").arg("exit").spawn().expect("spawn test child"),
            ),
        })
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
}