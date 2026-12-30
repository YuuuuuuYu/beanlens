//! 부품이 주는 아이콘에 이 프로그램이 쓰는 것을 더한다. 대부분은 Lucide(ISC)의 것이다.

use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub struct Assets;

macro_rules! own {
    ($($n:literal),*) => {
        &[$((concat!("beanlens/", $n, ".svg"), include_bytes!(concat!("../assets/", $n, ".svg")).as_slice())),*]
    };
}

const OWN: &[(&str, &[u8])] = own![
    "archive",
    "archive-restore",
    "arrow-down-to-line",
    "arrow-right",
    "arrow-up-from-line",
    "bot",
    "box",
    "breakpoint",
    "breakpoint-unbound",
    "calendar-clock",
    "check",
    "cherry",
    "chevrons-down",
    "chevrons-down-up",
    "chevrons-up-down",
    "circle-dot",
    "clipboard-paste",
    "code",
    "coffee",
    "cog",
    "columns-2",
    "copy",
    "copy-check",
    "crosshair",
    "database",
    "debug",
    "download",
    "ellipsis",
    "eraser",
    "external-link",
    "eye",
    "file-code",
    "file-cog",
    "file-text",
    "files",
    "flask-conical",
    "folder",
    "folder-open",
    "folder-tree",
    "git-branch",
    "git-branch-plus",
    "git-commit-horizontal",
    "git-compare",
    "git-merge",
    "globe",
    "grip-vertical",
    "hammer",
    "here",
    "history",
    "image",
    "image-off",
    "import",
    "info",
    "key-round",
    "languages",
    "layers",
    "link-2-off",
    "list-filter",
    "list-tree",
    "mail",
    "maximize",
    "package",
    "layout-panel-left",
    "panel-bottom",
    "panel-left",
    "panel-right",
    "panel-top",
    "play",
    "plug",
    "plus",
    "power",
    "radio",
    "refresh-cw",
    "resume",
    "rotate-cw",
    "route",
    "rows-2",
    "search",
    "send",
    "server",
    "sparkles",
    "square",
    "step-into",
    "step-out",
    "step-over",
    "table-2",
    "terminal",
    "triangle-alert",
    "undo-2",
    "user",
    "wand-sparkles",
    "workflow",
    "x",
    "zap",
    "zoom-in",
    "zoom-out"
];

/// 색이 있는 로고. 그림은 적힌 크기로 그려 메모리에 두므로, 쓰는 크기만큼만 작게 연다.
pub const LOGO: &str = "beanlens/logo-24.svg";
pub const LOGO_LARGE: &str = "beanlens/logo-96.svg";

fn logo(size: u32) -> Cow<'static, [u8]> {
    let s = include_str!("../../../packaging/icon/beanlens.svg");
    Cow::Owned(s.replacen("<svg ", &format!("<svg width=\"{size}\" height=\"{size}\" "), 1).into_bytes())
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path {
            LOGO => return Ok(Some(logo(24))),
            LOGO_LARGE => return Ok(Some(logo(96))),
            _ => {}
        }
        match OWN.iter().find(|(n, _)| *n == path) {
            Some((_, b)) => Ok(Some(Cow::Borrowed(b))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}
