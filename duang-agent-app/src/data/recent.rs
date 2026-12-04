//! 最近项目持久化（桌面版替代 ui1 的浏览器 LocalStorage）。
//!
//! 存储位置：%APPDATA%/duang-agent/recent_projects.json。
//! 应用级设置（skill 禁用等，plan_phase_03）也放在同一目录。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const MAX_RECENT: usize = 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentProject {
    pub path: String,
    /// 项目标题：无标题时回退文件夹名（ui1 约定）。
    pub title: String,
    /// 最近打开时间（Unix 毫秒）。
    pub last_opened: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentList {
    #[serde(default)]
    pub projects: Vec<RecentProject>,
}

/// 应用配置目录（%APPDATA%/duang-agent；非 Windows 回退 ~/.config/duang-agent）。
pub fn app_config_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("duang-agent");
        }
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("duang-agent")
}

fn recent_path() -> PathBuf {
    app_config_dir().join("recent_projects.json")
}

pub fn load() -> RecentList {
    fs::read_to_string(recent_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(list: &RecentList) -> io::Result<()> {
    let path = recent_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(list)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json + "\n")?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// 记录一次打开：同路径去重置顶，标题取文件夹名，超出上限截断。
pub fn touch(list: &mut RecentList, project_path: &Path, now_ms: u64) {
    let path_str = project_path.to_string_lossy().to_string();
    let title = project_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path_str.clone());
    list.projects.retain(|p| p.path != path_str);
    list.projects.insert(
        0,
        RecentProject { path: path_str, title, last_opened: now_ms },
    );
    list.projects.truncate(MAX_RECENT);
}

pub fn remove(list: &mut RecentList, path: &str) {
    list.projects.retain(|p| p.path != path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_dedupes_and_puts_first() {
        let mut list = RecentList::default();
        touch(&mut list, Path::new("D:\\WORK\\a"), 100);
        touch(&mut list, Path::new("D:\\WORK\\b"), 200);
        touch(&mut list, Path::new("D:\\WORK\\a"), 300);
        assert_eq!(list.projects.len(), 2);
        assert_eq!(list.projects[0].path, "D:\\WORK\\a");
        assert_eq!(list.projects[0].title, "a");
        assert_eq!(list.projects[0].last_opened, 300);
    }

    #[test]
    fn touch_truncates_to_limit() {
        let mut list = RecentList::default();
        for i in 0..30 {
            touch(&mut list, Path::new(&format!("D:\\p{i}")), i);
        }
        assert_eq!(list.projects.len(), MAX_RECENT);
        assert_eq!(list.projects[0].path, "D:\\p29");
    }

    #[test]
    fn remove_by_path() {
        let mut list = RecentList::default();
        touch(&mut list, Path::new("D:\\x"), 1);
        remove(&mut list, "D:\\x");
        assert!(list.projects.is_empty());
    }

    #[test]
    fn serde_roundtrip() {
        let mut list = RecentList::default();
        touch(&mut list, Path::new("D:\\WORK\\learn_app"), 42);
        let json = serde_json::to_string(&list).unwrap();
        let back: RecentList = serde_json::from_str(&json).unwrap();
        assert_eq!(list, back);
    }
}