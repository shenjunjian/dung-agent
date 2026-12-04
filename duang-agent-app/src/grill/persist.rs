//! Grill 收敛结果的落盘链：AGENTS.md → duang.json（name + 待重建）→ 仅意图文件 commit。
//!
//! README 约定：先将意图提交 commit，之后才进行代码开发。
//! 本模块只提交意图文件（模块 AGENTS.md 与项目根 duang.json），绝不夹带代码。

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::data::{agents_md, is_valid_new_id, scan, store, BuildState, ModuleKind};

/// 落盘结果：写入了哪些文件、commit 是否成功。
#[derive(Debug, Clone, PartialEq)]
pub struct PersistOutcome {
    pub spec_path: PathBuf,
    pub duang_path: PathBuf,
    /// None 表示项目不是 git 仓库（界面应提示用户选择，不擅自 init）。
    pub commit: Option<CommitOutcome>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CommitOutcome {
    /// 提交成功，短哈希。
    Committed(String),
    /// 意图与上次提交一致，无新 commit。
    NothingToCommit,
    /// git 报错（界面显示原因，落盘本身已成功）。
    Failed(String),
}

/// 把收敛后的意图写入磁盘并提交。
///
/// - `module_rel_path`：模块相对项目根的路径（`.` 表示根模块）；
/// - `confirmed_name`：Grill 确认的模块名称（None 则保留 duang.json 中已有 name）；
/// - 写盘后模块 buildState 置为 Outdated（意图已变更，待重建）。
pub fn persist_intent(
    project_root: &Path,
    module_rel_path: &str,
    module_id: &str,
    new_spec: &str,
    confirmed_name: Option<&str>,
) -> io::Result<PersistOutcome> {
    let module_dir = if module_rel_path == "." {
        project_root.to_path_buf()
    } else {
        project_root.join(module_rel_path)
    };
    agents_md::write_spec(&module_dir, new_spec)?;

    let mut duang = store::load(project_root)?.unwrap_or_default();
    match duang.module_mut(module_id) {
        Some(meta) => {
            if let Some(name) = confirmed_name {
                meta.name = Some(name.to_string());
            }
            // 容器模块无代码、无重建任务，不置「待重建」。
            if meta.kind != ModuleKind::Container {
                meta.build_state = BuildState::Outdated;
            }
        }
        None => {
            // 模块尚未入图（首次 grill）：补一条元数据。
            let kind = if module_rel_path == "." {
                ModuleKind::Root
            } else if scan::is_container_spec(new_spec) {
                ModuleKind::Container
            } else {
                ModuleKind::Logic
            };
            duang.modules.push(crate::data::ModuleMeta {
                id: module_id.to_string(),
                name: confirmed_name.map(Into::into),
                path: module_rel_path.to_string(),
                kind,
                deps: vec![],
                build_state: if kind == ModuleKind::Container {
                    BuildState::Never
                } else {
                    BuildState::Outdated
                },
                last_build: None,
            });
        }
    }
    store::save(project_root, &duang)?;

    let spec_path = module_dir.join(agents_md::AGENTS_FILE_NAME);
    let duang_path = store::duang_path(project_root);
    let commit = commit_intent_files(project_root, &[&spec_path, &duang_path])?;
    Ok(PersistOutcome { spec_path, duang_path, commit })
}

/// 新建草稿模块的转正落盘：校验 id → 创建模块文件夹 → 入图 duang.json →
/// 走 persist_intent 的既有落盘链（写 AGENTS.md + 仅意图文件 commit）。
///
/// - `parent_rel_path`：父模块路径（`.` 表示项目根），必须已存在于磁盘；
/// - `new_id`：Grill 确认的模块 id，严格校验 [a-z_]+，且不得与既有模块/文件夹冲突；
/// - `kind`：新建时用户选定的模块类型（logic / ui / container），不做推断。
pub fn persist_new_module(
    project_root: &Path,
    parent_rel_path: &str,
    new_id: &str,
    kind: ModuleKind,
    new_spec: &str,
    confirmed_name: Option<&str>,
) -> io::Result<PersistOutcome> {
    if !is_valid_new_id(new_id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("模块 id「{new_id}」不合法：仅允许小写英文字母与下划线"),
        ));
    }
    if kind == ModuleKind::Root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "根模块由项目文件夹决定，不能新建",
        ));
    }
    let rel_path = if parent_rel_path == "." {
        new_id.to_string()
    } else {
        format!("{parent_rel_path}/{new_id}")
    };
    let dir = project_root.join(&rel_path);
    if dir.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("文件夹 {rel_path} 已存在，请换一个模块 id"),
        ));
    }
    let mut duang = store::load(project_root)?.unwrap_or_default();
    if duang.module(new_id).is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("模块 id「{new_id}」已被占用，请换一个"),
        ));
    }
    std::fs::create_dir_all(&dir)?;
    duang.modules.push(crate::data::ModuleMeta {
        id: new_id.to_string(),
        name: confirmed_name.map(Into::into),
        path: rel_path.clone(),
        kind,
        deps: vec![],
        build_state: if kind == ModuleKind::Container {
            BuildState::Never
        } else {
            BuildState::Outdated
        },
        last_build: None,
    });
    store::save(project_root, &duang)?;
    persist_intent(project_root, &rel_path, new_id, new_spec, confirmed_name)
}

/// 仅提交列出的意图文件。非 git 仓库返回 None。
fn commit_intent_files(
    project_root: &Path,
    files: &[&Path],
) -> io::Result<Option<CommitOutcome>> {
    if !project_root.join(".git").exists() {
        return Ok(None);
    }
    let git = |args: &[&str]| -> io::Result<std::process::Output> {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(project_root).args(args);
        // Windows：GUI 应用下不弹控制台窗口（CREATE_NO_WINDOW）。
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        cmd.output()
    };

    let mut add_args: Vec<&str> = vec!["add", "--"];
    let rels: Vec<String> = files
        .iter()
        .map(|f| {
            f.strip_prefix(project_root)
                .unwrap_or(f)
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    for r in &rels {
        add_args.push(r);
    }
    let add = git(&add_args)?;
    if !add.status.success() {
        return Ok(Some(CommitOutcome::Failed(
            String::from_utf8_lossy(&add.stderr).trim().to_string(),
        )));
    }

    // 只检查这些文件是否有暂存变更，避免把用户已暂存的其它内容夹带进 commit。
    let mut diff_args: Vec<&str> = vec!["diff", "--cached", "--quiet", "--"];
    for r in &rels {
        diff_args.push(r);
    }
    let diff = git(&diff_args)?;
    match diff.status.code() {
        Some(0) => return Ok(Some(CommitOutcome::NothingToCommit)),
        Some(1) => {} // 有变更，继续提交
        _ => {
            return Ok(Some(CommitOutcome::Failed(
                String::from_utf8_lossy(&diff.stderr).trim().to_string(),
            )));
        }
    }

    // 用 pathspec 限定 commit 范围：即使暂存区还有其它文件也不会被提交。
    let mut commit_args: Vec<&str> = vec!["commit", "-m", "grill: 更新模块意图", "--"];
    for r in &rels {
        commit_args.push(r);
    }
    let commit = git(&commit_args)?;
    if !commit.status.success() {
        return Ok(Some(CommitOutcome::Failed(
            String::from_utf8_lossy(&commit.stderr).trim().to_string(),
        )));
    }
    let rev = git(&["rev-parse", "--short", "HEAD"])?;
    Ok(Some(CommitOutcome::Committed(
        String::from_utf8_lossy(&rev.stdout).trim().to_string(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{model::ModuleMeta, store, DuangFile, ModuleKind};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("duang-grill-test-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn seed_module(dir: &Path, id: &str, path: &str) {
        std::fs::create_dir_all(dir.join(path)).unwrap();
        let mut f = DuangFile::default();
        f.modules.push(ModuleMeta {
            id: id.into(),
            name: None,
            path: path.into(),
            kind: ModuleKind::Logic,
            deps: vec![],
            build_state: BuildState::Fresh,
            last_build: None,
        });
        store::save(dir, &f).unwrap();
    }

    #[test]
    fn persist_writes_spec_name_and_outdated_without_git() {
        let dir = scratch("no-git");
        seed_module(&dir, "http_kit", "http_kit");
        let out = persist_intent(
            &dir, "http_kit", "http_kit", "# HTTP 客户端\n新意图", Some("HTTP 客户端"),
        )
        .unwrap();
        assert_eq!(
            agents_md::read_spec(&dir.join("http_kit")).unwrap().as_deref(),
            Some("# HTTP 客户端\n新意图")
        );
        let f = store::load(&dir).unwrap().unwrap();
        let m = f.module("http_kit").unwrap();
        assert_eq!(m.name.as_deref(), Some("HTTP 客户端"));
        assert_eq!(m.build_state, BuildState::Outdated);
        assert_eq!(out.commit, None); // 非 git 仓库
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn persist_creates_meta_for_new_module() {
        let dir = scratch("new-module");
        std::fs::create_dir_all(dir.join("calc")).unwrap();
        persist_intent(&dir, "calc", "calc", "# 计算器", Some("计算器")).unwrap();
        let f = store::load(&dir).unwrap().unwrap();
        assert_eq!(f.module("calc").unwrap().name.as_deref(), Some("计算器"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn persist_container_keeps_state_and_infers_kind() {
        let dir = scratch("container");
        std::fs::create_dir_all(dir.join("ui_shell")).unwrap();
        // 首次 grill 容器：kind 推断为 Container，不置「待重建」。
        persist_intent(&dir, "ui_shell", "ui_shell", "# ui_shell\n\n容器模块\n", Some("界面外壳")).unwrap();
        let f = store::load(&dir).unwrap().unwrap();
        let m = f.module("ui_shell").unwrap();
        assert_eq!(m.kind, ModuleKind::Container);
        assert_eq!(m.name.as_deref(), Some("界面外壳"));
        assert_eq!(m.build_state, BuildState::Never);
        // 已有容器再改意图：仍不置 Outdated。
        persist_intent(&dir, "ui_shell", "ui_shell", "# ui_shell\n\n容器模块\n", None).unwrap();
        let f = store::load(&dir).unwrap().unwrap();
        assert_eq!(f.module("ui_shell").unwrap().build_state, BuildState::Never);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn persist_new_module_creates_folder_meta_and_spec() {
        let dir = scratch("new-module-full");
        // 父模块（容器）已在磁盘上。
        std::fs::create_dir_all(dir.join("ui_shell")).unwrap();
        let out = persist_new_module(
            &dir, "ui_shell", "login_page", ModuleKind::Ui, "# login_page\n\n界面意图", Some("登录页"),
        )
        .unwrap();
        assert!(dir.join("ui_shell/login_page/AGENTS.md").exists());
        let f = store::load(&dir).unwrap().unwrap();
        let m = f.module("login_page").unwrap();
        assert_eq!(m.path, "ui_shell/login_page");
        assert_eq!(m.kind, ModuleKind::Ui);
        assert_eq!(m.name.as_deref(), Some("登录页"));
        assert_eq!(m.build_state, BuildState::Outdated);
        assert_eq!(out.commit, None);
        // 根下新建（父路径 "."）：容器不置「待重建」。
        persist_new_module(
            &dir, ".", "core_kit", ModuleKind::Container, "# core_kit\n\n容器模块\n", None,
        )
        .unwrap();
        let f = store::load(&dir).unwrap().unwrap();
        let m = f.module("core_kit").unwrap();
        assert_eq!(m.path, "core_kit");
        assert_eq!(m.kind, ModuleKind::Container);
        assert_eq!(m.build_state, BuildState::Never);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn persist_new_module_rejects_invalid_or_conflicting_id() {
        let dir = scratch("new-module-conflict");
        seed_module(&dir, "http_kit", "http_kit");
        // 非法 id。
        let err = persist_new_module(&dir, ".", "Bad-Id", ModuleKind::Logic, "# x", None)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        // 与既有模块 id 冲突。
        let err = persist_new_module(&dir, ".", "http_kit", ModuleKind::Logic, "# x", None)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        // 与磁盘文件夹冲突（文件夹无 AGENTS.md，不在 duang.json 中）。
        std::fs::create_dir_all(dir.join("plain_dir")).unwrap();
        let err = persist_new_module(&dir, ".", "plain_dir", ModuleKind::Logic, "# x", None)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        // 根模块不能新建。
        let err = persist_new_module(&dir, ".", "new_root", ModuleKind::Root, "# x", None)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn persist_commits_only_intent_files() {
        let dir = scratch("git");
        seed_module(&dir, "http_kit", "http_kit");
        let git = |args: &[&str]| {
            Command::new("git").arg("-C").arg(&dir).args(args).output().unwrap()
        };
        assert!(git(&["init", "-q"]).status.success());
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "test"]);
        // 一个无关的代码文件，且已被用户暂存：commit 不得夹带它。
        std::fs::write(dir.join("code.rs"), "fn main() {}").unwrap();
        git(&["add", "code.rs"]);

        let out = persist_intent(&dir, "http_kit", "http_kit", "# 新意图", Some("新名称")).unwrap();
        assert!(matches!(out.commit, Some(CommitOutcome::Committed(_))), "{:?}", out.commit);

        // commit 内容只含意图文件。
        let show = git(&["show", "--name-only", "--format=", "HEAD"]);
        let files = String::from_utf8_lossy(&show.stdout);
        assert!(files.contains("duang.json"));
        assert!(files.contains("http_kit/AGENTS.md"));
        assert!(!files.contains("code.rs"), "commit 夹带了代码: {files}");
        // code.rs 仍留在暂存区，未被提交。
        let staged = git(&["diff", "--cached", "--name-only"]);
        assert!(String::from_utf8_lossy(&staged.stdout).contains("code.rs"));

        // 再写同样内容 → NothingToCommit。
        let out2 = persist_intent(&dir, "http_kit", "http_kit", "# 新意图", Some("新名称")).unwrap();
        assert_eq!(out2.commit, Some(CommitOutcome::NothingToCommit));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}