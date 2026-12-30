#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod assets;
mod code;
mod crash;
mod keys;
#[cfg(unix)]
mod launch;
mod look;
mod model;
mod nav;
mod panes;
mod settings;
mod terminal;
mod workspace;

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use std::path::PathBuf;
use workspace::Workspace;

const HELP: &str = "\
beanlens-app - review Spring code by API, service, repository and table

Usage: beanlens-app [project dir]

Without a directory, the current one is opened if it holds a Gradle or Maven project.
Language: BEANLENS_LANG=ko or en
";

/// Windows와 macOS는 실행 파일과 묶음에 든 아이콘을 쓴다.
#[cfg(target_os = "linux")]
fn window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    let png = include_bytes!("../../../packaging/icon/beanlens.png");
    Some(std::sync::Arc::new(image::load_from_memory(png).ok()?.into_rgba8()))
}

fn main() {
    // 스레드를 만들기 전에 환경을 고친다.
    #[cfg(unix)]
    launch::adopt_shell_env();
    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        Some("-h" | "--help") => return print!("{HELP}"),
        Some("-V" | "--version") => return println!("beanlens-app {}", env!("CARGO_PKG_VERSION")),
        _ => {}
    }
    let root = match arg.map(PathBuf::from) {
        Some(p) if p.is_dir() => Some(p),
        Some(p) => {
            eprintln!("beanlens-app: {}: not a directory", p.display());
            std::process::exit(2);
        }
        None => std::env::current_dir().ok().filter(|d| {
            ["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts", "pom.xml"]
                .iter()
                .any(|f| d.join(f).is_file())
        }),
    };
    crash::record();
    beanlens_core::git::keep_off_this_thread();
    application().with_assets(assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        workspace::bind_keys(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1440.), px(900.)), cx)),
            window_min_size: Some(size(px(760.), px(480.))),
            app_id: Some("beanlens".into()),
            #[cfg(target_os = "linux")]
            icon: window_icon(),
            ..TitleBar::window_options()
        };
        open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| Workspace::new(root, window, cx));
            let v = view.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                v.update(cx, |w, cx| w.may_close(window, cx)).unwrap_or(true)
            });
            view
        })
        .detach();
        cx.activate(true);
    });
}
