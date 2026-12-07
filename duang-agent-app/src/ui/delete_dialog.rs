//! 删除模块确认弹窗：先警告（文件夹路径 + 不可恢复），确认后才真正删除。
//!
//! 弹窗只负责警告与确认；实际删除（文件夹 + duang.json）由工作台执行，
//! 通过 DeleteConfirmed 事件传递模块 id。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::Icon;
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::*;

use crate::data::ModuleMeta;
use crate::ui::theme::tokens;

/// 用户确认删除：携带模块 id，工作台订阅后执行删除。
#[derive(Clone)]
pub struct DeleteConfirmed(pub String);

pub struct DeleteDialog {
    pub open: bool,
    module: Option<ModuleMeta>,
    focus_handle: FocusHandle,
}

impl EventEmitter<DeleteConfirmed> for DeleteDialog {}

impl DeleteDialog {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            open: false,
            module: None,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn show(&mut self, module: ModuleMeta, cx: &mut Context<Self>) {
        self.open = true;
        self.module = Some(module);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.module = None;
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = &self.module {
            cx.emit(DeleteConfirmed(m.id.clone()));
        }
        self.close(cx);
    }
}

impl Render for DeleteDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let Some(m) = self.module.clone() else {
            return div().into_any_element();
        };

        div()
            .absolute()
            .inset_0()
            // 遮罩必须 occlude，否则点击穿透到下层工作台（见 grill_drawer 注释）。
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::black().opacity(0.55))
            .child(
                v_flex()
                    .track_focus(&self.focus_handle)
                    .w(px(480.))
                    .rounded(px(14.))
                    .bg(tokens::card())
                    .border_1()
                    .border_color(tokens::border())
                    .p_4()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::TriangleAlert)
                                    .size_4()
                                    .text_color(tokens::danger()),
                            )
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens::fg())
                                    .child("删除模块"),
                            )
                            .child(div().flex_1())
                            .child(
                                Button::new("delete-close")
                                    .ghost()
                                    .compact()
                                    .icon(Icon::new(IconName::X))
                                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .px_3()
                            .py_2()
                            .rounded(px(6.))
                            .bg(tokens::surface())
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(div().w(px(64.)).text_size(px(12.)).text_color(tokens::fg_faint()).child("模块"))
                                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(tokens::fg()).child(m.display_name().to_string())),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(div().w(px(64.)).text_size(px(12.)).text_color(tokens::fg_faint()).child("文件夹"))
                                    .child(div().text_size(px(12.5)).text_color(tokens::fg_muted()).child(format!("{}/", m.path))),
                            ),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(6.))
                            .bg(tokens::surface())
                            .text_size(px(12.))
                            .text_color(tokens::danger())
                            .child("⚠ 将删除该模块文件夹及其全部内容（意图、代码、资源），并更新 duang.json。此操作不可恢复。"),
                    )
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("delete-cancel")
                                    .ghost()
                                    .compact()
                                    .label("取消")
                                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                            )
                            .child(
                                Button::new("delete-confirm")
                                    .danger()
                                    .compact()
                                    .icon(Icon::new(IconName::Trash))
                                    .label("确认删除")
                                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                            ),
                    ),
            )
            .into_any_element()
    }
}