//! 设置页数据层：读取本机 codex-cli 配置（只读、脱敏）与 skills 枚举，
//! 禁用状态持久化到应用配置目录。
//!
//! README 约定：配置页不修改大模型（用户用 cc-switch 自行修改），
//! 只允许启用/禁用某些 skill。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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
pub fn parse_cli_version(text: &str) -> Option<String> {
    let token = text.lines().next()?.split_whitespace().last()?;
    token
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| token.to_string())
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
}

/// 枚举 ~/.codex/skills 下全部 skill（含 .system 子目录内的）。
pub fn list_skills() -> Vec<SkillInfo> {
    let mut out = Vec::new();
    let root = codex_home().join("skills");
    scan_skill_dir(&root, false, &mut out);
    out.sort_by(|a, b| a.id.cmp(&b.id));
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
            });
        }
    }
}

/// 解析 SKILL.md frontmatter 的 name / description（简单 YAML 单行值）。
fn parse_frontmatter(text: &str) -> (Option<String>, Option<String>) {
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

/// 应用设置（skill 禁用状态；后续阶段可扩展）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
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
        assert!(parse_cli_version("command not found").is_none());
        assert!(parse_cli_version("").is_none());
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