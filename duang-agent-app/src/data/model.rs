//! duang.json 的数据模型。
//!
//! 事实源分工：文件夹（含 AGENTS.md）决定模块的存在与嵌套；
//! duang.json 决定元数据（name、kind、deps、重建状态、概览视口）。

use serde::{Deserialize, Serialize};

/// duang.json 的 schema 版本。
pub const SCHEMA_VERSION: &str = "duang-agent/project@1";

/// 模块类型（README.md：根模块、逻辑模块、UI 模块、容器模块）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ModuleKind {
    Root,
    #[default]
    Logic,
    Ui,
    /// 仅容纳子模块、自身不允许有直接代码的容器模块。
    Container,
}

impl ModuleKind {
    /// 界面显示的中文类型名。
    pub fn label(self) -> &'static str {
        match self {
            ModuleKind::Root => "根模块",
            ModuleKind::Logic => "逻辑模块",
            ModuleKind::Ui => "UI 模块",
            ModuleKind::Container => "容器模块",
        }
    }
}

/// 重建状态（ui1：never | outdated | fresh）。
/// 「未保存 ●」是内存中的编辑状态，不落盘。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BuildState {
    /// 从未重建。
    #[default]
    Never,
    /// 意图已变更，待重建。
    Outdated,
    /// 已按当前意图重建。
    Fresh,
}

/// 单个模块的元数据。id 严格等于文件夹名；name 是易读显示名。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleMeta {
    /// 模块 id：英文小写字母和下划线（既有文件夹宽容读取）。
    pub id: String,
    /// 显示名称（可中文）。缺失时界面回退显示 id。
    #[serde(default)]
    pub name: Option<String>,
    /// 相对项目根的文件夹路径，`.` 表示根模块；嵌套由路径层级决定。
    pub path: String,
    #[serde(default)]
    pub kind: ModuleKind,
    /// 本模块依赖的上游模块 id（使用方声明；箭头渲染为 提供方 → 使用方）。
    #[serde(default)]
    pub deps: Vec<String>,
    #[serde(default)]
    pub build_state: BuildState,
    /// 上次重建完成时间（Unix 毫秒）。
    #[serde(default)]
    pub last_build: Option<u64>,
}

impl ModuleMeta {
    /// 界面显示名：name 优先，回退 id（与 ui1「无标题用文件夹名」一致）。
    pub fn display_name(&self) -> &str {
        self.name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.id)
    }

    /// 父模块路径：`a/b/c` → `a/b`；顶层模块 → `.`；根模块 → None。
    pub fn parent_path(&self) -> Option<&str> {
        if self.path == "." {
            return None;
        }
        Some(match self.path.rfind('/') {
            Some(i) => &self.path[..i],
            None => ".",
        })
    }
}

/// 概览画布视口（布局由树算法自动生成，只持久化视口）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Viewport {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default = "default_zoom")]
    pub zoom: f64,
}

fn default_zoom() -> f64 {
    1.0
}

impl Default for Viewport {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, zoom: 1.0 }
    }
}

/// 项目根 duang.json 的完整内容。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuangFile {
    pub schema_version: String,
    #[serde(default)]
    pub modules: Vec<ModuleMeta>,
    #[serde(default)]
    pub viewport: Viewport,
}

impl Default for DuangFile {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION.to_string(),
            modules: Vec::new(),
            viewport: Viewport::default(),
        }
    }
}

impl DuangFile {
    pub fn module(&self, id: &str) -> Option<&ModuleMeta> {
        self.modules.iter().find(|m| m.id == id)
    }

    pub fn module_mut(&mut self, id: &str) -> Option<&mut ModuleMeta> {
        self.modules.iter_mut().find(|m| m.id == id)
    }

    /// 按 id 排序，保证写盘稳定、diff 最小。
    pub fn sort_modules(&mut self) {
        self.modules.sort_by(|a, b| a.id.cmp(&b.id));
    }
}

/// 新建模块的 id 校验：非空，仅小写英文字母与下划线。
pub fn is_valid_new_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_id_rules() {
        assert!(is_valid_new_id("learn_app"));
        assert!(is_valid_new_id("http_kit"));
        assert!(!is_valid_new_id(""));
        assert!(!is_valid_new_id("shop-demo"));
        assert!(!is_valid_new_id("Shop"));
        assert!(!is_valid_new_id("模块"));
        assert!(!is_valid_new_id("a1"));
    }

    #[test]
    fn legacy_folder_id_reads_leniently() {
        let m: ModuleMeta =
            serde_json::from_str(r#"{"id":"shop-demo","path":"shop-demo"}"#).unwrap();
        assert_eq!(m.id, "shop-demo");
        assert_eq!(m.kind, ModuleKind::Logic);
        assert_eq!(m.build_state, BuildState::Never);
    }

    #[test]
    fn kind_labels_are_chinese() {
        assert_eq!(ModuleKind::Root.label(), "根模块");
        assert_eq!(ModuleKind::Logic.label(), "逻辑模块");
        assert_eq!(ModuleKind::Ui.label(), "UI 模块");
        assert_eq!(ModuleKind::Container.label(), "容器模块");
        // 序列化仍是小写英文（落盘契约）。
        assert_eq!(serde_json::to_string(&ModuleKind::Container).unwrap(), "\"container\"");
    }

    #[test]
    fn display_name_prefers_name_falls_back_to_id() {
        let mut m = ModuleMeta {
            id: "http_kit".into(),
            name: None,
            path: "modules/http_kit".into(),
            kind: ModuleKind::Logic,
            deps: vec![],
            build_state: BuildState::Never,
            last_build: None,
        };
        assert_eq!(m.display_name(), "http_kit");
        m.name = Some("  ".into());
        assert_eq!(m.display_name(), "http_kit");
        m.name = Some("HTTP 客户端".into());
        assert_eq!(m.display_name(), "HTTP 客户端");
    }

    #[test]
    fn parent_path_from_nesting() {
        let mk = |path: &str| ModuleMeta {
            id: "x".into(),
            name: None,
            path: path.into(),
            kind: ModuleKind::Logic,
            deps: vec![],
            build_state: BuildState::Never,
            last_build: None,
        };
        assert_eq!(mk(".").parent_path(), None);
        assert_eq!(mk("http_kit").parent_path(), Some("."));
        assert_eq!(mk("ui_shell/login_page").parent_path(), Some("ui_shell"));
        assert_eq!(mk("a/b/c").parent_path(), Some("a/b"));
    }

    #[test]
    fn duang_file_roundtrip() {
        let mut f = DuangFile::default();
        f.modules.push(ModuleMeta {
            id: "learn_app".into(),
            name: Some("学习应用".into()),
            path: ".".into(),
            kind: ModuleKind::Root,
            deps: vec![],
            build_state: BuildState::Fresh,
            last_build: Some(1_764_700_000_000),
        });
        f.modules.push(ModuleMeta {
            id: "http_kit".into(),
            name: None,
            path: "modules/http_kit".into(),
            kind: ModuleKind::Logic,
            deps: vec!["learn_app".into()],
            build_state: BuildState::Outdated,
            last_build: None,
        });
        f.viewport = Viewport { x: -120.5, y: 40.0, zoom: 0.8 };
        let json = serde_json::to_string_pretty(&f).unwrap();
        let back: DuangFile = serde_json::from_str(&json).unwrap();
        assert_eq!(f, back);
        assert_eq!(back.module("http_kit").unwrap().deps, ["learn_app"]);
    }

    #[test]
    fn minimal_duang_file_uses_defaults() {
        let f: DuangFile = serde_json::from_str(
            r#"{"schemaVersion":"duang-agent/project@1"}"#,
        )
        .unwrap();
        assert!(f.modules.is_empty());
        assert_eq!(f.viewport.zoom, 1.0);
    }
}