#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod chrome;
mod click_keys;
mod document;
mod icons;
mod media;
mod media_store;
mod opener;
mod pane;
#[cfg(feature = "pictures")]
mod pictures;
mod quick_view;
mod scale;
mod scrollbar;
mod size_store;
mod terminal;
mod theme;
mod thumbs;
mod tools;
mod tooltip;
#[cfg(test)]
mod ui_tests;
mod update;
mod view_store;
mod window_place;
mod workspace;

use std::path::PathBuf;

use gpui_kit::*;

use crate::theme::{OrynTheme, TagStyles};
use crate::workspace::Workspace;
use oryn_core::settings::ThemeChoice;

fn start_dir(arg: Option<String>) -> PathBuf {
    arg.map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(workspace::home_dir)
}

pub(crate) fn install_globals(cx: &mut App, tray: usize, choice: ThemeChoice) {
    gpui_kit::init(cx);
    let system_dark = crate::theme::is_dark_appearance(cx.window_appearance());
    cx.set_global(OrynTheme::new(tray, choice, system_dark));
    cx.set_global(TagStyles(oryn_core::tools::tag_defs::TagDefs::load()));
    actions::bind_keys(cx);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let saved = oryn_core::settings::Settings::load();
    let saved_theme = saved.theme;
    let left = start_dir(args.next().or(saved.left));
    let right = start_dir(args.next().or(saved.right));
    let tray = std::env::var("ORYN_TRAY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| oryn_core::settings::Settings::load().tray);
    let bench = std::env::var_os("ORYN_BENCH").is_some();
    let terminal = std::env::var_os("ORYN_OPEN_TERMINAL").is_some();

    gpui_kit::application()
        .with_assets(icons::AppAssets)
        .run(move |cx| {
            install_globals(cx, tray, saved_theme);
            let options = window_place::window_options(&oryn_core::settings::Settings::load(), cx);
            let (handle, ws) = gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Workspace::new(left.clone(), right.clone(), window, cx))
            })
            .expect("open window");
            let _ = handle.update(cx, |_, window, cx| {
                if bench {
                    let pane = ws.read(cx).left();
                    pane.update(cx, |p, cx| p.start_bench(cx));
                }
                if terminal {
                    window.dispatch_action(Box::new(actions::ToggleTerminal), cx);
                }
            });
            #[cfg(feature = "pictures")]
            pictures::serve(handle, cx);
            cx.activate(true);
        });
}

#[cfg(test)]
mod tests {
    use super::start_dir;

    #[test]
    fn start_dir_uses_an_existing_folder_or_home() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        assert_eq!(start_dir(Some(dir.display().to_string())), dir);
        let missing = dir.join("missing").display().to_string();
        assert_eq!(start_dir(Some(missing)), crate::workspace::home_dir());
        assert_eq!(start_dir(None), crate::workspace::home_dir());
    }
}
