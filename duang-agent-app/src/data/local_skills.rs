//! 应用本地 skills：exe 旁 `skills/` 目录的解析与枚举。
//!
//! 发行约定（ADR-0006）：发布包 = exe + 同级 `skills/` 目录，应用主动加载
//! 其中全部技能，不依赖用户环境安装：
//! - codex 后端：会话启动时经 `skills/extraRoots/set` 挂载（见 agent/codex.rs）；
//! - opencode 后端：无 extraRoots 协议，首轮提示词给出各 SKILL.md 绝对路径，
//!   由 AI 按需读取（见 grill/rebuild 提示词组装）。
//!
//! 目录解析：优先 exe 旁的 `skills/`；开发时 exe 在 target/debug（或 deps）下，
//! 向上回退祖先目录中的 `skills/`（命中仓库内 duang-agent-app/skills）。
//! codex 的 skill 根扫描是递归的（实测源码 MAX_SCAN_DEPTH=6），因此只挂载
//! `skills/` 这一个根即可覆盖 ui-ux-pro 的嵌套子技能布局，无需逐包挂载。

use std::fs;
use std::path::{Path, PathBuf};

use super::settings::{parse_frontmatter, SkillInfo};

/// 一个本地 skill：目录名 id + SKILL.md 绝对路径。
#[derive(Debug, Clone, PartialEq)]
pub struct LocalSkill {
    /// 目录名（skill 标识）。
    pub id: String,
    /// SKILL.md frontmatter 的 name（缺失回退目录名）。
    pub name: String,
    /// frontmatter 的 description（可空）。
    pub description: String,
    /// SKILL.md 的绝对路径（opencode 提示词与设置页展示用）。
    pub skill_md: PathBuf,
}

/// 解析本地 skills 目录：exe 旁优先，向上回退祖先目录（开发布局）。
/// 找不到返回 None（应用仍可运行，只是没有本地技能兜底）。
pub fn resolve_skills_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    resolve_skills_dir_from(exe.parent()?)
}

/// 纯函数版：从给定起点目录解析（便于单测）。
/// 起点自身含 `skills/` 则命中；否则逐级向上，最多 6 级（覆盖 target/debug/deps）。
pub fn resolve_skills_dir_from(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start);
    for _ in 0..6 {
        let d = dir?;
        let candidate = d.join("skills");
        if candidate.is_dir() {
            return Some(candidate);
        }
        dir = d.parent();
    }
    None
}

/// 枚举本地 skills 目录下全部 skill（含嵌套子技能，如 ui-ux-pro/<子技能>）。
/// 目录不存在返回空表；按 id 排序保证展示稳定。
pub fn scan_local_skills() -> Vec<LocalSkill> {
    let Some(root) = resolve_skills_dir() else {
        return Vec::new();
    };
    scan_local_skills_in(&root)
}

/// 纯函数版：扫描给定根目录（便于单测）。
pub fn scan_local_skills_in(root: &Path) -> Vec<LocalSkill> {
    let mut out = Vec::new();
    scan_dir(root, &mut out);
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// 递归扫描：含 SKILL.md 的目录记为一个 skill；不含则继续向下找子技能
/// （ui-ux-pro 自身无 SKILL.md，其 7 个子目录各是一个 skill）。
/// 深度上限与 codex 根扫描一致（6 层），隐藏目录跳过。
fn scan_dir(dir: &Path, out: &mut Vec<LocalSkill>) {
    scan_dir_depth(dir, 0, out);
}

fn scan_dir_depth(dir: &Path, depth: usize, out: &mut Vec<LocalSkill>) {
    const MAX_DEPTH: usize = 6;
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let skill_md = path.join("SKILL.md");
        if skill_md.is_file() {
            let text = fs::read_to_string(&skill_md).unwrap_or_default();
            let (fm_name, fm_desc) = parse_frontmatter(&text);
            out.push(LocalSkill {
                id: name.clone(),
                name: fm_name.unwrap_or(name),
                description: fm_desc.unwrap_or_default(),
                skill_md,
            });
        } else {
            // 技能包目录（如 ui-ux-pro）：继续向下枚举子技能。
            scan_dir_depth(&path, depth + 1, out);
        }
    }
}

/// opencode 后端的提示词片段：列出本地 skill 清单（名称 + SKILL.md 绝对路径）。
///
/// opencode 无 extraRoots 协议（codex 走 skills/extraRoots/set，不附加本片段），
/// 只能把本地路径直接交给 AI：需要某技能时先读它的 SKILL.md 再遵循其规程。
/// 空清单返回空串（调用方不附加）。纯函数，便于单测。
pub fn prompt_section(skills: &[LocalSkill]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "\n\n## 应用本地技能（必须遵循）\n\
         以下是 duang-agent 随应用分发的技能，位于应用本地目录（不在你的技能发现列表里）。\n\
         任务涉及某技能的职责时，先用文件读取工具读取对应 SKILL.md 全文，再严格遵循其规程；\n\
         SKILL.md 中引用的 references/scripts/data 等相对路径均相对该 SKILL.md 所在目录。\n",
    );
    for skill in skills {
        out.push_str(&format!(
            "- {}：{}\n  路径：{}\n",
            skill.name,
            skill.skill_md.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            skill.skill_md.to_string_lossy(),
        ));
    }
    out
}

/// 扫描本地 skills 并生成 opencode 提示词片段（无本地技能时返回空串）。
pub fn local_skills_prompt() -> String {
    prompt_section(&scan_local_skills())
}

/// 本地 skill → 设置页 SkillInfo（local=true，不提供禁用开关）。
pub fn to_skill_info(skill: &LocalSkill) -> SkillInfo {
    SkillInfo {
        id: skill.id.clone(),
        name: skill.name.clone(),
        description: skill.description.clone(),
        system: false,
        local: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 建临时目录树（测试专用，进程退出由系统清理）。
    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "duang-local-skills-{tag}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_skill(dir: &Path, name: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: 测试技能\n---\n正文"),
        )
        .unwrap();
    }

    #[test]
    fn resolve_prefers_adjacent_then_ancestors() {
        let root = temp_root("resolve");
        // exe 旁命中：start/skills 存在。
        let start = root.join("bin");
        fs::create_dir_all(start.join("skills")).unwrap();
        assert_eq!(
            resolve_skills_dir_from(&start),
            Some(start.join("skills"))
        );
        // 开发布局：start = <repo>/target/debug，skills 在 <repo>/skills。
        let dev = root.join("target").join("debug");
        fs::create_dir_all(&dev).unwrap();
        fs::create_dir_all(root.join("skills")).unwrap();
        assert_eq!(resolve_skills_dir_from(&dev), Some(root.join("skills")));
        // 找不到：返回 None（不报错）。
        let empty = temp_root("resolve-none");
        assert_eq!(resolve_skills_dir_from(&empty), None);
        fs::remove_dir_all(&root).ok();
        fs::remove_dir_all(&empty).ok();
    }

    #[test]
    fn scan_finds_flat_and_nested_skills() {
        let root = temp_root("scan");
        write_skill(&root.join("duang-develop"), "duang-develop");
        // ui-ux-pro 包：自身无 SKILL.md，子目录各是一个 skill。
        write_skill(&root.join("ui-ux-pro").join("ui-ux-pro-max"), "ui-ux-pro-max");
        write_skill(&root.join("ui-ux-pro").join("ui-styling"), "ui-styling");
        // 隐藏目录跳过；无 SKILL.md 的空目录不产出。
        write_skill(&root.join(".hidden"), "hidden");
        fs::create_dir_all(root.join("empty-pack")).unwrap();

        let skills = scan_local_skills_in(&root);
        let ids: Vec<&str> = skills.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["duang-develop", "ui-styling", "ui-ux-pro-max"]);
        let max = skills.iter().find(|s| s.id == "ui-ux-pro-max").unwrap();
        assert_eq!(max.name, "ui-ux-pro-max");
        assert_eq!(max.description, "测试技能");
        assert!(max.skill_md.ends_with("SKILL.md"));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn scan_missing_dir_is_empty() {
        let root = temp_root("missing");
        assert!(scan_local_skills_in(&root.join("nope")).is_empty());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn prompt_section_lists_names_and_absolute_paths() {
        let skills = vec![
            LocalSkill {
                id: "duang-develop".into(),
                name: "duang-develop".into(),
                description: "规程".into(),
                skill_md: PathBuf::from("D:/app/skills/duang-develop/SKILL.md"),
            },
            LocalSkill {
                id: "ui-ux-pro-max".into(),
                name: "ui-ux-pro-max".into(),
                description: String::new(),
                skill_md: PathBuf::from("D:/app/skills/ui-ux-pro/ui-ux-pro-max/SKILL.md"),
            },
        ];
        let section = prompt_section(&skills);
        assert!(section.contains("应用本地技能"));
        assert!(section.contains("读取对应 SKILL.md"));
        assert!(section.contains("D:/app/skills/duang-develop/SKILL.md"));
        assert!(section.contains("D:/app/skills/ui-ux-pro/ui-ux-pro-max/SKILL.md"));
        // 相对路径基准说明（references/scripts 相对 SKILL.md 所在目录）。
        assert!(section.contains("相对该 SKILL.md 所在目录"));
        // 空清单 → 空串（调用方不附加）。
        assert_eq!(prompt_section(&[]), "");
    }

    #[test]
    fn local_skill_maps_to_non_disableable_info() {
        let skill = LocalSkill {
            id: "duang-develop".into(),
            name: "duang-develop".into(),
            description: "规程".into(),
            skill_md: PathBuf::from("X:/skills/duang-develop/SKILL.md"),
        };
        let info = to_skill_info(&skill);
        assert!(info.local);
        assert!(!info.system);
        assert_eq!(info.id, "duang-develop");
    }
}