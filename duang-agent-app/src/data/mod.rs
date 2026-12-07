//! 项目数据模型：模块 id + 显示名称 name、duang.json 持久化格式。
//!
//! 约定（README.md）：
//! - 模块 id 由英文小写字母和下划线组成，严格等于模块文件夹名；
//!   对既有文件夹（如 `shop-demo`）宽容读取，仅新建模块时严格校验。
//! - 模块名称 name 是易读显示名（可中文），持久化在 duang.json；
//!   文件夹名只能承载 id，名称必须有元数据落点。
//! - 嵌套关系由文件夹包含决定（path 层级），不另存 parentId。
//! - deps 记录本模块依赖的上游模块 id（使用方声明）；
//!   概览渲染时箭头方向为 提供方 → 使用方。

pub mod agents_md;
pub mod local_skills;
pub mod model;
pub mod recent;
pub mod scan;
pub mod settings;
pub mod store;

pub use model::{is_valid_new_id, BuildState, DuangFile, ModuleKind, ModuleMeta, Viewport};