//! 联调探针：验证 codex app-server JSONL 客户端与本机 codex-cli 0.172.0 的握手。
//! 用法：probe.exe <项目目录>
//! 只读验证：initialize → initialized → thread/start（read-only sandbox），不发消息、不写盘。

use duang_agent_app::agent::codex::CodexClient;
use std::path::PathBuf;

fn main() {
    let cwd = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("D:\\WORK\\duang-agent"));
    let (client, mut rx) = match CodexClient::spawn("codex", Some(&cwd)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("FAIL spawn: {e}");
            std::process::exit(1);
        }
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = rt.block_on(async {
        let init = client.initialize().await?;
        println!("OK initialize: {}", serde_json::to_string(&init).unwrap_or_default());
        let thread_id = client.start_thread(&cwd).await?;
        println!("OK thread/start: {thread_id}");
        Ok::<(), String>(())
    });
    // 排空已到达的事件（握手期间可能有 thread/started 等通知）。
    while let Ok(ev) = rx.try_recv() {
        println!("EVENT: {ev:?}");
    }
    client.shutdown();
    match result {
        Ok(()) => println!("PROBE PASS"),
        Err(e) => {
            eprintln!("FAIL: {e}");
            std::process::exit(1);
        }
    }
}