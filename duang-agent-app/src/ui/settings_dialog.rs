//! 设置弹窗（对照 ui1 dlg-settings）：
//! - codex-cli 模型连接信息：只读、API Key 脱敏（修改模型请用 cc-switch）；
//! - 全部 skills 列表：开关禁用，状态持久化到应用配置目录。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::data::settings::{self, AppSettings, ConnectionInfo, SkillInfo};
use crate::ui::theme::tokens;

pub struct SettingsDialog {
    pub connection: ConnectionInfo,
    pub skills: Vec<SkillInfo>,
    pub settings: AppSettings,
    pub open: bool,
    focus_handle: FocusHandle,
}

impl SettingsDialog {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            connection: settings::load_connection(),
            skills: settings::list_skills(),
            settings: settings::load_settings(),
            open: false,
            focus_handle: cx.focus_handle(),
        }
    }

    /// 打开时刷新本机数据（用户可能刚用 cc-switch 改过配置）。
    /// CLI 版本经 `codex --version` 后台探测（version.json 是更新缓存，不可信）。
    pub fn show(&mut self, cx: &mut Context<Self>) {
        self.connection = settings::load_connection();
        self.skills = settings::list_skills();
        self.settings = settings::load_settings();
        self.open = true;
        cx.spawn(async move |this, cx| {
            let version = cx
                .background_spawn(async { settings::detect_cli_version() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.connection.cli_version = version;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn toggle_skill(&mut self, id: &str, enabled: bool, cx: &mut Context<Self>) {
        self.settings.set_disabled(id, !enabled);
        if let Err(e) = settings::save_settings(&self.settings) {
            eprintln!("settings save failed: {e}");
        }
        // 同步到 codex（skills/config/write 持久化到 codex 配置）。
        // 失败不阻断本地状态：下次打开设置页可重试。
        let name = id.to_string();
        cx.spawn(async move |_this, _cx| {
            let Ok((client, _rx)) = crate::codex::CodexClient::spawn("codex", None) else {
                return;
            };
            if client.initialize().await.is_ok()
                && let Err(e) = client.set_skill_enabled(&name, enabled).await {
                    eprintln!("skills/config/write failed: {e}");
                }
            client.shutdown();
        })
        .detach();
        cx.notify();
    }

    fn render_connection(&self) -> impl IntoElement {
        let c = &self.connection;
        let rows: Vec<(&str, String)> = vec![
            ("CLI 版本", c.cli_version.clone().unwrap_or_else(|| "检测中…".into())),
            ("Provider", c.provider_name.clone().or_else(|| c.provider.clone()).unwrap_or_else(|| "默认".into())),
            ("模型", c.model.clone().unwrap_or_else(|| "未配置".into())),
            ("Base URL", c.base_url.clone().unwrap_or_else(|| "—".into())),
            ("Wire API", c.wire_api.clone().unwrap_or_else(|| "—".into())),
            ("API Key", c.api_key_digest.clone().unwrap_or_else(|| "无".into())),
            ("推理强度", c.reasoning_effort.clone().unwrap_or_else(|| "默认".into())),
        ];
        v_flex()
            .gap_1()
            .children(rows.into_iter().map(|(label, value)| {
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .w(px(80.))
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(tokens::fg_faint())
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(tokens::fg())
                            .child(value),
                    )
            }))
    }

    fn render_skills(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = v_flex().gap_1();
        if self.skills.is_empty() {
            list = list.child(
                div()
                    .text_size(px(12.))
                    .text_color(tokens::fg_faint())
                    .child("未在 ~/.codex/skills 发现 skill"),
            );
        }
        for skill in &self.skills {
            let enabled = !self.settings.is_disabled(&skill.id);
            let id = skill.id.clone();
            let mut row = h_flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded(px(6.))
                .bg(tokens::surface())
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .text_color(if enabled { tokens::fg() } else { tokens::fg_faint() })
                                        .child(skill.name.clone()),
                                )
                                .when(skill.system, |r| {
                                    r.child(
                                        div()
                                            .px_1()
                                            .rounded(px(4.))
                                            .bg(tokens::muted())
                                            .text_size(px(10.5))
                                            .text_color(tokens::fg_faint())
                                            .child("系统"),
                                    )
                                }),
                        )
                        .when(!skill.description.is_empty(), |col| {
                            col.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(tokens::fg_faint())
                                    .child(skill.description.clone()),
                            )
                        }),
                );
            // 系统 skill 不提供禁用开关（codex 内置，禁用无意义）。
            if !skill.system {
                row = row.child(
                    Switch::new(SharedString::from(format!("skill-switch-{id}")))
                        .checked(enabled)
                        .small()
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            this.toggle_skill(&id, *checked, cx);
                        })),
                );
            }
            list = list.child(row);
        }
        list
    }
}

impl Render for SettingsDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let skills_count = self.skills.len();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::black().opacity(0.55))
            .child(
                v_flex()
                    .track_focus(&self.focus_handle)
                    .w(px(560.))
                    .max_h(px(640.))
                    .rounded(px(14.))
                    .bg(tokens::card())
                    .border_1()
                    .border_color(tokens::border())
                    .p_4()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(Icon::new(IconName::Settings).size_4().text_color(tokens::fg_muted()))
                                    .child(
                                        div()
                                            .text_size(px(16.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(tokens::fg())
                                            .child("设置"),
                                    ),
                            )
                            .child(
                                Button::new("settings-close")
                                    .ghost()
                                    .compact()
                                    .icon(Icon::new(IconName::X))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open = false;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Icon::new(IconName::Plug).size_3p5().text_color(tokens::accent()))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens::fg())
                                    .child("codex-cli 模型连接（只读）"),
                            ),
                    )
                    .child(self.render_connection())
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(tokens::fg_faint())
                            .child("修改大模型配置请使用 cc-switch；本应用只读取 ~/.codex/config.toml。"),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Icon::new(IconName::Sparkles).size_3p5().text_color(tokens::violet()))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens::fg())
                                    .child(format!("Skills（{skills_count}）")),
                            ),
                    )
                    .child(
                        div()
                            .id("skills-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(self.render_skills(cx)),
                    )
                    .child(
                        h_flex()
                            .justify_end()
                            .child(
                                Button::new("settings-done")
                                    .primary()
                                    .compact()
                                    .icon(Icon::new(IconName::Check))
                                    .label("完成")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}