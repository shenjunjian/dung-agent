//! 联调探针：验证 opencode serve → session → prompt → SSE 全链路。
//! 用法：opencode_probe.exe <项目目录>
//! 只发一条不触发工具的最小消息，验证流式回复与 turn 结束信号。

use std::path::PathBuf;
use std::time::Duration;

use duang_agent_app::agent::opencode::OpencodeClient;
use duang_agent_app::agent::{AgentEvent, SessionMode};

fn main() {
    let cwd = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("D:\\WORK\\duang-agent"));
    let (client, mut rx) = match OpencodeClient::spawn(Some(&cwd)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("FAIL spawn: {e}");
            std::process::exit(1);
        }
    };
    println!("OK spawn, version = {:?}", client.version());
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = rt.block_on(async {
        let session = client.start_session(&cwd, SessionMode::ReadOnly).await?;
        println!("OK session: {session}");
        client
            .start_turn(&session, "请直接回复两个字：收到。不要执行任何工具。")
            .await?;
        println!("OK prompt posted");
        let mut text = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err("等待 turn 完成超时".to_string());
            }
            let event = tokio::time::timeout(remaining, rx.recv())
                .await
                .map_err(|_| "等待事件超时".to_string())?
                .ok_or("事件通道关闭")?;
            match event {
                AgentEvent::MessageDelta { delta, .. } => text.push_str(&delta),
                AgentEvent::MessageCompleted { text: t, .. } => {
                    println!("OK message completed: {t:?}");
                }
                AgentEvent::TurnCompleted => {
                    println!("OK turn completed, streamed text = {text:?}");
                    return Ok(());
                }
                AgentEvent::Disconnected(reason) => return Err(format!("断开: {reason}")),
                AgentEvent::Error(e) => return Err(format!("错误: {e}")),
                other => println!("EVENT: {other:?}"),
            }
        }
    });
    client.shutdown();
    match result {
        Ok(()) => println!("PROBE PASS"),
        Err(e) => {
            eprintln!("FAIL: {e}");
            std::process::exit(1);
        }
    }
}