//! 联调探针：验证 codex app-server JSONL 客户端与本机 codex-cli 0.172.0 的握手。
//! 用法：probe.exe <项目目录>
//! 只读验证：initialize → initialized → skills/extraRoots/set（挂载应用本地
//! skills/，ADR-0006）→ skills/list（核实本地 skill 可被发现）→ thread/start
//! （read-only sandbox），不发消息、不写盘。
//! 旧版 codex 无 extraRoots 方法时打印 WARN 并继续（与应用侧降级行为一致）。

use duang_agent_app::agent::codex::CodexClient;
use duang_agent_app::data::local_skills;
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
        // 挂载应用本地 skills 根并核实（exe 旁 skills/，开发时回退仓库根）。
        match local_skills::resolve_skills_dir() {
            Some(root) => {
                println!("本地 skills 根: {}", root.display());
                match client.set_extra_skill_roots(&[root.clone()]).await {
                    Ok(()) => {
                        println!("OK skills/extraRoots/set");
                        let listed = client.list_skills(&cwd).await?;
                        let text = serde_json::to_string(&listed).unwrap_or_default();
                        // 核实两个必备技能真实可被发现（含 ui-ux-pro 嵌套子技能）。
                        for name in ["duang-develop", "ui-ux-pro-max"] {
                            if text.contains(name) {
                                println!("OK skills/list 发现 {name}");
                            } else {
                                return Err(format!("skills/list 未发现 {name}: {text}"));
                            }
                        }
                    }
                    Err(e) => {
                        // 旧版 codex 不支持该方法：与应用侧一致，警告降级。
                        println!("WARN skills/extraRoots/set 失败（旧版 codex？）: {e}");
                    }
                }
            }
            None => println!("WARN 未找到本地 skills/ 目录，跳过挂载验证"),
        }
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