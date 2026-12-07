//! 临时探针：验证 grill 可写会话下 AI 自行落盘的真实链路。
//! 用完整 grill 提示词 + 模拟用户答复，检查磁盘产物与 commit 范围。
use std::path::PathBuf;
use std::time::Duration;

use duang_agent_app::agent::{AgentClient, AgentEvent, AgentKind, SessionMode};
use duang_agent_app::data::ModuleKind;
use duang_agent_app::grill;

fn main() {
    let kind = match std::env::args().nth(1).as_deref() {
        Some("opencode") => AgentKind::Opencode,
        _ => AgentKind::Codex,
    };
    let cwd = PathBuf::from(std::env::args().nth(2).expect("需要项目目录参数"));
    let (client, mut rx) = AgentClient::spawn(kind, Some(&cwd)).expect("spawn");
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let prompt = grill::build_grill_prompt(
        ModuleKind::Container,
        "new_container_1",
        None,
        "# new_container_1\n\n容器模块\n",
        "这是一个新建的空白模块。模块 id 定为 login_container，名称定为「登录模块容器」，\
         父路径就是项目根。容器只容纳子模块、自身无代码，暂不规划子模块。\
         清单字段已全部确定，请直接完成落盘，不要再追问我。",
        None,
        Some("."),
    );

    let sid = rt.block_on(async {
        // 与修复后的 grill 一致：可写会话。
        let s = client.start_session(&cwd, SessionMode::WorkspaceWrite).await?;
        println!("SESSION {s}");
        client.start_turn(&s, &prompt).await?;
        println!("TURN POSTED");
        Ok::<String, String>(s)
    })
    .unwrap();

    let mut output = String::new();
    rt.block_on(async {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(240);
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                println!("TIMEOUT");
                break;
            }
            let Ok(Some(ev)) = tokio::time::timeout(left, rx.recv()).await else {
                println!("CHANNEL END");
                break;
            };
            match ev {
                AgentEvent::MessageDelta { delta, .. } => output.push_str(&delta),
                AgentEvent::MessageCompleted { text, .. } => {
                    if output.is_empty() {
                        output.push_str(&text);
                    }
                }
                AgentEvent::CommandExecuted { command, .. } => println!("CMD {command}"),
                AgentEvent::FileChanged { paths } => println!("FILE {paths:?}"),
                AgentEvent::ApprovalRequest { request_id, description } => {
                    println!("APPROVAL {description}");
                    let _ = client
                        .respond(request_id, duang_agent_app::agent::RequestReply::Accept)
                        .await;
                }
                AgentEvent::TurnCompleted => {
                    println!("TURN COMPLETED");
                    break;
                }
                AgentEvent::Disconnected(r) => {
                    println!("DISCONNECTED {r}");
                    break;
                }
                AgentEvent::Error(e) => println!("ERR {e}"),
                _ => {}
            }
        }
    });
    let _ = sid;
    client.shutdown();

    println!("=== 收敛标记解析 ===");
    println!("name={:?}", grill::extract_confirmed_name(&output));
    println!("id={:?}", grill::extract_confirmed_id(&output));
    println!("=== 磁盘产物 ===");
    let spec = cwd.join("login_container/AGENTS.md");
    println!("AGENTS.md exists={}", spec.exists());
    if let Ok(t) = std::fs::read_to_string(&spec) {
        println!("--- 内容 ---\n{t}\n------------");
    }
    if let Ok(t) = std::fs::read_to_string(cwd.join("duang.json")) {
        println!("duang.json = {t}");
    }
    println!("=== AI 回复尾部 ===");
    let tail: String = output.chars().rev().take(600).collect::<Vec<_>>().into_iter().rev().collect();
    println!("{tail}");
}