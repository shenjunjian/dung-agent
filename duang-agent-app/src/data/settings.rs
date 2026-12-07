//! 设置页数据层：读取本机 codex-cli 配置（只读、脱敏）与 skills 枚举，
//! 禁用状态持久化到应用配置目录。
//!
//! README 约定：配置页不修改大模型（用户用 cc-switch 自行修改），
//! 只允许启用/禁用某些 skill。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::agent::AgentKind;

use super::recent::app_config_dir;

/// codex 配置目录（~/.codex）。
pub fn codex_home() -> PathBuf {
    if let Some(home) = std::env::var_os("CODEX_HOME") {
        return PathBuf::from(home);
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".codex")
}

/// 只读的模型连接信息（展示用，API Key 脱敏）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConnectionInfo {
    pub cli_version: Option<String>,
    pub provider: Option<String>,
    pub provider_name: Option<String>,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub wire_api: Option<String>,
    /// 脱敏后的 key 摘要（如 `9c88…bcb4`）；无 key 为 None。
    pub api_key_digest: Option<String>,
    pub reasoning_effort: Option<String>,
}

/// 脱敏：保留首 4 尾 4，中间省略；短 key 全部遮蔽。
pub fn mask_secret(secret: &str) -> String {
    let n = secret.chars().count();
    if n <= 8 {
        return "•".repeat(n.max(4));
    }
    let head: String = secret.chars().take(4).collect();
    let tail: String = secret.chars().skip(n - 4).collect();
    format!("{head}…{tail}")
}

/// 从 config.toml 文本解析连接信息（纯函数，便于测试）。
pub fn parse_connection(toml_text: &str, cli_version: Option<String>) -> ConnectionInfo {
    let value: toml::Value = match toml_text.parse() {
        Ok(v) => v,
        Err(_) => return ConnectionInfo { cli_version, ..Default::default() },
    };
    let get = |k: &str| value.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let provider = get("model_provider");
    let provider_tbl = provider
        .as_deref()
        .and_then(|p| value.get("model_providers").and_then(|m| m.get(p)));
    let pget = |k: &str| {
        provider_tbl
            .and_then(|t| t.get(k))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    let key = pget("experimental_bearer_token")
        .or_else(|| pget("api_key"))
        .or_else(|| get("openai_api_key"));
    ConnectionInfo {
        cli_version,
        provider_name: pget("name").or_else(|| provider.clone()),
        provider,
        model: get("model"),
        base_url: pget("base_url"),
        wire_api: pget("wire_api"),
        api_key_digest: key.as_deref().map(mask_secret),
        reasoning_effort: get("model_reasoning_effort"),
    }
}

/// 读取本机 codex 连接信息（config.toml）。
///
/// CLI 版本不在此处获取：~/.codex/version.json 的 latest_version 是
/// 更新检查缓存（远端最新版），不是本机安装版本。真实版本由
/// [`detect_cli_version`] 执行 `codex --version` 异步取得后回填。
pub fn load_connection() -> ConnectionInfo {
    let home = codex_home();
    let text = fs::read_to_string(home.join("config.toml")).unwrap_or_default();
    parse_connection(&text, None)
}

/// 执行 `codex --version` 探测本机 CLI 版本（阻塞，放后台线程调用）。
///
/// Windows 下经 `cmd /C` 解析：PATH 里 codex 通常是 npm/pnpm 的 .cmd
/// shim，CreateProcess 只认 .exe，直接 spawn 会命中别处的旧版 codex.exe。
pub fn detect_cli_version() -> Option<String> {
    let output = {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let mut cmd = std::process::Command::new("cmd");
            cmd.args(["/C", "codex", "--version"]);
            // CREATE_NO_WINDOW：GUI 应用下拉起控制台子进程不弹终端窗口。
            cmd.creation_flags(0x0800_0000);
            cmd.output().ok()?
        }
        #[cfg(not(windows))]
        {
            std::process::Command::new("codex")
                .arg("--version")
                .output()
                .ok()?
        }
    };
    if !output.status.success() {
        return None;
    }
    parse_cli_version(&String::from_utf8_lossy(&output.stdout))
}

/// 解析 `codex --version` 输出（如 `codex-cli 0.172.0`）中的版本号。
/// opencode 输出 `opencode v2.4.5`，容许 v 前缀。
pub fn parse_cli_version(text: &str) -> Option<String> {
    let token = text.lines().next()?.split_whitespace().last()?;
    let token = token.strip_prefix('v').unwrap_or(token);
    token
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| token.to_string())
}

/// opencode 配置目录（XDG_CONFIG_HOME 或 ~/.config/opencode）。
pub fn opencode_config_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("opencode");
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("opencode")
}

/// opencode 状态目录（recent 模型记录所在）。
fn opencode_state_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_STATE_HOME") {
        return PathBuf::from(xdg).join("opencode");
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".local").join("state").join("opencode")
}

/// 从 opencode.json 文本 + model.json（recent）文本解析连接信息（纯函数）。
///
/// 模型选择：config 顶层 `model`（"provider/model"）→ recent 首项 →
/// 首个 provider 的首个模型。provider 详情（baseURL/apiKey）只对在
/// config.provider 中声明的自定义 provider 可得；内置 provider 只显示 id。
pub fn parse_opencode_connection(
    config_text: &str,
    recent_text: &str,
    cli_version: Option<String>,
) -> ConnectionInfo {
    let config: serde_json::Value =
        serde_json::from_str(config_text).unwrap_or(serde_json::Value::Null);
    let recent: serde_json::Value =
        serde_json::from_str(recent_text).unwrap_or(serde_json::Value::Null);
    let get_str = |v: &serde_json::Value, k: &str| {
        v.get(k).and_then(|x| x.as_str()).map(str::to_string)
    };
    // 1) 确定 provider/model。
    let mut chosen: Option<(String, String)> = get_str(&config, "model")
        .and_then(|m| m.split_once('/').map(|(p, id)| (p.to_string(), id.to_string())));
    if chosen.is_none()
        && let Some(first) = recent.get("recent").and_then(|r| r.as_array()).and_then(|a| a.first())
        && let (Some(p), Some(m)) = (get_str(first, "providerID"), get_str(first, "modelID")) {
            chosen = Some((p, m));
        }
    let providers = config.get("provider").and_then(|p| p.as_object());
    if chosen.is_none()
        && let Some((pid, p)) = providers.and_then(|ps| ps.iter().next()) {
            let model = p
                .get("models")
                .and_then(|m| m.as_object())
                .and_then(|ms| ms.keys().next().cloned());
            if let Some(model) = model {
                chosen = Some((pid.clone(), model));
            }
        }
    let Some((provider, model)) = chosen else {
        return ConnectionInfo { cli_version, ..Default::default() };
    };
    // 2) provider 详情（仅自定义 provider 在 config 中声明）。
    let provider_tbl = providers.and_then(|ps| ps.get(&provider));
    let options = provider_tbl.and_then(|p| p.get("options"));
    let base_url = options.and_then(|o| get_str(o, "baseURL"));
    let api_key = options.and_then(|o| get_str(o, "apiKey"));
    let provider_name = provider_tbl.and_then(|p| get_str(p, "name"));
    ConnectionInfo {
        cli_version,
        provider: Some(provider.clone()),
        provider_name: Some(provider_name.unwrap_or(provider)),
        model: Some(model),
        base_url,
        wire_api: None,
        api_key_digest: api_key.as_deref().map(mask_secret),
        reasoning_effort: None,
    }
}

/// 读取本机 opencode 连接信息（opencode.json + recent model.json）。
/// CLI 版本由 [`detect_opencode_cli_version`] 异步取得后回填。
pub fn load_opencode_connection() -> ConnectionInfo {
    let config = fs::read_to_string(opencode_config_dir().join("opencode.json")).unwrap_or_default();
    let recent = fs::read_to_string(opencode_state_dir().join("model.json")).unwrap_or_default();
    parse_opencode_connection(&config, &recent, None)
}

/// 执行原生 opencode exe `--version` 探测本机 CLI 版本（阻塞，放后台线程）。
/// 已经解析原生 exe（避开 shim），无需经 cmd /C。
pub fn detect_opencode_cli_version() -> Option<String> {
    let bin = crate::agent::opencode::resolve_opencode_bin();
    let mut cmd = std::process::Command::new(&bin);
    cmd.arg("--version");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_cli_version(&String::from_utf8_lossy(&output.stdout))
}

/// 一个本机 skill。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillInfo {
    /// 目录名（skill 标识）。
    pub id: String,
    /// SKILL.md frontmatter 的 name（缺失回退目录名）。
    pub name: String,
    /// frontmatter 的 description（可空）。
    pub description: String,
    /// 系统内置 skill（.system 下），界面只展示不建议禁用。
    pub system: bool,
    /// 应用本地 skill（exe 旁 skills/ 目录），app 依赖其执行任务，不提供禁用开关。
    #[serde(default)]
    pub local: bool,
}

/// 枚举 ~/.codex/skills 下全部 skill（含 .system 子目录内的），
/// 并合并应用本地 skills（exe 旁 skills/ 目录，local=true，ADR-0006）。
/// 同名不去重（默认不重名）；本地在前、全局在后，各自按 id 排序。
pub fn list_skills() -> Vec<SkillInfo> {
    let mut out = Vec::new();
    let root = codex_home().join("skills");
    scan_skill_dir(&root, false, &mut out);
    out.sort_by(|a, b| a.id.cmp(&b.id));
    let local: Vec<SkillInfo> = super::local_skills::scan_local_skills()
        .iter()
        .map(super::local_skills::to_skill_info)
        .collect();
    merge_skill_lists(local, out)
}

/// 合并本地与全局 skill 列表（纯函数，便于单测）：本地在前，各自保持入参顺序。
pub(crate) fn merge_skill_lists(local: Vec<SkillInfo>, global: Vec<SkillInfo>) -> Vec<SkillInfo> {
    let mut out = local;
    out.extend(global);
    out
}

fn scan_skill_dir(dir: &Path, system: bool, out: &mut Vec<SkillInfo>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".system" {
            scan_skill_dir(&path, true, out);
            continue;
        }
        if name.starts_with('.') {
            continue;
        }
        let skill_md = path.join("SKILL.md");
        if let Ok(text) = fs::read_to_string(&skill_md) {
            let (fm_name, fm_desc) = parse_frontmatter(&text);
            out.push(SkillInfo {
                id: name.clone(),
                name: fm_name.unwrap_or(name),
                description: fm_desc.unwrap_or_default(),
                system,
                local: false,
            });
        }
    }
}

/// 解析 SKILL.md frontmatter 的 name / description（简单 YAML 单行值）。
/// local_skills 枚举本地技能时复用同一解析。
pub(crate) fn parse_frontmatter(text: &str) -> (Option<String>, Option<String>) {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return (None, None);
    }
    let mut name = None;
    let mut desc = None;
    for line in lines {
        let t = line.trim();
        if t == "---" {
            break;
        }
        if let Some(v) = t.strip_prefix("name:") {
            name = Some(v.trim().trim_matches(['"', '\'']).to_string());
        } else if let Some(v) = t.strip_prefix("description:") {
            desc = Some(v.trim().trim_matches(['"', '\'']).to_string());
        }
    }
    (name, desc)
}

/// 应用设置（所选智能体 + skill 禁用状态）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    /// grillMe / ReBuild 使用的智能体后端。缺省 codex（兼容旧 settings.json）。
    #[serde(default)]
    pub agent: AgentKind,
    #[serde(default)]
    pub disabled_skills: Vec<String>,
}

fn settings_path() -> PathBuf {
    app_config_dir().join("settings.json")
}

pub fn load_settings() -> AppSettings {
    fs::read_to_string(settings_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_settings(settings: &AppSettings) -> io::Result<()> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json + "\n")?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

impl AppSettings {
    pub fn is_disabled(&self, skill_id: &str) -> bool {
        self.disabled_skills.iter().any(|s| s == skill_id)
    }

    pub fn set_disabled(&mut self, skill_id: &str, disabled: bool) {
        self.disabled_skills.retain(|s| s != skill_id);
        if disabled {
            self.disabled_skills.push(skill_id.to_string());
            self.disabled_skills.sort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_CONFIG: &str = r#"
model_provider = "custom"
model = "glm-5.3"
model_reasoning_effort = "high"

[model_providers.custom]
name = "custom"
wire_api = "responses"
base_url = "https://example.com/v1"
experimental_bearer_token = "9c888f7f-758b-4301-8a87-3befc214bcb4"
"#;

    #[test]
    fn parse_connection_masks_key() {
        let info = parse_connection(SAMPLE_CONFIG, Some("0.172.0".into()));
        assert_eq!(info.model.as_deref(), Some("glm-5.3"));
        assert_eq!(info.provider.as_deref(), Some("custom"));
        assert_eq!(info.base_url.as_deref(), Some("https://example.com/v1"));
        assert_eq!(info.wire_api.as_deref(), Some("responses"));
        assert_eq!(info.cli_version.as_deref(), Some("0.172.0"));
        let digest = info.api_key_digest.unwrap();
        assert_eq!(digest, "9c88…bcb4");
        assert!(!digest.contains("758b"), "脱敏泄露了 key 中段");
    }

    #[test]
    fn cli_version_parsed_from_command_output() {
        assert_eq!(
            parse_cli_version("codex-cli 0.172.0\n").as_deref(),
            Some("0.172.0")
        );
        assert_eq!(parse_cli_version("0.172.0").as_deref(), Some("0.172.0"));
        // opencode 输出带 v 前缀。
        assert_eq!(parse_cli_version("opencode v2.4.5\n").as_deref(), Some("2.4.5"));
        assert!(parse_cli_version("command not found").is_none());
        assert!(parse_cli_version("").is_none());
    }

    const OPENCODE_CONFIG: &str = r#"{
        "provider": {
            "lm-studio-gemma": {
                "npm": "@ai-sdk/openai-compatible",
                "options": {
                    "baseURL": "http://localhost:1234/v1",
                    "apiKey": "sk-1234567890abcdef"
                },
                "models": {"google/gemma-4-26b-a4b": {"name": "gemma"}}
            }
        }
    }"#;

    #[test]
    fn opencode_connection_prefers_configured_model() {
        let config = r#"{"model": "lm-studio-gemma/google/gemma-4-26b-a4b",
            "provider": {"lm-studio-gemma": {"options": {
                "baseURL": "http://localhost:1234/v1", "apiKey": "sk-1234567890abcdef"}}}}"#;
        let info = parse_opencode_connection(config, "", Some("2.4.5".into()));
        assert_eq!(info.provider.as_deref(), Some("lm-studio-gemma"));
        // model 按第一个 / 切分：provider 之后的全部是 model id。
        assert_eq!(info.model.as_deref(), Some("google/gemma-4-26b-a4b"));
        assert_eq!(info.base_url.as_deref(), Some("http://localhost:1234/v1"));
        assert_eq!(info.api_key_digest.as_deref(), Some("sk-1…cdef"));
        assert_eq!(info.cli_version.as_deref(), Some("2.4.5"));
    }

    #[test]
    fn opencode_connection_falls_back_to_recent_then_first_provider() {
        let recent = r#"{"recent": [{"providerID": "lmstudio", "modelID": "qwen/qwen3-coder-30b"}]}"#;
        let info = parse_opencode_connection(OPENCODE_CONFIG, recent, None);
        assert_eq!(info.provider.as_deref(), Some("lmstudio"));
        assert_eq!(info.model.as_deref(), Some("qwen/qwen3-coder-30b"));
        // 内置 provider 无 config 详情：baseURL/key 不可得。
        assert!(info.base_url.is_none());
        assert!(info.api_key_digest.is_none());
        // 无 recent：首个 provider 的首个模型。
        let info = parse_opencode_connection(OPENCODE_CONFIG, "", None);
        assert_eq!(info.provider.as_deref(), Some("lm-studio-gemma"));
        assert_eq!(info.model.as_deref(), Some("google/gemma-4-26b-a4b"));
        assert_eq!(info.api_key_digest.as_deref(), Some("sk-1…cdef"));
    }

    #[test]
    fn opencode_connection_tolerates_broken_json() {
        let info = parse_opencode_connection("{ not json", "also broken", None);
        assert!(info.model.is_none());
        assert!(info.provider.is_none());
    }

    #[test]
    fn settings_agent_defaults_to_codex_and_roundtrips() {
        // 旧 settings.json（无 agent 字段）→ 默认 codex。
        let legacy: AppSettings = serde_json::from_str(r#"{"disabledSkills": ["a"]}"#).unwrap();
        assert_eq!(legacy.agent, AgentKind::Codex);
        let mut s = AppSettings::default();
        s.agent = AgentKind::Opencode;
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"agent\": \"opencode\"") || json.contains("\"agent\":\"opencode\""));
        assert_eq!(serde_json::from_str::<AppSettings>(&json).unwrap(), s);
    }

    #[test]
    fn parse_connection_tolerates_broken_toml() {
        let info = parse_connection("{ not toml", None);
        assert!(info.model.is_none());
    }

    #[test]
    fn mask_short_secret_fully() {
        assert_eq!(mask_secret("abc"), "••••");
        assert_eq!(mask_secret("12345678"), "••••••••");
    }

    #[test]
    fn frontmatter_name_and_description() {
        let text = "---\nname: use-ai-sdk\ndescription: \"AI SDK 用法\"\n---\n正文";
        let (name, desc) = parse_frontmatter(text);
        assert_eq!(name.as_deref(), Some("use-ai-sdk"));
        assert_eq!(desc.as_deref(), Some("AI SDK 用法"));
        let (n2, d2) = parse_frontmatter("没有 frontmatter");
        assert!(n2.is_none() && d2.is_none());
    }

    #[test]
    fn merge_skill_lists_puts_local_first_and_keeps_both() {
        let local = vec![SkillInfo {
            id: "duang-develop".into(),
            name: "duang-develop".into(),
            description: String::new(),
            system: false,
            local: true,
        }];
        let global = vec![SkillInfo {
            id: "use-ai-sdk".into(),
            name: "use-ai-sdk".into(),
            description: String::new(),
            system: false,
            local: false,
        }];
        let merged = merge_skill_lists(local, global);
        assert_eq!(merged.len(), 2);
        assert!(merged[0].local, "本地 skill 应排在前面");
        assert_eq!(merged[0].id, "duang-develop");
        assert!(!merged[1].local);
        // 同名不去重（默认不重名，两份都保留）。
        let dup = merge_skill_lists(
            vec![SkillInfo { id: "a".into(), name: "a".into(), description: String::new(), system: false, local: true }],
            vec![SkillInfo { id: "a".into(), name: "a".into(), description: String::new(), system: false, local: false }],
        );
        assert_eq!(dup.len(), 2);
        // 旧 JSON（无 local 字段）反序列化 → local=false。
        let legacy: SkillInfo =
            serde_json::from_str(r#"{"id":"x","name":"x","description":"","system":false}"#).unwrap();
        assert!(!legacy.local);
    }

    #[test]
    fn settings_toggle_roundtrip() {
        let mut s = AppSettings::default();
        assert!(!s.is_disabled("a"));
        s.set_disabled("a", true);
        s.set_disabled("b", true);
        assert!(s.is_disabled("a"));
        s.set_disabled("a", false);
        assert!(!s.is_disabled("a"));
        assert!(s.is_disabled("b"));
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<AppSettings>(&json).unwrap(), s);
    }
}