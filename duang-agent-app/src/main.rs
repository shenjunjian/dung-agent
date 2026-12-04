//! duang-agent-app：意图先行的模块工作台（Rust + gpui）。

// Windows 下以 GUI 子系统启动，避免附带一个控制台窗口。
#![cfg_attr(windows, windows_subsystem = "windows")]

use duang_agent_app::ui;
use gpui_kit::*;
use ui::workbench::Workbench;

fn main() {
    gpui_kit::application()
        // AllAssets：完整图标目录。默认 Assets 只内嵌组件自用图标子集，
        // 应用用到的 X / Plug / Sparkles / Send 等不在其中，会渲染成空白。
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            ui::theme::apply(cx);
            gpui_kit::open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("duang-agent · 模块意图工作台".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(1280.), px(800.)),
                        cx,
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| Workbench::new(window, cx)),
            )
            .expect("failed to open window");
        });
}