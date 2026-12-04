//! 概览画布的自动树布局（对照 ui1：root 在左，子模块逐层向右）。
//!
//! 纯逻辑，与渲染解耦：输入模块元数据，输出节点矩形与连线端点。
//! 嵌套关系由 path 层级决定；依赖箭头方向为 提供方 → 使用方
//! （deps 是使用方声明的上游，渲染时反向）。

use std::collections::HashMap;

use crate::data::ModuleMeta;

pub const NODE_W: f64 = 200.0;
pub const NODE_H: f64 = 64.0;
pub const GAP_X: f64 = 90.0;
pub const GAP_Y: f64 = 22.0;
pub const MARGIN: f64 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn center_right(&self) -> (f64, f64) {
        (self.x + self.w, self.y + self.h / 2.0)
    }
    pub fn center_left(&self) -> (f64, f64) {
        (self.x, self.y + self.h / 2.0)
    }
    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

/// 布局结果：id → 矩形；包含连线（父→子）；依赖连线（提供方→使用方）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    pub nodes: Vec<(String, Rect)>,
    /// (父 id, 子 id)
    pub struct_edges: Vec<(String, String)>,
    /// (提供方 id, 使用方 id)
    pub dep_edges: Vec<(String, String)>,
    pub world_w: f64,
    pub world_h: f64,
}

impl Layout {
    pub fn rect(&self, id: &str) -> Option<Rect> {
        self.nodes.iter().find(|(i, _)| i == id).map(|(_, r)| *r)
    }

    /// 命中测试：世界坐标 → 模块 id。
    pub fn hit(&self, wx: f64, wy: f64) -> Option<&str> {
        self.nodes
            .iter()
            .find(|(_, r)| r.contains(wx, wy))
            .map(|(i, _)| i.as_str())
    }
}

/// 计算布局。孤儿模块（父路径不在图中）挂到根层。
pub fn compute(modules: &[ModuleMeta]) -> Layout {
    let mut layout = Layout::default();
    if modules.is_empty() {
        return layout;
    }

    let by_path: HashMap<&str, usize> = modules
        .iter()
        .enumerate()
        .map(|(i, m)| (m.path.as_str(), i))
        .collect();
    let id_of = |i: usize| modules[i].id.clone();

    // 子表：父下标 → 子下标列表（按 id 排序保证稳定）。
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut roots: Vec<usize> = Vec::new();
    for (i, m) in modules.iter().enumerate() {
        match m.parent_path().and_then(|pp| by_path.get(pp).copied()) {
            Some(pi) => {
                children.entry(pi).or_default().push(i);
                layout.struct_edges.push((id_of(pi), id_of(i)));
            }
            None => roots.push(i),
        }
    }
    roots.sort_by(|&a, &b| modules[a].id.cmp(&modules[b].id));
    for kids in children.values_mut() {
        kids.sort_by(|&a, &b| modules[a].id.cmp(&modules[b].id));
    }

    // tidy 布局：叶子按序占行，父节点取子节点中点。
    let mut next_row = 0.0f64;
    let mut ys: HashMap<usize, f64> = HashMap::new();
    fn place(
        i: usize,
        depth: usize,
        children: &HashMap<usize, Vec<usize>>,
        next_row: &mut f64,
        ys: &mut HashMap<usize, f64>,
        layout: &mut Layout,
        id_of: &impl Fn(usize) -> String,
    ) {
        let kids = children.get(&i).cloned().unwrap_or_default();
        let y = if kids.is_empty() {
            let y = *next_row;
            *next_row += NODE_H + GAP_Y;
            y
        } else {
            for &k in &kids {
                place(k, depth + 1, children, next_row, ys, layout, id_of);
            }
            let first = ys[&kids[0]];
            let last = ys[&kids[kids.len() - 1]];
            (first + last) / 2.0
        };
        ys.insert(i, y);
        layout.nodes.push((
            id_of(i),
            Rect {
                x: MARGIN + depth as f64 * (NODE_W + GAP_X),
                y: MARGIN + y,
                w: NODE_W,
                h: NODE_H,
            },
        ));
    }
    for &r in &roots {
        place(r, 0, &children, &mut next_row, &mut ys, &mut layout, &id_of);
    }

    // 依赖边：deps 是使用方声明 → 箭头 提供方 → 使用方。
    let ids: HashMap<&str, ()> = modules.iter().map(|m| (m.id.as_str(), ())).collect();
    for m in modules {
        for dep in &m.deps {
            if ids.contains_key(dep.as_str()) && dep != &m.id {
                layout.dep_edges.push((dep.clone(), m.id.clone()));
            }
        }
    }

    layout.world_w = layout
        .nodes
        .iter()
        .map(|(_, r)| r.x + r.w)
        .fold(0.0, f64::max)
        + MARGIN;
    layout.world_h = layout
        .nodes
        .iter()
        .map(|(_, r)| r.y + r.h)
        .fold(0.0, f64::max)
        + MARGIN;
    layout
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{BuildState, ModuleKind};

    fn m(id: &str, path: &str, deps: &[&str]) -> ModuleMeta {
        ModuleMeta {
            id: id.into(),
            name: Some(format!("名称{id}")),
            path: path.into(),
            kind: ModuleKind::Logic,
            is_container: false,
            deps: deps.iter().map(|s| s.to_string()).collect(),
            build_state: BuildState::Never,
            last_build: None,
        }
    }

    #[test]
    fn root_left_children_right() {
        let ms = vec![
            m("root", ".", &[]),
            m("a", "a", &[]),
            m("b", "b", &[]),
            m("a1", "a/a1", &[]),
        ];
        let l = compute(&ms);
        let root = l.rect("root").unwrap();
        let a = l.rect("a").unwrap();
        let a1 = l.rect("a1").unwrap();
        assert!(root.x < a.x && a.x < a1.x, "逐层向右");
        // 父节点 y 在子节点范围内。
        assert!(a.y >= a1.y - 1.0 && a.y <= a1.y + NODE_H + GAP_Y);
        assert_eq!(l.struct_edges.len(), 3);
        assert!(l.world_w > a1.x + NODE_W);
    }

    #[test]
    fn siblings_do_not_overlap() {
        let ms = vec![m("root", ".", &[]), m("a", "a", &[]), m("b", "b", &[])];
        let l = compute(&ms);
        let a = l.rect("a").unwrap();
        let b = l.rect("b").unwrap();
        assert!((a.y - b.y).abs() >= NODE_H, "兄弟节点不重叠");
    }

    #[test]
    fn dep_edge_direction_provider_to_consumer() {
        // ui 模块声明依赖 logic → 箭头 logic → ui。
        let ms = vec![m("logic", "logic", &[]), m("ui", "ui", &["logic"])];
        let l = compute(&ms);
        assert_eq!(l.dep_edges, vec![("logic".to_string(), "ui".to_string())]);
    }

    #[test]
    fn dangling_and_self_deps_dropped() {
        let ms = vec![m("a", "a", &["ghost", "a"])];
        let l = compute(&ms);
        assert!(l.dep_edges.is_empty());
    }

    #[test]
    fn hit_test() {
        let ms = vec![m("a", "a", &[])];
        let l = compute(&ms);
        let r = l.rect("a").unwrap();
        assert_eq!(l.hit(r.x + 5.0, r.y + 5.0), Some("a"));
        assert_eq!(l.hit(r.x - 5.0, r.y), None);
    }

    #[test]
    fn empty_modules() {
        let l = compute(&[]);
        assert!(l.nodes.is_empty());
    }
}