//! 工作台主界面：顶栏 + 左侧模块树 + 右侧模块详情（对照 ui1/index.html）。
//!
//! 显示约定（用户补充需求）：
//! - 模块树行显示 name（缺失回退 id），次级文字显示 id；
//! - 详情面板标题显示 name，id 以徽章形式保留、点击复制；
//! - 筛选框同时匹配 name 和 id，命中路径自动展开；
//! - 顶栏 brand：彩色 logo；标题打开项目前为 duang-agent，打开后为项目文件夹名；
//! - 「打开项目」入口在最近项目菜单第一项，分隔线后为最近项目（最多 20 条）。

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::text::markdown;
use gpui_kit::component::tree::{TreeEvent, TreeItem, TreeState, tree};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::data::{agents_md, recent, scan, store, BuildState, DuangFile, ModuleKind, ModuleMeta};
use crate::grill;
use crate::ui::delete_dialog::{DeleteConfirmed, DeleteDialog};
use crate::ui::grill_drawer::{GrillContext, GrillDrawer};
use crate::ui::overview::{OverviewEvent, OverviewView};
use crate::ui::rebuild_dialog::{RebuildContext, RebuildDialog};
use crate::ui::settings_dialog::SettingsDialog;
use crate::ui::theme::tokens;

gpui_kit::actions!(workbench, [SaveSpec]);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 模块相对路径 → 磁盘目录（`.` 表示项目根）。
fn module_dir(root: &std::path::Path, rel_path: &str) -> PathBuf {
    if rel_path == "." {
        root.to_path_buf()
    } else {
        root.join(rel_path)
    }
}

impl Workbench {
    /// 把最新模块数据同步到概览视图（打开项目 / grill / rebuild 后调用）。
    fn sync_overview(&mut self, cx: &mut Context<Self>) {
        let modules = self.duang.modules.clone();
        let root = self.project_root.clone();
        let vp = self.duang.viewport;
        self.overview.update(cx, |ov, cx| {
            ov.set_data(modules, root, cx);
            ov.load_viewport(vp);
        });
    }
}

/// 视图切换（ui1 顶栏分段开关）。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Detail,
    Overview,
}

/// 详情面板的预览/编辑切换（ui1 mode-switch）。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SpecMode {
    Preview,
    Edit,
}

/// ui1 顶栏 brand logo（内置 SVG，不依赖网络资源）。
/// gpui 的 svg()/Icon 渲染为单色 alpha mask，彩色渐变需经 SvgRenderer
/// 光栅化后用 img() 显示，见 Workbench::new 的 brand_image。
const BRAND_SVG: &[u8] = include_bytes!("../../assets/brand.svg");

/// 筛选规则：同时匹配 name 和 id（大小写不敏感）。
pub fn matches_filter(m: &ModuleMeta, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    m.id.to_lowercase().contains(&q) || m.display_name().to_lowercase().contains(&q)
}

/// 由模块元数据构建树（嵌套来自 path 层级），应用筛选并展开命中路径。
/// 返回 (根 TreeItem 列表, id → 元数据索引)。
pub fn build_tree_items(
    modules: &[ModuleMeta],
    query: &str,
) -> (Vec<TreeItem>, HashMap<String, usize>) {
    let mut index = HashMap::new();
    for (i, m) in modules.iter().enumerate() {
        index.insert(m.id.clone(), i);
    }

    // 命中集合：自身匹配，或任一后代匹配（保证命中路径可见）。
    let filtering = !query.trim().is_empty();
    let mut visible: Vec<bool> = modules.iter().map(|m| matches_filter(m, query)).collect();
    if filtering {
        // 自底向上：path 深的先处理，把命中传播给祖先。
        let mut order: Vec<usize> = (0..modules.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(modules[i].path.matches('/').count()));
        for &i in &order {
            if !visible[i] {
                continue;
            }
            let mut parent = modules[i].parent_path();
            while let Some(pp) = parent {
                if let Some(pi) = modules.iter().position(|m| m.path == pp) {
                    visible[pi] = true;
                    parent = modules[pi].parent_path();
                } else {
                    break;
                }
            }
        }
    }

    // path → 模块下标；按 path 排序保证父先于子。
    let mut by_path: HashMap<&str, usize> = HashMap::new();
    for (i, m) in modules.iter().enumerate() {
        by_path.insert(m.path.as_str(), i);
    }
    let mut order: Vec<usize> = (0..modules.len()).collect();
    order.sort_by(|&a, &b| modules[a].path.cmp(&modules[b].path));

    let mut items: HashMap<usize, TreeItem> = HashMap::new();
    let mut roots: Vec<TreeItem> = Vec::new();
    for &i in &order {
        if filtering && !visible[i] {
            continue;
        }
        let m = &modules[i];
        let item = TreeItem::new(m.id.clone(), m.display_name().to_string())
            .expanded(true); // 首版全展开；筛选时命中路径必须可见
        items.insert(i, item);
    }
    // 逆序挂子：先处理深层，把已建好的子项并入父项。
    for &i in order.iter().rev() {
        let Some(item) = items.remove(&i) else { continue };
        let m = &modules[i];
        match m.parent_path().and_then(|pp| by_path.get(pp).copied()) {
            Some(pi) if items.contains_key(&pi) => {
                let parent = items.get_mut(&pi).unwrap();
                parent.children.insert(0, item);
            }
            _ => roots.push(item),
        }
    }
    roots.sort_by(|a, b| a.id.cmp(&b.id));
    (roots, index)
}

/// 工作台状态。数据层接线（打开项目/扫描/保存）在 plan_phase_02 完成，
/// 当前用演示数据驱动界面，保证 name/id 显示约定可验证。
pub struct Workbench {
    pub duang: DuangFile,
    /// 新建模块草稿：仅内存占位（不建文件夹、不写 duang.json），
    /// Grill Me 确认 id 并落盘后转正移除。
    pub drafts: Vec<ModuleMeta>,
    /// 当前打开的项目根；None 显示空状态。
    pub project_root: Option<PathBuf>,
    /// 模块 id → AGENTS.md 文本（打开项目时载入，保存时更新）。
    pub specs: HashMap<String, String>,
    pub recent: recent::RecentList,
    /// 最近一次操作的状态/错误提示。
    pub status_message: Option<String>,
    pub module_ix: HashMap<String, usize>,
    /// 树渲染用的合并列表：已落盘模块 + 内存草稿（module_ix 指向这里）。
    pub tree_modules: Vec<ModuleMeta>,
    pub tree_state: Entity<TreeState>,
    pub filter_input: Entity<InputState>,
    pub filter_query: String,
    pub selected_id: Option<String>,
    pub view: ViewMode,
    pub spec_mode: SpecMode,
    /// 进入编辑时载入的文本；保存/切换模块时重置。
    pub spec_editor: Entity<TextareaState>,
    /// 编辑中的模块 id（与 selected_id 不同说明切走了模块）。
    pub editing_id: Option<String>,
    /// 未保存修改（ui1「未保存 ●」）。
    pub spec_dirty: bool,
    /// 彩色 brand logo（启动时光栅化一次；失败回退单色 Icon）。
    brand_image: Option<Arc<RenderImage>>,
    /// 上次设置的窗口标题（避免每帧调平台 API）。
    window_title: String,
    pub settings_dialog: Entity<SettingsDialog>,
    pub grill_drawer: Entity<GrillDrawer>,
    pub rebuild_dialog: Entity<RebuildDialog>,
    pub delete_dialog: Entity<DeleteDialog>,
    pub overview: Entity<OverviewView>,
    focus_handle: FocusHandle,
}

impl Workbench {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("筛选模块…（同时匹配名称与 id）")
        });
        cx.subscribe(&filter_input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter_query = input.read(cx).value().to_string();
                this.rebuild_tree(cx);
            }
        })
        .detach();

        let tree_state = cx.new(|cx| TreeState::new(cx));
        // 树展开/折叠事件 → 重绘（选中联动在点击与 render 中同步）。
        cx.subscribe(&tree_state, |_this: &mut Self, _state, _ev: &TreeEvent, cx| {
            cx.notify();
        })
        .detach();

        let spec_editor = cx.new(|cx| TextareaState::new(window, cx));
        cx.subscribe(&spec_editor, |this, _input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.spec_mode == SpecMode::Edit {
                this.spec_dirty = true;
                cx.notify();
            }
        })
        .detach();

        let settings_dialog = cx.new(SettingsDialog::new);
        cx.observe(&settings_dialog, |_, _, cx| cx.notify()).detach();
        let grill_drawer = cx.new(|cx| GrillDrawer::new(window, cx));
        cx.observe(&grill_drawer, |this, drawer, cx| {
            // 草稿转正：移除占位节点，选中新模块（随后重扫会载入真实元数据）。
            if let Some((placeholder_id, new_id)) = drawer.update(cx, |d, _| d.finalized_draft.take()) {
                this.drafts.retain(|m| m.id != placeholder_id);
                this.specs.remove(&placeholder_id);
                this.selected_id = Some(new_id);
            }
            // 草稿被放弃（未落盘即关闭 Grill）：移除占位节点，不碰磁盘。
            if let Some(placeholder_id) = drawer.update(cx, |d, _| d.abandoned_draft.take()) {
                this.drafts.retain(|m| m.id != placeholder_id);
                this.specs.remove(&placeholder_id);
                if this.selected_id.as_deref() == Some(placeholder_id.as_str()) {
                    this.selected_id = None;
                }
            }
            // 抽屉落盘后刷新详情缓存与状态徽章。
            if let Some(root) = this.project_root.clone()
                && let Ok(duang) = scan::scan_project(&root) {
                    for m in &duang.modules {
                        let dir = module_dir(&root, &m.path);
                        if let Ok(Some(text)) = agents_md::read_spec(&dir) {
                            this.specs.insert(m.id.clone(), text);
                        }
                    }
                    this.duang = duang;
                    this.rebuild_tree(cx);
                    this.sync_overview(cx);
                }
            // 「立即开发」：消费请求，选中该模块并打开 ReBuild 确认弹窗。
            let requested = drawer.update(cx, |d, _| d.rebuild_requested.take());
            if let Some(gctx) = requested {
                this.selected_id = Some(gctx.module_id.clone());
                let item_id: SharedString = gctx.module_id.clone().into();
                this.tree_state.update(cx, |state, cx| {
                    if let Some(ix) = state.index_of(&item_id) {
                        state.set_selected_index(Some(ix), cx);
                    }
                });
                this.open_rebuild(cx);
            }
            cx.notify();
        })
        .detach();
        let rebuild_dialog = cx.new(RebuildDialog::new);
        cx.observe(&rebuild_dialog, |this, _, cx| {
            // 重建结束后刷新状态徽章。
            if let Some(root) = this.project_root.clone()
                && let Ok(duang) = scan::scan_project(&root) {
                    this.duang = duang;
                    this.rebuild_tree(cx);
                    this.sync_overview(cx);
                }
            cx.notify();
        })
        .detach();
        let delete_dialog = cx.new(DeleteDialog::new);
        cx.subscribe(&delete_dialog, |this, _dlg, ev: &DeleteConfirmed, cx| {
            this.delete_module(&ev.0, cx);
        })
        .detach();
        let overview = cx.new(OverviewView::new);
        cx.subscribe(&overview, |this, _ov, ev: &OverviewEvent, cx| {
            match ev {
                OverviewEvent::OpenModule(id) => {
                    // 点击节点 → 回到该模块详情。
                    this.selected_id = Some(id.clone());
                    let item_id: SharedString = id.clone().into();
                    this.tree_state.update(cx, |state, cx| {
                        if let Some(ix) = state.index_of(&item_id) {
                            state.set_selected_index(Some(ix), cx);
                        }
                    });
                    this.view = ViewMode::Detail;
                    cx.notify();
                }
            }
        })
        .detach();

        // 彩色 logo：SvgRenderer 光栅化为位图（svg() 元素只出单色剪影）。
        // scale_factor 2.0（内部再乘平滑系数），128px 位图供 28px 显示。
        let brand_image = cx.svg_renderer().render_single_frame(BRAND_SVG, 2.0).ok();

        let mut this = Self {
            duang: DuangFile::default(),
            drafts: Vec::new(),
            project_root: None,
            specs: HashMap::new(),
            recent: recent::load(),
            status_message: None,
            module_ix: HashMap::new(),
            tree_modules: Vec::new(),
            tree_state,
            filter_input,
            filter_query: String::new(),
            selected_id: None,
            view: ViewMode::Detail,
            spec_mode: SpecMode::Preview,
            spec_editor,
            editing_id: None,
            spec_dirty: false,
            brand_image,
            window_title: String::new(),
            settings_dialog,
            grill_drawer,
            rebuild_dialog,
            delete_dialog,
            overview,
            focus_handle: cx.focus_handle(),
        };
        cx.bind_keys([KeyBinding::new("ctrl-s", SaveSpec, Some("Workbench"))]);
        this.rebuild_tree(cx);
        this
    }

    /// 打开项目对话框：Windows 文件夹选择器（rfd 异步）。
    fn open_project_dialog(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let folder = rfd::AsyncFileDialog::new()
                .set_title("选择项目文件夹")
                .pick_folder()
                .await;
            let Some(folder) = folder else { return };
            let path = folder.path().to_path_buf();
            let _ = this.update(cx, |this, cx| this.open_project(path, cx));
        })
        .detach();
    }

    /// 打开项目：扫描文件夹 → 同步 duang.json → 载入 AGENTS.md → 记录最近项目。
    fn open_project(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        match scan::scan_project(&root) {
            Ok(duang) => {
                if let Err(e) = store::save(&root, &duang) {
                    self.status_message = Some(format!("duang.json 写入失败: {e}"));
                }
                let mut specs = HashMap::new();
                for m in &duang.modules {
                    let dir = module_dir(&root, &m.path);
                    if let Ok(Some(text)) = agents_md::read_spec(&dir) {
                        specs.insert(m.id.clone(), text);
                    }
                }
                self.duang = duang;
                self.specs = specs;
                self.drafts.clear();
                self.project_root = Some(root.clone());
                self.selected_id = None;
                self.editing_id = None;
                self.spec_dirty = false;
                self.spec_mode = SpecMode::Preview;
                recent::touch(&mut self.recent, &root, now_ms());
                if let Err(e) = recent::save(&self.recent) {
                    self.status_message = Some(format!("最近项目保存失败: {e}"));
                } else {
                    self.status_message = Some(format!("已打开 {}", root.display()));
                }
                self.rebuild_tree(cx);
                self.sync_overview(cx);
            }
            Err(e) => {
                self.status_message = Some(format!("打开失败: {e}"));
            }
        }
        cx.notify();
    }

    fn rebuild_tree(&mut self, cx: &mut Context<Self>) {
        // 树数据 = 已落盘模块 + 内存草稿（草稿不落盘，转正/放弃后移除）。
        let mut merged = self.duang.modules.clone();
        merged.extend(self.drafts.iter().cloned());
        let (roots, index) = build_tree_items(&merged, &self.filter_query);
        self.module_ix = index;
        self.tree_modules = merged;
        self.tree_state.update(cx, |state, cx| {
            state.set_items(roots, cx);
            if let Some(id) = &self.selected_id {
                let item_id: SharedString = id.clone().into();
                if let Some(ix) = state.index_of(&item_id) {
                    state.set_selected_index(Some(ix), cx);
                }
            } else {
                state.set_selected_index(None, cx);
            }
        });
        cx.notify();
    }

    fn selected_module(&self) -> Option<&ModuleMeta> {
        self.selected_id
            .as_ref()
            .and_then(|id| self.module_ix.get(id))
            .map(|&i| &self.tree_modules[i])
    }

    fn is_draft(&self, id: &str) -> bool {
        self.drafts.iter().any(|m| m.id == id)
    }

    /// 是否有子模块（path 层级决定嵌套）。
    fn has_children(&self, m: &ModuleMeta) -> bool {
        self.duang.modules.iter().any(|x| x.parent_path() == Some(m.path.as_str()))
            || self.drafts.iter().any(|x| x.parent_path() == Some(m.path.as_str()))
    }

    /// 删除规则：根模块不可删；叶子模块可删；容器模块无子模块时可删。
    fn can_delete(&self, m: &ModuleMeta) -> bool {
        m.kind != ModuleKind::Root && !self.has_children(m)
    }

    /// 右键「新建 xx 模块」：生成内存草稿（占位 id + 空白意图），
    /// 不建文件夹、不写 duang.json；Grill Me 确认后才落盘。
    fn create_draft(&mut self, parent_id: &str, kind: ModuleKind, cx: &mut Context<Self>) {
        let Some(parent) = self
            .module_ix
            .get(parent_id)
            .map(|&i| self.tree_modules[i].clone())
        else {
            return;
        };
        let kind_slug = match kind {
            ModuleKind::Container => "container",
            ModuleKind::Ui => "ui",
            _ => "logic",
        };
        // 占位 id：new_<kind>_<n>，避开既有模块、草稿与磁盘文件夹。
        let mut n = 1;
        let id = loop {
            let candidate = format!("new_{kind_slug}_{n}");
            let path = if parent.path == "." {
                candidate.clone()
            } else {
                format!("{}/{candidate}", parent.path)
            };
            let taken = self.duang.module(&candidate).is_some()
                || self.drafts.iter().any(|m| m.id == candidate)
                || self
                    .project_root
                    .as_ref()
                    .is_some_and(|root| module_dir(root, &path).exists());
            if !taken {
                break candidate;
            }
            n += 1;
        };
        let path = if parent.path == "." {
            id.clone()
        } else {
            format!("{}/{id}", parent.path)
        };
        let draft = ModuleMeta {
            id: id.clone(),
            name: Some(format!("新{}", kind.label())),
            path,
            kind,
            deps: vec![],
            build_state: BuildState::Never,
            last_build: None,
        };
        self.specs.insert(id.clone(), grill::blank_spec(kind, &id));
        self.drafts.push(draft);
        self.selected_id = Some(id);
        self.spec_mode = SpecMode::Preview;
        self.editing_id = None;
        self.spec_dirty = false;
        self.view = ViewMode::Detail;
        self.status_message =
            Some("已创建草稿模块（未写入磁盘）。点击 Grill Me 确认名称与 id 后才会创建文件夹并更新 duang.json。".to_string());
        self.rebuild_tree(cx);
    }

    /// 执行删除（确认弹窗之后）：草稿仅移除占位；真实模块删文件夹 + 重扫同步 duang.json。
    fn delete_module(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.is_draft(id) {
            self.drafts.retain(|m| m.id != id);
            self.specs.remove(id);
            if self.selected_id.as_deref() == Some(id) {
                self.selected_id = None;
            }
            self.status_message = Some("已移除草稿模块（未写入磁盘）".to_string());
            self.rebuild_tree(cx);
            return;
        }
        let (Some(root), Some(m)) = (
            self.project_root.clone(),
            self.duang.module(id).cloned(),
        ) else {
            return;
        };
        // 双保险：菜单已隐藏不可删项，这里再校验一次。
        if !self.can_delete(&m) {
            self.status_message = Some("该模块不可删除：根模块或仍包含子模块".to_string());
            cx.notify();
            return;
        }
        let dir = module_dir(&root, &m.path);
        if let Err(e) = fs::remove_dir_all(&dir) {
            self.status_message = Some(format!("删除文件夹失败: {e}"));
            cx.notify();
            return;
        }
        // 重扫：模块移除 + 悬空 deps 清理，然后落盘 duang.json。
        match scan::scan_project(&root) {
            Ok(duang) => {
                if let Err(e) = store::save(&root, &duang) {
                    self.status_message = Some(format!("duang.json 写入失败: {e}"));
                } else {
                    self.status_message = Some(format!("已删除模块「{}」及其文件夹", m.display_name()));
                }
                self.duang = duang;
                self.specs.remove(id);
                if self.selected_id.as_deref() == Some(id) {
                    self.selected_id = None;
                    self.editing_id = None;
                    self.spec_dirty = false;
                }
                self.rebuild_tree(cx);
                self.sync_overview(cx);
            }
            Err(e) => {
                self.status_message = Some(format!("删除后重扫失败: {e}"));
            }
        }
        cx.notify();
    }

    /// 进入编辑：载入当前模块意图文本（切换模块时重置脏标记）。
    fn enter_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_id != self.selected_id {
            let spec = self
                .selected_id
                .as_ref()
                .and_then(|id| self.specs.get(id))
                .cloned()
                .unwrap_or_default();
            self.spec_editor.update(cx, |editor, cx| {
                editor.set_value(spec, window, cx);
            });
            self.editing_id = self.selected_id.clone();
            self.spec_dirty = false;
        }
        self.spec_mode = SpecMode::Edit;
        cx.notify();
    }

    /// 保存编辑：写 AGENTS.md → 置「待重建」→ 同步 duang.json。
    fn save_spec(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let (Some(id), Some(root)) = (self.selected_id.clone(), self.project_root.clone()) else {
            return;
        };
        // 草稿模块尚未落盘，无 AGENTS.md 可写；请走 Grill Me。
        if self.is_draft(&id) {
            self.status_message = Some("草稿模块尚未落盘，请点击 Grill Me 确认名称与 id 后再保存意图".to_string());
            cx.notify();
            return;
        }
        let text = self.spec_editor.read(cx).value().to_string();
        let Some(path) = self.duang.module(&id).map(|m| m.path.clone()) else {
            return;
        };
        let dir = module_dir(&root, &path);
        match agents_md::write_spec(&dir, &text) {
            Ok(()) => {
                self.specs.insert(id.clone(), text);
                let is_container = self
                    .duang
                    .module(&id)
                    .map(|m| m.kind == ModuleKind::Container)
                    .unwrap_or(false);
                // 容器模块无代码，不存在「待重建」。
                if !is_container && let Some(meta) = self.duang.module_mut(&id) {
                    meta.build_state = BuildState::Outdated;
                }
                if let Err(e) = store::save(&root, &self.duang) {
                    self.status_message = Some(format!("duang.json 写入失败: {e}"));
                } else {
                    self.status_message = Some(if is_container {
                        "已保存 AGENTS.md".to_string()
                    } else {
                        "已保存 AGENTS.md（待重建）".to_string()
                    });
                }
                self.spec_dirty = false;
            }
            Err(e) => {
                self.status_message = Some(format!("保存失败: {e}"));
            }
        }
        cx.notify();
    }

    /// 组装 ReBuild 上下文并打开弹窗（ReBuild 按钮与 Grill「立即开发」共用）。
    fn open_rebuild(&mut self, cx: &mut Context<Self>) {
        let (Some(root), Some(m)) = (self.project_root.clone(), self.selected_module().cloned()) else {
            return;
        };
        // 容器模块不允许有直接代码，无重建任务。
        if m.kind == ModuleKind::Container {
            self.status_message = Some("容器模块仅容纳子模块，无需重建".to_string());
            cx.notify();
            return;
        }
        let root_spec = self
            .duang
            .modules
            .iter()
            .find(|x| x.kind == ModuleKind::Root)
            .and_then(|x| self.specs.get(&x.id))
            .cloned()
            .unwrap_or_default();
        let upstreams = m
            .deps
            .iter()
            .filter_map(|dep| {
                let up = self.duang.module(dep)?;
                Some((
                    up.id.clone(),
                    up.display_name().to_string(),
                    self.specs.get(&up.id).cloned().unwrap_or_default(),
                ))
            })
            .collect();
        let ctx = RebuildContext {
            project_root: root,
            module_spec: self.specs.get(&m.id).cloned().unwrap_or_default(),
            root_spec,
            upstreams,
            has_unsaved: self.spec_dirty,
            module: m,
        };
        self.rebuild_dialog.update(cx, |dlg, cx| dlg.show(ctx, cx));
    }

    fn render_topbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = self.view;
        let project_path = self
            .project_root
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "未打开项目".to_string());
        let path_for_copy = project_path.clone();
        let has_project = self.project_root.is_some();
        // 打开项目前显示产品名，打开后显示项目文件夹名（窗口标题同步）。
        let brand_title = self
            .project_root
            .as_ref()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| "duang-agent".to_string());
        let recent_projects = self.recent.projects.clone();
        let current_root = self.project_root.clone();
        let brand_logo: AnyElement = match &self.brand_image {
            Some(image) => img(image.clone()).size(px(28.)).into_any_element(),
            None => Icon::default().data(BRAND_SVG).size(px(28.)).into_any_element(),
        };
        h_flex()
            .h(px(52.))
            .flex_none()
            .items_center()
            .gap_2()
            .px_3()
            .bg(tokens::bg_deep())
            .border_b_1()
            .border_color(tokens::border())
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(brand_logo)
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens::fg())
                            .child(brand_title),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Icon::new(IconName::Folder)
                            .size_3p5()
                            .text_color(tokens::fg_faint()),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(tokens::fg_muted())
                            .child(project_path),
                    )
                    .when(has_project, |row| {
                        row.child(
                            Button::new("copy-path")
                                .ghost()
                                .compact()
                                .icon(Icon::new(IconName::Copy))
                                .tooltip("复制项目路径")
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        path_for_copy.clone(),
                                    ));
                                }),
                        )
                    }),
            )
            .child(
                // 最近项目：标准下拉菜单。第一项「打开项目」，分隔线后为
                // 最近项目列表（recent::touch 已保证去重置顶、最多 20 条）。
                Button::new("recent-projects")
                    .ghost()
                    .compact()
                    .icon(Icon::new(IconName::Clock))
                    .label("最近项目")
                    .dropdown_menu({
                        let weak_this = cx.entity().downgrade();
                        let weak_open = weak_this.clone();
                        move |mut menu, _window, menu_cx| {
                            // 移除条目后关闭菜单：dropdown 的菜单实体有缓存，
                            // 关闭后下次打开会用最新列表重建。
                            let menu_weak = menu_cx.entity().downgrade();
                            menu = menu.min_w(px(320.)).scrollable(true).item(
                                PopupMenuItem::new("打开项目")
                                    .icon(Icon::new(IconName::FolderOpen))
                                    .on_click({
                                        let weak_open = weak_open.clone();
                                        move |_, _, cx| {
                                            if let Some(handle) = weak_open.upgrade() {
                                                handle.update(cx, |this, cx| {
                                                    this.open_project_dialog(cx);
                                                });
                                            }
                                        }
                                    }),
                            );
                            if !recent_projects.is_empty() {
                                menu = menu.separator();
                            }
                            for p in &recent_projects {
                                let open_path = PathBuf::from(&p.path);
                                let remove_path = p.path.clone();
                                let is_current = current_root
                                    .as_ref()
                                    .is_some_and(|r| r.to_string_lossy() == p.path);
                                let title = p.title.clone();
                                let path_text = p.path.clone();
                                let weak_this = weak_this.clone();
                                let weak_open_item = weak_this.clone();
                                let menu_weak = menu_weak.clone();
                                menu = menu.item(
                                    PopupMenuItem::element(move |_, _| {
                                        let remove_path = remove_path.clone();
                                        let weak_this = weak_this.clone();
                                        let menu_weak = menu_weak.clone();
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(
                                                        h_flex()
                                                            .items_center()
                                                            .gap_1()
                                                            .when(is_current, |row| {
                                                                row.child(
                                                                    Icon::new(IconName::Check)
                                                                        .size_3p5()
                                                                        .text_color(
                                                                            tokens::accent(),
                                                                        ),
                                                                )
                                                            })
                                                            .child(
                                                                div()
                                                                    .text_size(px(13.))
                                                                    .font_weight(
                                                                        FontWeight::SEMIBOLD,
                                                                    )
                                                                    .text_color(tokens::fg())
                                                                    .child(title.clone()),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(tokens::fg_faint())
                                                            .overflow_hidden()
                                                            .text_ellipsis()
                                                            .whitespace_nowrap()
                                                            .child(path_text.clone()),
                                                    ),
                                            )
                                            .child(
                                                Button::new(SharedString::from(format!(
                                                    "recent-remove-{}",
                                                    remove_path
                                                )))
                                                .ghost()
                                                .compact()
                                                .icon(Icon::new(IconName::X))
                                                .tooltip("从最近项目移除")
                                                .on_click(move |_, _, cx| {
                                                    if let Some(handle) = weak_this.upgrade() {
                                                        handle.update(cx, |this, cx| {
                                                            recent::remove(
                                                                &mut this.recent,
                                                                &remove_path,
                                                            );
                                                            let _ = recent::save(&this.recent);
                                                            cx.notify();
                                                        });
                                                    }
                                                    if let Some(menu) = menu_weak.upgrade() {
                                                        menu.update(cx, |_, cx| {
                                                            cx.emit(DismissEvent);
                                                        });
                                                    }
                                                }),
                                            )
                                    })
                                    .on_click(move |_, _, cx| {
                                        if let Some(handle) = weak_open_item.upgrade() {
                                            handle.update(cx, |this, cx| {
                                                this.open_project(open_path.clone(), cx);
                                            });
                                        }
                                    }),
                                );
                            }
                            menu
                        }
                    }),
            )
            .child(div().flex_1())
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new("settings")
                            .ghost()
                            .compact()
                            .label("设置")
                            .tooltip("设置：模型连接与 Skills")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings_dialog.update(cx, |dlg, cx| dlg.show(cx));
                            })),
                    )
                    .child(
                        Button::new("view-detail")
                            .compact()
                            .when(view == ViewMode::Detail, |b| b.primary())
                            .when(view != ViewMode::Detail, |b| b.ghost())
                            .label("模块详情")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.view = ViewMode::Detail;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("view-overview")
                            .compact()
                            .when(view == ViewMode::Overview, |b| b.primary())
                            .when(view != ViewMode::Overview, |b| b.ghost())
                            .label("概览视图")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.view = ViewMode::Overview;
                                cx.notify();
                            })),
                    ),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let modules = self.tree_modules.clone();
        let module_ix = self.module_ix.clone();
        let tree_state = self.tree_state.clone();
        let tree_arg = tree_state.clone();
        let selected_id = self.selected_id.clone();
        let weak_this = cx.entity().downgrade();
        let menu_modules = modules.clone();
        let menu_ix = module_ix.clone();
        let draft_ids: std::collections::HashSet<String> =
            self.drafts.iter().map(|m| m.id.clone()).collect();
        let row_draft_ids = draft_ids.clone();

        v_flex()
            .w(px(292.))
            .flex_none()
            .h_full()
            .bg(tokens::bg_deep())
            .border_r_1()
            .border_color(tokens::border())
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens::fg_muted())
                            .child("模块树"),
                    ),
            )
            .child(
                div().flex_none().px_2().pb_2().child(Input::new(&self.filter_input).small()),
            )
            .child(
                div().flex_1().min_h_0().child(
                    tree(&tree_arg, move |_ix, entry, selected, _window, _cx| {
                        let id = entry.item().id.to_string();
                        let meta = module_ix.get(&id).map(|&i| &modules[i]);
                        let depth = entry.depth();
                        let name = entry.item().label.clone();
                        let kind_icon = match meta.map(|m| m.kind) {
                            Some(ModuleKind::Root) => IconName::Folder,
                            Some(ModuleKind::Ui) => IconName::LayoutDashboard,
                            Some(ModuleKind::Container) => IconName::Boxes,
                            _ => IconName::Box,
                        };
                        let state_mark = meta.map(|m| match m.build_state {
                            // 容器无重建任务，不显示状态标记。
                            _ if m.kind == ModuleKind::Container => ("", tokens::fg_faint()),
                            BuildState::Fresh => ("✓", tokens::accent()),
                            BuildState::Outdated => ("⚠", tokens::amber()),
                            BuildState::Never => ("", tokens::fg_faint()),
                        });
                        let show_id = name.as_ref() != id.as_str();
                        let mut row = h_flex()
                            .items_center()
                            .gap_1p5()
                            .pl(px(8. + depth as f32 * 14.))
                            .child(
                                Icon::new(kind_icon)
                                    .size_3p5()
                                    .text_color(tokens::fg_faint()),
                            )
                            // 主文字：模块名称（易读）。
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(if selected { tokens::fg() } else { tokens::fg_muted() })
                                    .child(name),
                            );
                        // 次级文字：id（name 与 id 不同时才显示，避免重复）。
                        if show_id {
                            row = row.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(tokens::fg_faint())
                                    .child(id.clone()),
                            );
                        }
                        if let Some((mark, color)) = state_mark
                            && !mark.is_empty() {
                                row = row.child(
                                    div().text_size(px(11.)).text_color(color).child(mark),
                                );
                            }
                        // 草稿标记：仅内存占位，尚未落盘。
                        if row_draft_ids.contains(&id) {
                            row = row.child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(tokens::violet())
                                    .child("草稿"),
                            );
                        }
                        let click_id = id.clone();
                        let ts = tree_state.clone();
                        ListItem::new(SharedString::from(format!("tree-row-{id}")))
                            .selected(selected || selected_id.as_deref() == Some(&id))
                            .on_click(move |_, _, cx| {
                                let item_id: SharedString = click_id.clone().into();
                                ts.update(cx, |state, cx| {
                                    if let Some(ix) = state.index_of(&item_id) {
                                        state.set_selected_index(Some(ix), cx);
                                    }
                                });
                            })
                            .child(row)
                    })
                    // 右键菜单：新建三类子模块 + 删除（仅叶子/空容器可删，否则隐藏）。
                    .context_menu(move |_ix, entry, mut menu, _window, _cx| {
                        let id = entry.item().id.to_string();
                        let Some(meta) = menu_ix.get(&id).map(|&i| menu_modules[i].clone()) else {
                            return menu;
                        };
                        let is_draft = draft_ids.contains(&id);
                        // 新建子模块仅限已落盘模块：草稿 id/路径未定，嵌套会失稳。
                        if !is_draft {
                            for (label, kind, icon) in [
                                ("新建容器模块", ModuleKind::Container, IconName::Boxes),
                                ("新建逻辑模块", ModuleKind::Logic, IconName::Box),
                                ("新建UI模块", ModuleKind::Ui, IconName::LayoutDashboard),
                            ] {
                                let weak = weak_this.clone();
                                let parent_id = id.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(label)
                                        .icon(Icon::new(icon))
                                        .on_click(move |_, _, cx| {
                                            if let Some(handle) = weak.upgrade() {
                                                handle.update(cx, |this, cx| {
                                                    this.create_draft(&parent_id, kind, cx);
                                                });
                                            }
                                        }),
                                );
                            }
                        }
                        // 删除：根模块不可删；有子模块（含草稿）不可删 → 隐藏菜单项。
                        let deletable = meta.kind != ModuleKind::Root
                            && !menu_modules
                                .iter()
                                .any(|x| x.parent_path() == Some(meta.path.as_str()));
                        if deletable {
                            if !is_draft {
                                menu = menu.separator();
                            }
                            let weak = weak_this.clone();
                            let delete_id = id.clone();
                            let delete_meta = meta.clone();
                            menu = menu.item(
                                PopupMenuItem::new("删除模块")
                                    .icon(Icon::new(IconName::Trash))
                                    .on_click(move |_, _, cx| {
                                        if let Some(handle) = weak.upgrade() {
                                            handle.update(cx, |this, cx| {
                                                if this.is_draft(&delete_id) {
                                                    // 草稿无磁盘内容，直接移除占位。
                                                    this.delete_module(&delete_id, cx);
                                                } else {
                                                    // 真实模块：先弹警告确认。
                                                    this.delete_dialog.update(cx, |dlg, cx| {
                                                        dlg.show(delete_meta.clone(), cx);
                                                    });
                                                }
                                            });
                                        }
                                    }),
                            );
                        }
                        menu
                    }),
                ),
            )
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .text_size(px(11.5))
                    .text_color(tokens::fg_faint())
                    .child(format!("{} 个模块", self.duang.modules.len())),
            )
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        // 未打开项目：空状态 + 打开项目入口（ui1 detail-empty）。
        if self.project_root.is_none() {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    Icon::new(IconName::FolderOpen)
                        .size(px(40.))
                        .text_color(tokens::fg_faint()),
                )
                .child(
                    div()
                        .text_size(px(16.))
                        .text_color(tokens::fg_muted())
                        .child("打开一个项目开始"),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(tokens::fg_faint())
                        .child("选择项目文件夹后，这里会显示 root 与子模块的意图（AGENTS.md）。"),
                )
                .child(
                    Button::new("empty-open-project")
                        .primary()
                        .compact()
                        .icon(Icon::new(IconName::FolderOpen))
                        .label("打开项目")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_project_dialog(cx);
                        })),
                )
                .into_any_element();
        }
        let Some(m) = self.selected_module() else {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_size(px(16.))
                        .text_color(tokens::fg_muted())
                        .child("在左侧选择一个模块"),
                )
                .into_any_element();
        };

        let kind_label = m.kind.label();
        let is_container = m.kind == ModuleKind::Container;
        let is_draft = self.is_draft(&m.id);
        let build_label = match m.build_state {
            BuildState::Fresh => ("已重建 ✓", tokens::accent()),
            BuildState::Outdated => ("待重建 ⚠", tokens::amber()),
            BuildState::Never => ("未重建", tokens::fg_faint()),
        };
        let id = m.id.clone();
        let spec = self
            .specs
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("# {}\n\n> 尚未编写意图，点击 Grill Me 让 AI 帮你补全。\n", m.display_name()));
        let mode = self.spec_mode;
        let dirty = self.spec_dirty;

        v_flex()
            .flex_1()
            .h_full()
            .min_w_0()
            .gap_3()
            .p_4()
            .child(
                // 标题 = name；id 徽章可点击复制。
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens::fg())
                            .child(m.display_name().to_string()),
                    )
                    .child(
                        Button::new("copy-id")
                            .ghost()
                            .compact()
                            .icon(Icon::new(IconName::Copy))
                            .label(format!("id: {id}"))
                            .tooltip("点击复制模块 id")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(id.clone()));
                            }),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded(px(6.))
                            .bg(tokens::muted())
                            .text_size(px(11.5))
                            .text_color(tokens::sky())
                            .child(kind_label),
                    )
                    .when(!is_container && !is_draft, |row| {
                        row.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(build_label.1)
                                .child(build_label.0),
                        )
                    })
                    .when(is_draft, |row| {
                        row.child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded(px(6.))
                                .bg(tokens::muted())
                                .text_size(px(11.5))
                                .text_color(tokens::violet())
                                .child("草稿 · 未落盘"),
                        )
                    })
                    .child(div().flex_1())
                    .when(dirty, |row| {
                        row.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(tokens::amber())
                                .child("未保存 ●"),
                        )
                    })
                    .when(mode == SpecMode::Edit, |row| {
                        row.child(
                            Button::new("save-spec")
                                .ghost()
                                .compact()
                                .icon(Icon::new(IconName::Save))
                                .label("保存 Ctrl+S")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_spec(window, cx);
                                })),
                        )
                    })
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("mode-preview")
                                    .compact()
                                    .when(mode == SpecMode::Preview, |b| b.primary())
                                    .when(mode != SpecMode::Preview, |b| b.ghost())
                                    .label("预览")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.spec_mode = SpecMode::Preview;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("mode-edit")
                                    .compact()
                                    .when(mode == SpecMode::Edit, |b| b.primary())
                                    .when(mode != SpecMode::Edit, |b| b.ghost())
                                    .label("编辑")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.enter_edit(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(tokens::fg_faint())
                    .child(if is_draft {
                        format!("{}/AGENTS.md（计划路径，Grill Me 确认后创建）", m.path)
                    } else {
                        format!("{}/AGENTS.md", m.path)
                    }),
            )
            .child(
                div()
                    .id("spec-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .rounded(px(9.))
                    .bg(tokens::surface())
                    .border_1()
                    .border_color(tokens::border())
                    .p_4()
                    .when(mode == SpecMode::Preview, |d| d.child(markdown(spec)))
                    .when(mode == SpecMode::Edit, |d| {
                        d.child(Textarea::new(&self.spec_editor).h_full().bordered(false))
                    }),
            )
            .child(
                h_flex()
                    .flex_none()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("grill-me")
                            .compact()
                            .icon(Icon::new(IconName::Sparkles))
                            .label("Grill Me · AI 追问完善意图")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let (Some(root), Some(m)) =
                                    (this.project_root.clone(), this.selected_module().cloned())
                                else {
                                    return;
                                };
                                // 草稿：id 为占位，父路径来自 path 层级，Grill 确认后落盘转正。
                                let new_parent_path = if this.is_draft(&m.id) {
                                    m.parent_path().map(str::to_string)
                                } else {
                                    None
                                };
                                let ctx = GrillContext {
                                    project_root: root,
                                    module_id: m.id.clone(),
                                    module_name: if new_parent_path.is_some() { None } else { m.name.clone() },
                                    module_path: m.path.clone(),
                                    kind: m.kind,
                                    current_spec: this.specs.get(&m.id).cloned().unwrap_or_default(),
                                    new_parent_path,
                                };
                                this.grill_drawer.update(cx, |drawer, cx| drawer.start(ctx, cx));
                            })),
                    )
                    .when(!is_container && !is_draft, |row| {
                        row.child(
                            Button::new("rebuild")
                                .compact()
                                .icon(Icon::new(IconName::Hammer))
                                .label("ReBuild · 按意图重建代码")
                                .on_click(cx.listener(|this, _, _, cx| this.open_rebuild(cx))),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 窗口标题随项目切换：打开前产品名，打开后「项目名 · 模块意图工作台」。
        let title = match &self.project_root {
            Some(root) => format!(
                "{} · 模块意图工作台",
                root.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "duang-agent".to_string())
            ),
            None => "duang-agent · 模块意图工作台".to_string(),
        };
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        // 键盘导航/展开折叠会改变 TreeState 的选中，这里同步到详情面板。
        let tree_selected = self
            .tree_state
            .read(cx)
            .selected_item()
            .map(|item| item.id.to_string());
        if tree_selected.is_some() && tree_selected != self.selected_id {
            self.selected_id = tree_selected;
        }
        let body: AnyElement = match self.view {
            ViewMode::Detail => self.render_detail(cx),
            ViewMode::Overview => self.overview.clone().into_any_element(),
        };
        v_flex()
            .key_context("Workbench")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &SaveSpec, window, cx| {
                if this.spec_mode == SpecMode::Edit {
                    this.save_spec(window, cx);
                }
            }))
            .size_full()
            .bg(tokens::bg())
            .text_color(tokens::fg())
            .child(self.render_topbar(cx))
            // 主体区域 relative：抽屉/弹窗的 absolute inset_0 以它为定位基准，
            // 不覆盖底部状态栏（否则 Grill 输入框会被状态栏盖住）。
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(h_flex().size_full().child(self.render_sidebar(cx)).child(body))
                    .child(self.settings_dialog.clone())
                    .child(self.grill_drawer.clone())
                    .child(self.rebuild_dialog.clone())
                    .child(self.delete_dialog.clone()),
            )
            .when_some(self.status_message.clone(), |d, msg| {
                d.child(
                    div()
                        .flex_none()
                        .px_3()
                        .py_1()
                        .bg(tokens::bg_deep())
                        .border_t_1()
                        .border_color(tokens::border())
                        .text_size(px(11.5))
                        .text_color(tokens::fg_muted())
                        .child(msg),
                )
            })
    }
}

/// 测试夹具（对照 ui1 demoProjectA）：验证 name/id 显示约定。
#[cfg(test)]
fn demo_duang() -> DuangFile {
    let mut f = DuangFile::default();
    let mut mk = |id: &str, name: Option<&str>, path: &str, kind: ModuleKind, state: BuildState| {
        f.modules.push(ModuleMeta {
            id: id.into(),
            name: name.map(Into::into),
            path: path.into(),
            kind,
            deps: vec![],
            build_state: state,
            last_build: None,
        });
    };
    mk("shop_demo", Some("商店演示（项目根）"), ".", ModuleKind::Root, BuildState::Fresh);
    mk("http_kit", Some("HTTP 客户端"), "http_kit", ModuleKind::Logic, BuildState::Fresh);
    mk("ui_shell", Some("界面外壳"), "ui_shell", ModuleKind::Ui, BuildState::Outdated);
    mk("login_page", Some("登录页"), "ui_shell/login_page", ModuleKind::Ui, BuildState::Never);
    mk("calc_page", None, "ui_shell/calc_page", ModuleKind::Ui, BuildState::Never);
    f
}

#[cfg(test)]
mod tests {
    // 显式导入：`use super::*` 会把 gpui_kit 的 `test` 宏带进来，遮蔽 Rust 的 #[test]。
    use super::{build_tree_items, demo_duang, matches_filter};
    use crate::data::ModuleMeta;

    fn modules() -> Vec<ModuleMeta> {
        demo_duang().modules
    }

    #[test]
    fn filter_matches_name_and_id() {
        let ms = modules();
        let http = ms.iter().find(|m| m.id == "http_kit").unwrap();
        assert!(matches_filter(http, "HTTP"));
        assert!(matches_filter(http, "http_kit"));
        assert!(matches_filter(http, "客户端"));
        assert!(!matches_filter(http, "登录"));
        // name 缺失的模块回退 id，仍可按 id 命中。
        let calc = ms.iter().find(|m| m.id == "calc_page").unwrap();
        assert!(matches_filter(calc, "calc"));
        assert!(matches_filter(calc, ""));
    }

    #[test]
    fn tree_labels_use_display_name() {
        let (roots, _) = build_tree_items(&modules(), "");
        assert_eq!(roots.len(), 1);
        let root = &roots[0];
        assert_eq!(root.label.as_ref(), "商店演示（项目根）");
        assert_eq!(root.id.as_ref(), "shop_demo");
        // 嵌套：ui_shell 下有两个子模块，calc_page 无 name → label 回退 id。
        let shell = root.children.iter().find(|c| c.id.as_ref() == "ui_shell").unwrap();
        assert_eq!(shell.children.len(), 2);
        let calc = shell.children.iter().find(|c| c.id.as_ref() == "calc_page").unwrap();
        assert_eq!(calc.label.as_ref(), "calc_page");
    }

    #[test]
    fn filter_keeps_ancestor_path_visible() {
        let (roots, _) = build_tree_items(&modules(), "登录");
        let root = &roots[0];
        let shell = root.children.iter().find(|c| c.id.as_ref() == "ui_shell").unwrap();
        assert_eq!(shell.children.len(), 1);
        assert_eq!(shell.children[0].id.as_ref(), "login_page");
        // 未命中的旁支被过滤。
        assert!(root.children.iter().all(|c| c.id.as_ref() != "http_kit"));
    }
}