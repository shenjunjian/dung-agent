//! AGENTS.md 的读写与显示名称提取。
//!
//! 首次扫描时从模块 AGENTS.md 的一级标题提取候选 name；
//! 没有标题（或清洗后为空/等于 id）时 name 为 None，界面回退显示 id。

use std::fs;
use std::io;
use std::path::Path;

pub const AGENTS_FILE_NAME: &str = "AGENTS.md";

/// 读取模块文件夹的 AGENTS.md；不存在返回 None。
pub fn read_spec(module_dir: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(module_dir.join(AGENTS_FILE_NAME)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// 原子写入模块文件夹的 AGENTS.md。
pub fn write_spec(module_dir: &Path, text: &str) -> io::Result<()> {
    let path = module_dir.join(AGENTS_FILE_NAME);
    let tmp = path.with_extension("md.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// 从 AGENTS.md 内容提取候选显示名称。
///
/// 规则：取第一个一级标题（`# `），然后清洗：
/// - 去掉包含模块 id 的括注（`(http-kit)` / `（http_kit）`）；
/// - 按 `·` 分段取第一段（如 `shop-demo · 项目全局意图` → `shop-demo`）；
/// - 结果为空或等于 id 时返回 None（回退显示 id）。
pub fn extract_name(spec: &str, id: &str) -> Option<String> {
    let heading = spec.lines().find_map(|line| {
        let t = line.trim_start();
        t.strip_prefix("# ").map(str::trim)
    })?;

    let mut name = heading.to_string();
    // 去掉包含 id 的括注（半角/全角括号）。
    for (open, close) in [('(', ')'), ('（', '）')] {
        if let Some(start) = name.find(open)
            && let Some(rel_end) = name[start..].find(close) {
                let end = start + rel_end;
                let inner = &name[start + open.len_utf8()..end];
                if inner.contains(id) {
                    name = format!("{}{}", &name[..start], &name[end + close.len_utf8()..]);
                }
            }
    }
    // `·` 分隔的说明后缀只保留第一段。
    if let Some(i) = name.find('·') {
        name.truncate(i);
    }
    let name = name.trim().to_string();
    if name.is_empty() || name == id { None } else { Some(name) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_plain_heading() {
        assert_eq!(
            extract_name("# 学习应用\n\n正文", "learn_app").as_deref(),
            Some("学习应用")
        );
    }

    #[test]
    fn strips_id_parenthesis_both_widths() {
        assert_eq!(
            extract_name("# HTTP 客户端（http-kit）\n", "http-kit").as_deref(),
            Some("HTTP 客户端")
        );
        assert_eq!(
            extract_name("# 计算器 (calc_page)\n", "calc_page").as_deref(),
            Some("计算器")
        );
    }

    #[test]
    fn keeps_unrelated_parenthesis() {
        assert_eq!(
            extract_name("# 商店（演示版）\n", "shop").as_deref(),
            Some("商店（演示版）")
        );
    }

    #[test]
    fn takes_first_segment_before_dot_separator() {
        assert_eq!(
            extract_name("# shop-demo · 项目全局意图\n", "shop-demo"),
            None, // 清洗后等于 id → 回退
        );
        assert_eq!(
            extract_name("# 商店演示 · 项目全局意图\n", "shop_demo").as_deref(),
            Some("商店演示")
        );
    }

    #[test]
    fn no_heading_or_empty_returns_none() {
        assert_eq!(extract_name("没有标题的文本\n## 二级", "x"), None);
        assert_eq!(extract_name("#   \n", "x"), None);
        assert_eq!(extract_name("", "x"), None);
    }

    #[test]
    fn heading_not_first_line_still_found() {
        assert_eq!(
            extract_name("> 引言\n\n# 登录页\n", "login_page").as_deref(),
            Some("登录页")
        );
    }

    #[test]
    fn read_write_roundtrip() {
        let dir = std::env::temp_dir().join("duang-agents-md-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(read_spec(&dir).unwrap().is_none());
        write_spec(&dir, "# 名称\n内容").unwrap();
        assert_eq!(read_spec(&dir).unwrap().as_deref(), Some("# 名称\n内容"));
        assert!(!dir.join("AGENTS.md.tmp").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}