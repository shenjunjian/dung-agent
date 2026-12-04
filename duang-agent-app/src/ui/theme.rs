//! ui1 深色开发者工具设计 token（ui1/styles.css :root）移植为 gpui 主题。

use gpui_kit::{px, rgb};
use gpui_kit::component::{Theme, ThemeMode};

/// ui1 token 常量。组件主题之外的自绘区域（树行、徽章、画布）直接用这些颜色。
pub mod tokens {
    use gpui_kit::{Hsla, rgb};

    pub fn bg() -> Hsla { rgb(0x0F172A).into() }
    pub fn bg_deep() -> Hsla { rgb(0x0B1120).into() }
    pub fn surface() -> Hsla { rgb(0x16203A).into() }
    pub fn card() -> Hsla { rgb(0x1B2336).into() }
    pub fn muted() -> Hsla { rgb(0x272F42).into() }
    pub fn border() -> Hsla { rgb(0x2E3A52).into() }
    pub fn border_strong() -> Hsla { rgb(0x475569).into() }
    pub fn fg() -> Hsla { rgb(0xF8FAFC).into() }
    pub fn fg_muted() -> Hsla { rgb(0x94A3B8).into() }
    pub fn fg_faint() -> Hsla { rgb(0x64748B).into() }
    pub fn accent() -> Hsla { rgb(0x22C55E).into() }
    pub fn on_accent() -> Hsla { rgb(0x052E16).into() }
    pub fn violet() -> Hsla { rgb(0xA78BFA).into() }
    pub fn sky() -> Hsla { rgb(0x38BDF8).into() }
    pub fn amber() -> Hsla { rgb(0xFBBF24).into() }
    pub fn danger() -> Hsla { rgb(0xF87171).into() }
}

/// 把 ui1 token 应用到 gpui-component 全局主题（深色模式）。
pub fn apply(cx: &mut gpui_kit::App) {
    use tokens as t;
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.colors.background = t::bg();
        theme.colors.border = t::border();
        theme.colors.input = t::bg_deep();
        theme.colors.muted = t::surface();
        theme.colors.muted_foreground = t::fg_muted();
        theme.colors.accent = t::muted();
        theme.colors.accent_foreground = t::fg();
        theme.colors.primary = t::accent();
        theme.colors.primary_hover = rgb(0x34D873).into();
        theme.colors.primary_active = rgb(0x16A34A).into();
        theme.colors.primary_foreground = t::on_accent();
        theme.colors.secondary = t::muted();
        theme.colors.secondary_hover = rgb(0x303A52).into();
        theme.colors.secondary_foreground = t::fg();
        theme.colors.list = t::bg_deep();
        theme.colors.list_hover = t::surface();
        theme.colors.list_active = t::muted();
        theme.colors.list_active_border = t::sky();
        theme.colors.sidebar = t::bg_deep();
        theme.colors.sidebar_border = t::border();
        theme.colors.sidebar_foreground = t::fg();
        theme.colors.title_bar = t::bg_deep();
        theme.colors.title_bar_border = t::border();
        theme.colors.popover = t::card();
        theme.colors.popover_foreground = t::fg();
        theme.colors.danger = t::danger();
        theme.colors.success = t::accent();
        theme.colors.warning = t::amber();
        theme.colors.info = t::sky();
        theme.font_family = "IBM Plex Sans".into();
        theme.mono_font_family = "JetBrains Mono".into();
        theme.font_size = px(14.);
        theme.radius = px(9.);
        theme.radius_lg = px(14.);
    });
}