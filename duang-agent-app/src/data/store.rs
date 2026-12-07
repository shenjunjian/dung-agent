//! duang.json 的磁盘读写（原子写入：临时文件 + rename）。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::model::DuangFile;

pub const DUANG_FILE_NAME: &str = "duang.json";

pub fn duang_path(project_root: &Path) -> PathBuf {
    project_root.join(DUANG_FILE_NAME)
}

/// 读取项目根的 duang.json；文件不存在返回 None（首次打开，待扫描生成）。
///
/// 兼容旧格式：`isContainer: true` 迁移为 `kind: "container"`（下次 save 落成新格式）。
pub fn load(project_root: &Path) -> io::Result<Option<DuangFile>> {
    let path = duang_path(project_root);
    match fs::read_to_string(&path) {
        Ok(text) => {
            // 容忍 UTF-8 BOM（如 PowerShell ConvertTo-Json 写出的文件）。
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            let mut value: serde_json::Value = serde_json::from_str(text).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{} 解析失败: {e}", path.display()),
                )
            })?;
            if let Some(modules) = value.get_mut("modules").and_then(|m| m.as_array_mut()) {
                for m in modules {
                    let was_container = m
                        .get("isContainer")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if let Some(obj) = m.as_object_mut() {
                        obj.remove("isContainer");
                        if was_container {
                            obj.insert("kind".into(), serde_json::Value::from("container"));
                        }
                    }
                }
            }
            let file = serde_json::from_value(value).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{} 解析失败: {e}", path.display()),
                )
            })?;
            Ok(Some(file))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// 原子写入 duang.json（pretty JSON，模块按 id 排序保证 diff 稳定）。
pub fn save(project_root: &Path, file: &DuangFile) -> io::Result<()> {
    let mut file = file.clone();
    file.sort_modules();
    let json = serde_json::to_string_pretty(&file)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let path = duang_path(project_root);
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json + "\n")?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::model::{BuildState, ModuleKind, ModuleMeta};

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("duang-store-test-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn load_missing_returns_none() {
        let dir = scratch_dir("missing");
        assert!(load(&dir).unwrap().is_none());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_then_load_roundtrip_sorted() {
        let dir = scratch_dir("roundtrip");
        let mut f = DuangFile::default();
        for id in ["z_mod", "a_mod"] {
            f.modules.push(ModuleMeta {
                id: id.into(),
                name: Some(format!("名称 {id}")),
                path: id.into(),
                kind: ModuleKind::Logic,
                deps: vec![],
                build_state: BuildState::Never,
                last_build: None,
            });
        }
        save(&dir, &f).unwrap();
        let back = load(&dir).unwrap().unwrap();
        assert_eq!(back.modules[0].id, "a_mod");
        assert_eq!(back.modules[1].id, "z_mod");
        assert_eq!(back.modules[0].name.as_deref(), Some("名称 a_mod"));
        assert!(!duang_path(&dir).with_extension("json.tmp").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_invalid_json_is_error() {
        let dir = scratch_dir("invalid");
        fs::write(duang_path(&dir), "{ not json").unwrap();
        let err = load(&dir).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_tolerates_utf8_bom() {
        let dir = scratch_dir("bom");
        fs::write(
            duang_path(&dir),
            "\u{feff}{\"schemaVersion\":\"duang-agent/project@1\",\"modules\":[\
             {\"id\":\"login_container\",\"path\":\"login_container\",\"kind\":\"container\"}]}",
        )
        .unwrap();
        let f = load(&dir).unwrap().unwrap();
        assert_eq!(f.module("login_container").unwrap().kind, ModuleKind::Container);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn legacy_is_container_migrates_to_container_kind() {
        let dir = scratch_dir("legacy-container");
        fs::write(
            duang_path(&dir),
            r#"{"schemaVersion":"duang-agent/project@1","modules":[
                {"id":"ui_shell","path":"ui_shell","kind":"logic","isContainer":true},
                {"id":"http_kit","path":"http_kit","kind":"logic","isContainer":false}
            ]}"#,
        )
        .unwrap();
        let f = load(&dir).unwrap().unwrap();
        assert_eq!(f.module("ui_shell").unwrap().kind, ModuleKind::Container);
        assert_eq!(f.module("http_kit").unwrap().kind, ModuleKind::Logic);
        // 再 save 后落盘为新格式：无 isContainer，kind 为 container。
        save(&dir, &f).unwrap();
        let text = fs::read_to_string(duang_path(&dir)).unwrap();
        assert!(!text.contains("isContainer"));
        assert!(text.contains("\"container\""));
        fs::remove_dir_all(&dir).unwrap();
    }
}