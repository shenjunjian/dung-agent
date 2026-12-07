//! opencode-cli 接入（移植 wu/crates/agent_harness/src/opencode 的方案）：
//! 拉起私有 `opencode serve --port <随机空闲端口> --hostname 127.0.0.1`，
//! 随机密码 env + Basic Auth，走本地 HTTP + SSE（v2 API）。
//!
//! 不走 ACP：wu 实测 opencode 的 ACP turn 结束信号不可靠（见其 opencode.rs
//! 文件头注释）。协议事实依据本机 opencode v2.4.5 探针实测：
//! - GET /api/info → {version, ...}（健康探测顺带拿 CLI 版本）
//! - POST /api/session {location:{directory}} → {data:{id}}
//! - POST /api/session/{id}/prompt {text, files:[]}（异步投递，回复走 SSE）
//! - GET /api/event（Accept: text/event-stream）→ {type, data} 帧
//! - POST /api/session/{id}/interrupt、/permission/{id}/reply {decision}
//!
//! 进程链约定与 codex 相同：PATH 中的 opencode 往往是包管理器 shim，
//! GUI 无控制台下 stdio/子进程链可能中途断开，优先解析原生 opencode.exe。

mod events;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

use super::{AgentEvent, RequestReply, SessionMode, SharedRuntime};
use events::FeedState;

const STDERR_TAIL: usize = 40;
const HEALTH_POLL: Duration = Duration::from_millis(200);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
const CALL_TIMEOUT: Duration = Duration::from_secs(60);
const SERVER_USERNAME: &str = "opencode";

/// 客户端句柄：clone 后可在任意线程发送请求。
#[derive(Clone)]
pub struct OpencodeClient {
    inner: Arc<Inner>,
}

struct Inner {
    runtime: SharedRuntime,
    http: reqwest::Client,
    base: String,
    auth: String,
    child: Mutex<Child>,
    /// 当前会话 id（SSE 是全局总线，按它过滤事件）。
    session: Mutex<Option<String>>,
    version: Mutex<Option<String>>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

impl OpencodeClient {
    /// 拉起私有 serve 并等待健康（阻塞至就绪，调用方放后台线程）。
    pub fn spawn(
        cwd: Option<&Path>,
    ) -> std::io::Result<(Self, mpsc::UnboundedReceiver<AgentEvent>)> {
        let runtime = SharedRuntime::build()?;
        let bin = resolve_opencode_bin();
        let port = free_localhost_port()
            .ok_or_else(|| std::io::Error::other("无可用本地端口"))?;
        let password = random_password();
        let mut cmd = Command::new(&bin);
        cmd.arg("serve")
            .arg("--port")
            .arg(port.to_string())
            .arg("--hostname")
            .arg("127.0.0.1")
            .env("OPENCODE_PASSWORD", &password)
            .env("OPENCODE_SERVER_PASSWORD", &password)
            .env("OPENCODE_SERVER_USERNAME", SERVER_USERNAME)
            .env("OPENCODE_CLIENT", "duang-agent")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        let mut child = runtime.block_on(async { cmd.spawn() })?;
        let stderr = child.stderr.take().expect("piped stderr");
        let stderr_tail: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
        {
            let tail = stderr_tail.clone();
            runtime.spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let mut tail = tail.lock().unwrap();
                    if tail.len() >= STDERR_TAIL {
                        tail.pop_front();
                    }
                    tail.push_back(line);
                }
            });
        }
        let auth = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD
                .encode(format!("{SERVER_USERNAME}:{password}"))
        );
        let http = reqwest::Client::builder()
            // 回环地址的密码绝不能经系统代理外泄。
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .build()
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        let inner = Arc::new(Inner {
            runtime: runtime.clone(),
            http,
            base: format!("http://127.0.0.1:{port}"),
            auth,
            child: Mutex::new(child),
            session: Mutex::new(None),
            version: Mutex::new(None),
            stderr_tail,
        });
        // 等待健康：/api/info 返回 version 即就绪（顺带记录 CLI 版本）。
        let probe = inner.clone();
        let ready = runtime.block_on(async move {
            let deadline = tokio::time::Instant::now() + STARTUP_TIMEOUT;
            loop {
                if let Ok(mut child) = probe.child.lock()
                    && let Ok(Some(status)) = child.try_wait() {
                        return Err(format!(
                            "opencode serve 已退出（{status}）{}",
                            stderr_suffix(&probe)
                        ));
                    }
                if let Ok(resp) = probe
                    .request(reqwest::Method::GET, "/api/info")
                    .timeout(Duration::from_secs(2))
                    .send()
                    .await
                    && resp.status().is_success()
                    && let Ok(body) = resp.json::<Value>().await
                    && let Some(version) = body.get("version").and_then(Value::as_str) {
                        *probe.version.lock().unwrap() = Some(version.to_string());
                        return Ok(());
                    }
                if tokio::time::Instant::now() >= deadline {
                    return Err(format!(
                        "opencode serve {}s 内未就绪{}",
                        STARTUP_TIMEOUT.as_secs(),
                        stderr_suffix(&probe)
                    ));
                }
                tokio::time::sleep(HEALTH_POLL).await;
            }
        });
        if let Err(reason) = ready {
            let _ = inner.child.lock().unwrap().start_kill();
            return Err(std::io::Error::other(reason));
        }
        let (tx, rx) = mpsc::unbounded_channel();
        // SSE 泵：断线自动重连；持续失败或子进程退出 → Disconnected。
        let pump = inner.clone();
        inner.runtime.spawn(async move {
            let mut failures: u32 = 0;
            let mut feed = FeedState::default();
            loop {
                if tx.is_closed() {
                    return;
                }
                let response = pump
                    .request(reqwest::Method::GET, "/api/event")
                    .header(reqwest::header::ACCEPT, "text/event-stream")
                    .send()
                    .await;
                if let Ok(resp) = response
                    && resp.status().is_success() {
                        failures = 0;
                        stream_sse(&pump, &tx, resp, &mut feed).await;
                        if tx.is_closed() {
                            return;
                        }
                    }
                // 子进程已退出：不再重连，直接报断开。
                if let Ok(mut child) = pump.child.lock()
                    && let Ok(Some(status)) = child.try_wait() {
                        let _ = tx.send(AgentEvent::Disconnected(format!(
                            "opencode serve 已退出（{status}）{}",
                            stderr_suffix(&pump)
                        )));
                        return;
                    }
                failures += 1;
                if failures > 40 {
                    let _ = tx.send(AgentEvent::Disconnected(format!(
                        "opencode 事件流重连失败{}",
                        stderr_suffix(&pump)
                    )));
                    return;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        });
        Ok((Self { inner }, rx))
    }

    /// 本机 serve 报告的 CLI 版本（健康探测时记录）。
    pub fn version(&self) -> Option<String> {
        self.inner.version.lock().unwrap().clone()
    }

    /// 建会话。grill 与 rebuild 都需要写盘：opencode 的读写权限由其自身
    /// 权限配置决定（不接受 sandbox 参数），故忽略 mode；权限请求经
    /// ApprovalRequest 事件回传界面审批。
    pub async fn start_session(&self, cwd: &Path, _mode: SessionMode) -> Result<String, String> {
        let body = json!({"location": {"directory": cwd.to_string_lossy()}});
        let created = self.post_json("/api/session", &body).await?;
        let id = created
            .pointer("/data/id")
            .or_else(|| created.get("id"))
            .and_then(Value::as_str)
            .ok_or_else(|| format!("opencode 建会话响应缺少 id: {created}"))?
            .to_string();
        *self.inner.session.lock().unwrap() = Some(id.clone());
        // 沿用用户在 CLI/设置中选定的模型（config.model → recent 首项）。
        // 不设则服务端用默认模型，可能与用户所选不同甚至地域不可用。
        let conn = crate::data::settings::load_opencode_connection();
        if let (Some(provider), Some(model)) = (conn.provider, conn.model) {
            self.set_model(&id, &provider, &model).await?;
        }
        Ok(id)
    }

    /// 指定本会话使用的模型（POST /api/session/{id}/model）。
    ///
    /// 必须显式设置：API 新建的 session 不会继承 CLI/TUI 里选中的模型
    /// （那存在 state 的 model.json recent 里，只是 TUI 状态），不设就会
    /// 落到服务端默认模型上——实测表现为「This model is not available in
    /// your country」，而设置页显示的却是用户选的那个。
    pub async fn set_model(
        &self,
        session_id: &str,
        provider: &str,
        model: &str,
    ) -> Result<(), String> {
        self.post_json(
            &format!("/api/session/{session_id}/model"),
            &json!({"model": {"providerID": provider, "id": model}}),
        )
        .await
        .map(|_| ())
    }

    /// 发送一轮用户消息（异步投递，回复经 SSE 事件流返回）。
    pub async fn start_turn(&self, session_id: &str, text: &str) -> Result<(), String> {
        self.post_json(
            &format!("/api/session/{session_id}/prompt"),
            &json!({"text": text, "files": []}),
        )
        .await
        .map(|_| ())
    }

    /// 中断当前 turn。
    pub async fn interrupt(&self, session_id: &str) -> Result<(), String> {
        self.post_json(
            &format!("/api/session/{session_id}/interrupt"),
            &Value::Null,
        )
        .await
        .map(|_| ())
    }

    /// 回复服务端请求：权限审批 once/reject；提问表单 dismiss（DELETE）。
    pub async fn respond_reply(&self, request_id: Value, reply: RequestReply) -> Result<(), String> {
        let Some(id) = request_id.as_str() else {
            return Err("opencode 请求 id 不是字符串".into());
        };
        let Some(session_id) = self.inner.session.lock().unwrap().clone() else {
            return Err("opencode 会话尚未建立".into());
        };
        if id.starts_with("per_") {
            let decision = match reply {
                RequestReply::Accept => "once",
                _ => "reject",
            };
            self.post_json(
                &format!("/api/session/{session_id}/permission/{id}/reply"),
                &json!({"decision": decision}),
            )
            .await
            .map(|_| ())
        } else {
            // 表单（提问/其它）：dismiss = 取消表单，让会话继续。
            let resp = self
                .inner
                .request(
                    reqwest::Method::DELETE,
                    &format!("/api/session/{session_id}/form/{id}"),
                )
                .timeout(CALL_TIMEOUT)
                .send()
                .await
                .map_err(|e| format!("opencode DELETE form: {e}"))?;
            if resp.status().is_success() {
                Ok(())
            } else {
                Err(format!("opencode DELETE form: {}", resp.status()))
            }
        }
    }

    /// 真实回答提问表单：POST /api/session/{id}/form/{formId}/reply {answer:{key:value}}。
    ///
    /// 绝不能用 DELETE form 代替——那是「取消提问」，AI 拿不到答案就会
    /// 重复问同一个问题（实测教训，与 codex 回 decision 的错误等价）。
    pub async fn reply_question(
        &self,
        request_id: Value,
        questions: &[super::AgentQuestion],
        answers: Vec<(String, Vec<String>)>,
    ) -> Result<(), String> {
        let Some(id) = request_id.as_str() else {
            return Err("opencode 表单 id 不是字符串".into());
        };
        let Some(session_id) = self.inner.session.lock().unwrap().clone() else {
            return Err("opencode 会话尚未建立".into());
        };
        let answer = question_answer_payload(questions, &answers);
        if answer.is_empty() {
            return Err("opencode 提问没有可提交的答案".into());
        }
        self.post_json(
            &format!("/api/session/{session_id}/form/{id}/reply"),
            &json!({ "answer": answer }),
        )
        .await
        .map(|_| ())
    }

    /// 在客户端自己的 tokio runtime 上执行异步操作。
    pub fn run<F, Fut, R>(&self, f: F) -> tokio::task::JoinHandle<R>
    where
        F: FnOnce(Self) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        let client = self.clone();
        self.inner.runtime.spawn(async move { f(client).await })
    }

    /// 关闭 serve 子进程。
    pub fn shutdown(&self) {
        let _ = self.inner.child.lock().unwrap().start_kill();
    }

    async fn post_json(&self, path: &str, body: &Value) -> Result<Value, String> {
        let resp = self
            .inner
            .request(reqwest::Method::POST, path)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(body).map_err(|e| e.to_string())?)
            .timeout(CALL_TIMEOUT)
            .send()
            .await
            .map_err(|e| format!("opencode POST {path}: {e}"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("opencode POST {path}: {status} {}", truncate(&text, 300)));
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }
}

impl Inner {
    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base))
            .header(reqwest::header::AUTHORIZATION, &self.auth)
    }
}

/// 读 SSE 流：按空行切帧，取 data: 行解析 JSON，映射为统一事件。
async fn stream_sse(
    inner: &Arc<Inner>,
    tx: &mpsc::UnboundedSender<AgentEvent>,
    resp: reqwest::Response,
    feed: &mut FeedState,
) {
    let mut stream = resp.bytes_stream();
    let mut buffer: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.next().await {
        let Ok(bytes) = chunk else { return };
        buffer.extend_from_slice(&bytes);
        while let Some(pos) = buffer.windows(2).position(|w| w == b"\n\n") {
            let frame: Vec<u8> = buffer.drain(..pos + 2).collect();
            let Ok(frame) = std::str::from_utf8(&frame) else { continue };
            let Some(session_id) = inner.session.lock().unwrap().clone() else {
                continue;
            };
            for line in frame.lines() {
                let Some(data) = line
                    .strip_prefix("data: ")
                    .or_else(|| line.strip_prefix("data:"))
                else {
                    continue;
                };
                let Ok(event) = serde_json::from_str::<Value>(data) else { continue };
                for unified in feed.map(&event, &session_id) {
                    if tx.send(unified).is_err() {
                        return;
                    }
                }
            }
        }
    }
}

/// 构造 v2 form reply 的 answer 载荷（纯函数，便于单测）。
///
/// 键是 field.key（[`super::AgentQuestion::id`]）；单值取字符串，
/// 多值取数组（多选题）。没有答案的问题不进载荷，避免提交空串。
fn question_answer_payload(
    questions: &[super::AgentQuestion],
    answers: &[(String, Vec<String>)],
) -> serde_json::Map<String, Value> {
    let mut answer = serde_json::Map::new();
    for q in questions {
        let Some((_, labels)) = answers.iter().find(|(k, _)| k == &q.id) else { continue };
        let Some(first) = labels.first() else { continue };
        let value = if labels.len() == 1 { json!(first) } else { json!(labels) };
        answer.insert(q.id.clone(), value);
    }
    answer
}

fn stderr_suffix(inner: &Arc<Inner>) -> String {
    let tail = inner.stderr_tail.lock().unwrap();
    if tail.is_empty() {
        return String::new();
    }
    let lines: Vec<&str> = tail.iter().rev().take(5).rev().map(String::as_str).collect();
    format!("；stderr: {}", lines.join(" | "))
}

fn truncate(text: &str, cap: usize) -> String {
    let t = text.trim();
    if t.len() <= cap {
        return t.to_string();
    }
    let mut end = cap;
    while end > 0 && !t.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &t[..end])
}

fn free_localhost_port() -> Option<u16> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .ok()
}

/// 随机密码（时间戳 + 进程 id + 地址熵的混合，仅用于回环 Basic Auth）。
fn random_password() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for _ in 0..4 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0),
        );
        out.push_str(&format!("{:016x}", hasher.finish()));
    }
    out
}

/// 从 pnpm 的 opencode.cmd 脚本文本推导原生 exe 路径
/// （实测脚本直接引用 `.../@opencode/cli/bin/opencode.exe`）。
fn native_from_cmd_script(text: &str, cmd_dir: &Path) -> Option<PathBuf> {
    let dir_str = format!("{}{}", cmd_dir.to_string_lossy(), std::path::MAIN_SEPARATOR);
    let expanded = text.replace("%~dp0", &dir_str);
    let idx = expanded.find("opencode.exe")?;
    let start = expanded[..idx].rfind('"')? + 1;
    let exe = PathBuf::from(format!("{}opencode.exe", &expanded[start..idx]));
    exe.is_file().then(|| exe.canonicalize().unwrap_or(exe))
}

/// 解析原生 opencode 可执行文件，避开包管理器 shim 链。
///
/// 顺序：OPENCODE_EXECUTABLE 环境变量覆盖 → PATH 中 opencode.cmd 推导
/// 原生 exe → PATH 中直接摆放的 opencode.exe（无 shim 标记）→
/// ~/.opencode/bin → 回退 "opencode"。
pub fn resolve_opencode_bin() -> PathBuf {
    if let Some(path) = std::env::var_os("OPENCODE_EXECUTABLE") {
        return PathBuf::from(path);
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for cmd_name in ["opencode.cmd", "opencode.CMD"] {
                let cmd = dir.join(cmd_name);
                if let Ok(text) = std::fs::read_to_string(&cmd)
                    && let Some(exe) = native_from_cmd_script(&text, &dir) {
                        return exe;
                    }
            }
            let exe = dir.join(if cfg!(windows) { "opencode.exe" } else { "opencode" });
            if exe.is_file() && !dir.join("opencode.cmd").exists() {
                return exe;
            }
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let exe = PathBuf::from(home)
            .join(".opencode")
            .join("bin")
            .join(if cfg!(windows) { "opencode.exe" } else { "opencode" });
        if exe.is_file() {
            return exe;
        }
    }
    PathBuf::from("opencode")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_exe_derived_from_pnpm_cmd_script() {
        let dir = std::env::temp_dir().join("duang-opencode-resolve-test");
        let _ = std::fs::remove_dir_all(&dir);
        let pkg = dir.join("global/v11/hash/node_modules/@opencode/cli/bin");
        std::fs::create_dir_all(&pkg).unwrap();
        let exe = pkg.join("opencode.exe");
        std::fs::write(&exe, b"stub").unwrap();
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let script = "@SETLOCAL\n@\"%~dp0\\..\\global\\v11\\hash\\node_modules\\@opencode\\cli\\bin\\opencode.exe\"  %*\n";
        let got = native_from_cmd_script(script, &bin_dir).expect("应推导出原生 exe");
        assert_eq!(got.canonicalize().unwrap(), exe.canonicalize().unwrap());
        assert!(native_from_cmd_script("\"%~dp0..\\nope\\opencode.exe\"", &bin_dir).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn question_answer_payload_keys_by_field_key() {
        let qs = vec![
            super::super::AgentQuestion { id: "module_id".into(), text: "id？".into(), options: vec![] },
            super::super::AgentQuestion { id: "module_name".into(), text: "名称？".into(), options: vec![] },
        ];
        let answers = vec![
            ("module_id".to_string(), vec!["login_container".to_string()]),
            ("module_name".to_string(), vec!["登录模块容器".to_string()]),
        ];
        let got = question_answer_payload(&qs, &answers);
        // 单值 → 字符串；两个问题都要有值，否则 AI 会重复追问缺的那个。
        assert_eq!(got["module_id"], json!("login_container"));
        assert_eq!(got["module_name"], json!("登录模块容器"));
        // 多值 → 数组（多选题）。
        let multi = question_answer_payload(
            &qs[..1],
            &[("module_id".to_string(), vec!["a".to_string(), "b".to_string()])],
        );
        assert_eq!(multi["module_id"], json!(["a", "b"]));
        // 无答案的问题不进载荷。
        assert!(question_answer_payload(&qs, &[]).is_empty());
        assert!(question_answer_payload(&qs, &[("module_id".to_string(), vec![])]).is_empty());
    }

    #[test]
    fn random_password_is_long_and_varies() {
        let a = random_password();
        let b = random_password();
        assert!(a.len() >= 32);
        assert_ne!(a, b);
    }

    #[test]
    fn truncate_respects_char_boundary() {
        assert_eq!(truncate("short", 300), "short");
        let long = "汉".repeat(200);
        let t = truncate(&long, 301);
        assert!(t.ends_with('…'));
        assert!(t.len() <= 304);
    }
}