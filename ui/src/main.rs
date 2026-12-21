//! OmniDown — Rust GPUI 界面入口。
//!
//! 界面通过 stdio JSON Lines 协议驱动 `src/main/backend.js`（无界面 Node 引擎），
//! 原 Electron 渲染层保留在 `src/renderer/` 作为参考。

mod backend;
mod text_input;
mod theme;
mod view;

use gpui::{
    App, Bounds, KeyBinding, QuitMode, WindowBounds, WindowOptions, actions, point, prelude::*,
    px, size,
};
use gpui_platform::application;

actions!(omnidown, [Escape, PasteLink, Quit]);

#[cfg(target_os = "macos")]
fn install_menus(cx: &mut App) {
    use gpui::{Menu, MenuItem, OsAction, SystemMenuType};

    cx.set_menus([
        Menu::new("OmniDown").items([
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("退出 OmniDown", Quit),
        ]),
        Menu::new("编辑").items([
            MenuItem::os_action("剪切", gpui::NoAction, OsAction::Cut),
            MenuItem::os_action("复制", gpui::NoAction, OsAction::Copy),
            MenuItem::os_action("粘贴", gpui::NoAction, OsAction::Paste),
            MenuItem::separator(),
            MenuItem::os_action("全选", gpui::NoAction, OsAction::SelectAll),
        ]),
    ]);
}

#[cfg(target_os = "macos")]
fn paste_link_key() -> &'static str { "cmd-v" }
#[cfg(not(target_os = "macos"))]
fn paste_link_key() -> &'static str { "ctrl-v" }

#[cfg(target_os = "macos")]
fn quit_key() -> &'static str { "cmd-q" }
#[cfg(not(target_os = "macos"))]
fn quit_key() -> &'static str { "ctrl-q" }

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            // 全局绑定先注册，输入框绑定后注册：同一按键（如 cmd/ctrl-v）同深度时后注册者优先，
            // 保证输入框聚焦时走 TextInput 的粘贴而不是 PasteLink。
            #[allow(unused_mut)]
            let mut bindings = vec![
                KeyBinding::new("escape", Escape, None),
                KeyBinding::new(paste_link_key(), PasteLink, None),
                KeyBinding::new(quit_key(), Quit, None),
            ];
            #[cfg(not(target_os = "macos"))]
            bindings.push(KeyBinding::new("ctrl-q", Quit, None));
            cx.bind_keys(bindings);
            cx.bind_keys(text_input::key_bindings());

            cx.on_action(|_: &Quit, cx: &mut App| cx.quit());

            #[cfg(target_os = "macos")]
            install_menus(cx);

            let bounds = Bounds::centered(None, size(px(1120.0), px(740.0)), cx);
            let mut options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(880.0), px(580.0))),
                ..Default::default()
            };
            #[cfg(target_os = "macos")]
            {
                options.titlebar = Some(gpui::TitlebarOptions {
                    title: Some("OmniDown".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(16.0), px(18.0))),
                });
                options.app_owns_titlebar_drag = true;
            }
            #[cfg(not(target_os = "macos"))]
            {
                options.titlebar = None;
            }

            cx.open_window(options, |window, cx| {
                cx.new(|cx| view::OmniDownView::new(window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
