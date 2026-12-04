//! 概览视图（对照 ui1 view-overview）：自动树布局的组织架构图。
//! 实线 = 包含关系；绿色虚线箭头 = 依赖（提供方 → 使用方）。
//! 拖拽平移、滚轮缩放（指向光标）、±/适应画布、悬停高亮相关连线、
//! 点击节点回详情；viewport 持久化到 duang.json。

use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon};
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::*;

use crate::data::{store, ModuleKind, ModuleMeta, Viewport};
use crate::ui::overview_layout::{self, Layout};
use crate::ui::theme::tokens;

gpui_kit::actions!(overview, [ZoomIn, ZoomOut, Fit, PanLeft, PanRight, PanUp, PanDown]);

#[derive(Clone, Debug)]
pub enum OverviewEvent {
    /// 点击节点：回到该模块详情。
    OpenModule(String),
}

pub struct OverviewView {
    modules: Vec<ModuleMeta>,
    layout: Layout,
    viewport: Viewport,
    project_root: Option<PathBuf>,
    drag: Option<(Point<Pixels>, Viewport)>,
    hover: Option<String>,
    last_bounds: Option<Bounds<Pixels>>,
    focus_handle: FocusHandle,
}

impl EventEmitter<OverviewEvent> for OverviewView {}

impl OverviewView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.bind_keys([
            KeyBinding::new("=", ZoomIn, Some("Overview")),
            KeyBinding::new("+", ZoomIn, Some("Overview")),
            KeyBinding::new("-", ZoomOut, Some("Overview")),
            KeyBinding::new("0", Fit, Some("Overview")),
            KeyBinding::new("left", PanLeft, Some("Overview")),
            KeyBinding::new("right", PanRight, Some("Overview")),
            KeyBinding::new("up", PanUp, Some("Overview")),
            KeyBinding::new("down", PanDown, Some("Overview")),
        ]);
        Self {
            modules: Vec::new(),
            layout: Layout::default(),
            viewport: Viewport::default(),
            project_root: None,
            drag: None,
            hover: None,
            last_bounds: None,
            focus_handle: cx.focus_handle(),
        }
    }

    /// 数据变化（打开项目 / grill / rebuild 后）：重算布局，保留当前视口。
    pub fn set_data(&mut self, modules: Vec<ModuleMeta>, root: Option<PathBuf>, cx: &mut Context<Self>) {
        self.layout = overview_layout::compute(&modules);
        self.modules = modules;
        self.project_root = root;
        cx.notify();
    }

    pub fn load_viewport(&mut self, vp: Viewport) {
        self.viewport = vp;
    }

    fn persist_viewport(&self) {
        let Some(root) = &self.project_root else { return };
        if let Ok(Some(mut duang)) = store::load(root) {
            duang.viewport = self.viewport;
            let _ = store::save(root, &duang);
        }
    }

    fn zoom_at(&mut self, factor: f64, cursor: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let new_zoom = (self.viewport.zoom * factor).clamp(0.3, 2.5);
        if let (Some(p), Some(b)) = (cursor, self.last_bounds) {
            // 保持光标下的世界点不动。
            let mx = f64::from(p.x - b.origin.x);
            let my = f64::from(p.y - b.origin.y);
            let wx = (mx - self.viewport.x) / self.viewport.zoom;
            let wy = (my - self.viewport.y) / self.viewport.zoom;
            self.viewport.x = mx - wx * new_zoom;
            self.viewport.y = my - wy * new_zoom;
        }
        self.viewport.zoom = new_zoom;
        self.persist_viewport();
        cx.notify();
    }

    fn fit(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.last_bounds else { return };
        let (cw, ch) = (f64::from(b.size.width), f64::from(b.size.height));
        if self.layout.world_w <= 0.0 || self.layout.world_h <= 0.0 {
            return;
        }
        let zoom = (cw / self.layout.world_w).min(ch / self.layout.world_h).clamp(0.3, 2.5) * 0.95;
        self.viewport.zoom = zoom;
        self.viewport.x = (cw - self.layout.world_w * zoom) / 2.0;
        self.viewport.y = (ch - self.layout.world_h * zoom) / 2.0;
        self.persist_viewport();
        cx.notify();
    }

    fn pan(&mut self, dx: f64, dy: f64, cx: &mut Context<Self>) {
        self.viewport.x += dx;
        self.viewport.y += dy;
        self.persist_viewport();
        cx.notify();
    }

    fn kind_color(kind: ModuleKind) -> Hsla {
        match kind {
            ModuleKind::Root => tokens::sky(),
            ModuleKind::Logic => tokens::accent(),
            ModuleKind::Ui => tokens::violet(),
            ModuleKind::Container => tokens::fg_muted(),
        }
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(tokens::border())
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens::fg_muted())
                    .child("模块组织架构"),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(legend_dot(tokens::sky(), "根模块"))
                    .child(legend_dot(tokens::accent(), "逻辑模块"))
                    .child(legend_dot(tokens::violet(), "UI 模块"))
                    .child(legend_dot(tokens::fg_muted(), "容器模块"))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(tokens::fg_faint())
                            .child("─ 包含　┄▶ 依赖（提供方 → 使用方）"),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(tokens::fg_faint())
                    .child(format!("{} 模块 · {} 依赖", self.modules.len(), self.layout.dep_edges.len())),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        Button::new("ov-zoom-out").ghost().compact().icon(Icon::new(IconName::Minus))
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_at(1.0 / 1.2, None, cx))),
                    )
                    .child(
                        div()
                            .w(px(44.))
                            .text_size(px(11.5))
                            .text_color(tokens::fg_muted())
                            .child(format!("{}%", (self.viewport.zoom * 100.0).round() as i64)),
                    )
                    .child(
                        Button::new("ov-zoom-in").ghost().compact().icon(Icon::new(IconName::Plus))
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_at(1.2, None, cx))),
                    )
                    .child(
                        Button::new("ov-fit").ghost().compact().icon(Icon::new(IconName::Maximize))
                            .tooltip("适应画布（0）")
                            .on_click(cx.listener(|this, _, _, cx| this.fit(cx))),
                    ),
            )
    }
}

fn legend_dot(color: Hsla, label: &str) -> impl IntoElement {
    h_flex()
        .gap_1()
        .items_center()
        .child(div().size(px(8.)).rounded(px(4.)).bg(color))
        .child(div().text_size(px(11.)).text_color(tokens::fg_faint()).child(label.to_string()))
}

impl Render for OverviewView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom = self.viewport.zoom;
        let vp = self.viewport;
        let layout = self.layout.clone();
        let hover = self.hover.clone();
        let modules = self.modules.clone();
        let weak = cx.weak_entity();
        // canvas 闭包会 move layout/hover；节点层用克隆。
        let node_layout = layout.clone();
        let node_hover = hover.clone();

        // 连线层：canvas 绘制（窗口坐标）。
        let edges_layer = canvas(
            move |bounds, _window, cx| {
                let _ = weak.update(cx, |this, _| this.last_bounds = Some(bounds));
            },
            move |bounds, (), window, _cx| {
                let to_screen = |wx: f64, wy: f64| -> Point<Pixels> {
                    point(
                        bounds.origin.x + px((wx * zoom + vp.x) as f32),
                        bounds.origin.y + px((wy * zoom + vp.y) as f32),
                    )
                };
                let dimmed = |from: &str, to: &str| -> bool {
                    match &hover {
                        Some(h) => h != from && h != to,
                        None => false,
                    }
                };
                // 包含实线。
                for (from, to) in &layout.struct_edges {
                    let (Some(a), Some(b)) = (layout.rect(from), layout.rect(to)) else { continue };
                    let (x1, y1) = a.center_right();
                    let (x2, y2) = b.center_left();
                    let p1 = to_screen(x1, y1);
                    let p2 = to_screen(x2, y2);
                    let mut pb = PathBuilder::stroke(px(if dimmed(from, to) { 1.0 } else { 1.5 }));
                    pb.move_to(p1);
                    let mid_x = (p1.x + p2.x) / 2.0;
                    pb.curve_to(p2, point(mid_x, p1.y));
                    if let Ok(path) = pb.build() {
                        let mut color = tokens::border_strong();
                        if dimmed(from, to) {
                            color.a *= 0.3;
                        }
                        window.paint_path(path, color);
                    }
                }
                // 依赖绿色虚线 + 箭头（提供方 → 使用方）。
                for (from, to) in &layout.dep_edges {
                    let (Some(a), Some(b)) = (layout.rect(from), layout.rect(to)) else { continue };
                    let (x1, y1) = a.center_right();
                    let (x2, y2) = b.center_left();
                    let p1 = to_screen(x1, y1);
                    let p2 = to_screen(x2, y2);
                    let dim = dimmed(from, to);
                    let mut pb = PathBuilder::stroke(px(if dim { 1.0 } else { 1.8 }))
                        .dash_array(&[px(6.0), px(4.0)]);
                    pb.move_to(p1);
                    let mid_x = (p1.x + p2.x) / 2.0;
                    pb.curve_to(p2, point(mid_x, p1.y));
                    if let Ok(path) = pb.build() {
                        let mut color = tokens::accent();
                        if dim {
                            color.a *= 0.25;
                        }
                        window.paint_path(path, color);
                    }
                    // 箭头三角（指向使用方节点左缘）。
                    let s = 7.0 * zoom as f32;
                    let mut arrow = PathBuilder::fill();
                    arrow.move_to(p2);
                    arrow.line_to(point(p2.x - px(s), p2.y - px(s * 0.55)));
                    arrow.line_to(point(p2.x - px(s), p2.y + px(s * 0.55)));
                    arrow.close();
                    if let Ok(path) = arrow.build() {
                        let mut color = tokens::accent();
                        if dim {
                            color.a *= 0.25;
                        }
                        window.paint_path(path, color);
                    }
                }
            },
        )
        .absolute()
        .inset_0();

        // 节点层：绝对定位 div（文本/点击复用 gpui 布局），显示 name。
        let mut nodes = div().absolute().inset_0();
        for (id, rect) in &node_layout.nodes {
            let meta = modules.iter().find(|m| &m.id == id);
            let name = meta.map(|m| m.display_name().to_string()).unwrap_or_else(|| id.clone());
            let kind = meta.map(|m| m.kind).unwrap_or(ModuleKind::Logic);
            let color = Self::kind_color(kind);
            let sx = (rect.x * zoom + vp.x) as f32;
            let sy = (rect.y * zoom + vp.y) as f32;
            let w = (rect.w * zoom) as f32;
            let h = (rect.h * zoom) as f32;
            let is_hover = node_hover.as_deref() == Some(id.as_str());
            let click_id = id.clone();
            let hover_id = id.clone();
            nodes = nodes.child(
                div()
                    .id(SharedString::from(format!("ov-node-{id}")))
                    .absolute()
                    .left(px(sx))
                    .top(px(sy))
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(9.0 * zoom as f32))
                    .bg(if is_hover { tokens::muted() } else { tokens::card() })
                    .border_1()
                    .border_color(if is_hover { color } else { tokens::border() })
                    .px(px(10.0 * zoom as f32))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(2.0 * zoom as f32))
                    .cursor_pointer()
                    .child(
                        h_flex()
                            .gap(px(5.0 * zoom as f32))
                            .items_center()
                            .child(div().size(px(7.0 * zoom as f32)).rounded(px(3.5 * zoom as f32)).bg(color))
                            .child(
                                div()
                                    .text_size(px(12.5 * zoom as f32))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens::fg())
                                    .child(name),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.0 * zoom as f32))
                            .text_color(tokens::fg_faint())
                            .child(id.clone()),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.hover = if *hovered { Some(hover_id.clone()) } else { None };
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.emit(OverviewEvent::OpenModule(click_id.clone()));
                        let _ = this;
                    })),
            );
        }

        v_flex()
            .key_context("Overview")
            .track_focus(&self.focus_handle)
            .size_full()
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_at(1.2, None, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_at(1.0 / 1.2, None, cx)))
            .on_action(cx.listener(|this, _: &Fit, _, cx| this.fit(cx)))
            .on_action(cx.listener(|this, _: &PanLeft, _, cx| this.pan(60.0, 0.0, cx)))
            .on_action(cx.listener(|this, _: &PanRight, _, cx| this.pan(-60.0, 0.0, cx)))
            .on_action(cx.listener(|this, _: &PanUp, _, cx| this.pan(0.0, 60.0, cx)))
            .on_action(cx.listener(|this, _: &PanDown, _, cx| this.pan(0.0, -60.0, cx)))
            .child(self.render_toolbar(cx))
            .child(
                div()
                    .id("overview-canvas")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .bg(tokens::bg())
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                        this.drag = Some((ev.position, this.viewport));
                        cx.notify();
                    }))
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                        if let Some((start, vp0)) = this.drag
                            && ev.dragging() {
                                this.viewport.x = vp0.x + f64::from(ev.position.x - start.x);
                                this.viewport.y = vp0.y + f64::from(ev.position.y - start.y);
                                cx.notify();
                            }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        if this.drag.take().is_some() {
                            this.persist_viewport();
                            cx.notify();
                        }
                    }))
                    .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                        let dy = match ev.delta {
                            ScrollDelta::Pixels(p) => f64::from(p.y),
                            ScrollDelta::Lines(l) => f64::from(l.y) * 24.0,
                        };
                        if dy.abs() < 0.01 {
                            return;
                        }
                        let factor = (dy * 0.002).exp();
                        this.zoom_at(factor, Some(ev.position), cx);
                    }))
                    .child(edges_layer)
                    .child(nodes)
                    .child(
                        div()
                            .absolute()
                            .bottom(px(8.))
                            .left(px(12.))
                            .text_size(px(11.))
                            .text_color(tokens::fg_faint())
                            .child("拖拽平移 · 滚轮缩放 · 点击节点查看详情"),
                    ),
            )
    }
}