//! 文件夹扫描与 duang.json 增量同步。
//!
//! 事实源分工（计划已确认）：
//! - 文件夹决定模块的存在与嵌套：含 AGENTS.md 的文件夹即模块，
//!   根模块 id = 项目文件夹名（path = "."）；
//! - duang.json 决定元数据：name（用户确认过的优先保留）、kind、deps、
//!   buildState、lastBuild；
//! - 首次扫描从 AGENTS.md 一级标题提取候选 name（extract_name）；
//! - 文件夹删除 → 模块移除，并清理其它模块 deps 中的悬空引用。

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use super::agents_md;
use super::model::{BuildState, DuangFile, ModuleKind, ModuleMeta};
use super::store;

/// 扫描时跳过的目录（隐藏目录一律跳过）。
const SKIP_DIRS: &[&str] = &[
    "node_modules", "target", "dist", "build", "venv", "__pycache__", "vendor", "out",
];

/// 扫描深度上限，防止异常目录结构导致失控。
const MAX_DEPTH: usize = 12;

/// 扫描项目并同步 duang.json（不落盘；调用方决定何时 save）。
pub fn scan_project(project_root: &Path) -> io::Result<DuangFile> {
    let existing = store::load(project_root)?.unwrap_or_default();
    let root_id = project_root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "root".to_string());

    let mut found: Vec<ModuleMeta> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();

    // 根模块始终存在（即使尚无 AGENTS.md，界面提示用 Grill Me 补全）。
    let root_spec = agents_md::read_spec(project_root)?.unwrap_or_default();
    found.push(merge_meta(
        &existing,
        &root_id,
        ".",
        ModuleKind::Root,
        &root_spec,
    ));
    seen_ids.insert(root_id.clone());

    walk(project_root, "", 0, &existing, &mut found, &mut seen_ids)?;

    let mut out = DuangFile {
        schema_version: existing.schema_version.clone(),
        modules: found,
        viewport: existing.viewport,
    };
    // 清理 deps 中指向已删除模块的引用。
    let ids: HashSet<String> = out.modules.iter().map(|m| m.id.clone()).collect();
    for m in &mut out.modules {
        m.deps.retain(|d| ids.contains(d));
    }
    out.sort_modules();
    Ok(out)
}

fn walk(
    dir: &Path,
    rel_prefix: &str,
    depth: usize,
    existing: &DuangFile,
    found: &mut Vec<ModuleMeta>,
    seen_ids: &mut HashSet<String>,
) -> io::Result<()> {
    if depth >= MAX_DEPTH {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        let rel = if rel_prefix.is_empty() {
            name.clone()
        } else {
            format!("{rel_prefix}/{name}")
        };
        if let Some(spec) = agents_md::read_spec(&path)? {
            // id 冲突（同名文件夹）：保留先扫到的，跳过后者。
            if seen_ids.insert(name.clone()) {
                let kind = infer_kind(&path, existing, &name, &spec);
                found.push(merge_meta(existing, &name, &rel, kind, &spec));
            }
        }
        // 无论本层是否模块都继续深入（模块可嵌套，也可经普通目录包裹）。
        walk(&path, &rel, depth + 1, existing, found, seen_ids)?;
    }
    Ok(())
}

/// 已有记录保留 kind；新模块：AGENTS.md 仅声明容器 → 容器模块，
/// 有 assets/ui 子目录 → UI 模块，否则逻辑模块。
fn infer_kind(path: &Path, existing: &DuangFile, id: &str, spec: &str) -> ModuleKind {
    if let Some(m) = existing.module(id) {
        return m.kind;
    }
    if is_container_spec(spec) {
        return ModuleKind::Container;
    }
    if path.join("assets").is_dir() || path.join("ui").is_dir() {
        ModuleKind::Ui
    } else {
        ModuleKind::Logic
    }
}

/// AGENTS.md 去掉标题后正文只有「容器模块」一行（duang-develop skill 模板）。
pub fn is_container_spec(spec: &str) -> bool {
    let body: Vec<&str> = spec
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("# "))
        .collect();
    body == ["容器模块"]
}

/// 合并元数据：存在性/路径来自扫描，name/kind/deps/buildState 保留已有记录；
/// 新模块 name 从 AGENTS.md 标题提取，buildState 为 Never。
fn merge_meta(
    existing: &DuangFile,
    id: &str,
    rel_path: &str,
    kind: ModuleKind,
    spec: &str,
) -> ModuleMeta {
    match existing.module(id) {
        Some(old) => ModuleMeta {
            id: id.to_string(),
            name: old.name.clone(),
            path: rel_path.to_string(),
            kind: old.kind,
            deps: old.deps.clone(),
            build_state: old.build_state,
            last_build: old.last_build,
        },
        None => ModuleMeta {
            id: id.to_string(),
            name: agents_md::extract_name(spec, id),
            path: rel_path.to_string(),
            kind,
            deps: vec![],
            build_state: BuildState::Never,
            last_build: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("duang-scan-test-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_spec(dir: &Path, text: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("AGENTS.md"), text).unwrap();
    }

    #[test]
    fn scan_finds_nested_modules_and_extracts_names() {
        let dir = scratch("nested");
        write_spec(&dir, "# 商店演示 · 项目全局意图");
        write_spec(&dir.join("http_kit"), "# HTTP 客户端（http_kit）");
        write_spec(&dir.join("ui_shell"), "# 界面外壳");
        write_spec(&dir.join("ui_shell/login_page"), "# 登录页");
        // 无 AGENTS.md 的普通包裹目录也要深入。
        write_spec(&dir.join("modules/calc"), "# 计算器");
        // 跳过的目录。
        write_spec(&dir.join("node_modules/evil"), "# 不该出现");
        write_spec(&dir.join(".git/hooks"), "# 不该出现");

        let f = scan_project(&dir).unwrap();
        let root_id = dir.file_name().unwrap().to_string_lossy().to_string();
        assert!(f.module(&root_id).is_some());
        assert_eq!(f.module(&root_id).unwrap().kind, ModuleKind::Root);
        assert_eq!(f.module("http_kit").unwrap().display_name(), "HTTP 客户端");
        assert_eq!(
            f.module("login_page").unwrap().path,
            "ui_shell/login_page"
        );
        assert_eq!(f.module("calc").unwrap().path, "modules/calc");
        assert!(f.module("evil").is_none());
        assert!(f.modules.iter().all(|m| m.id != "hooks"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scan_preserves_confirmed_metadata_and_removes_deleted() {
        let dir = scratch("merge");
        write_spec(&dir, "# 根");
        write_spec(&dir.join("http_kit"), "# 新标题");
        write_spec(&dir.join("gone"), "# 将被删除");
        let first = scan_project(&dir).unwrap();
        store::save(&dir, &first).unwrap();

        // 用户确认过 name、kind、deps、buildState。
        let mut f = store::load(&dir).unwrap().unwrap();
        let root_id = dir.file_name().unwrap().to_string_lossy().to_string();
        f.module_mut("http_kit").unwrap().name = Some("确认的名称".into());
        f.module_mut("http_kit").unwrap().kind = ModuleKind::Ui;
        f.module_mut("http_kit").unwrap().build_state = BuildState::Fresh;
        f.module_mut(&root_id).unwrap().deps = vec!["http_kit".into(), "gone".into()];
        store::save(&dir, &f).unwrap();

        // 删除 gone 文件夹后重扫。
        fs::remove_dir_all(dir.join("gone")).unwrap();
        let merged = scan_project(&dir).unwrap();
        let http = merged.module("http_kit").unwrap();
        assert_eq!(http.name.as_deref(), Some("确认的名称"));
        assert_eq!(http.kind, ModuleKind::Ui);
        assert_eq!(http.build_state, BuildState::Fresh);
        assert!(merged.module("gone").is_none());
        // 悬空 deps 被清理。
        assert_eq!(merged.module(&root_id).unwrap().deps, ["http_kit"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scan_infers_ui_kind_from_assets_or_ui_dir() {
        let dir = scratch("kind");
        write_spec(&dir.join("page_a"), "# 页面");
        fs::create_dir_all(dir.join("page_a/assets")).unwrap();
        write_spec(&dir.join("logic_b"), "# 逻辑");
        let f = scan_project(&dir).unwrap();
        assert_eq!(f.module("page_a").unwrap().kind, ModuleKind::Ui);
        assert_eq!(f.module("logic_b").unwrap().kind, ModuleKind::Logic);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scan_infers_container_kind_from_spec() {
        let dir = scratch("container-kind");
        write_spec(&dir.join("ui_shell"), "# ui_shell\n\n容器模块\n");
        write_spec(&dir.join("ui_shell/login_page"), "# 登录页");
        write_spec(&dir.join("normal"), "# 普通模块\n\n有开发任务的正文");
        let f = scan_project(&dir).unwrap();
        assert_eq!(f.module("ui_shell").unwrap().kind, ModuleKind::Container);
        assert_eq!(f.module("login_page").unwrap().kind, ModuleKind::Logic);
        assert_eq!(f.module("normal").unwrap().kind, ModuleKind::Logic);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scan_empty_project_has_root_only() {
        let dir = scratch("empty");
        let f = scan_project(&dir).unwrap();
        assert_eq!(f.modules.len(), 1);
        assert_eq!(f.modules[0].path, ".");
        assert_eq!(f.modules[0].build_state, BuildState::Never);
        fs::remove_dir_all(&dir).unwrap();
    }
}