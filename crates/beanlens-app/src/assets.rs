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
    "arrow-right",
    "bot",
    "box",
    "breakpoint",
    "breakpoint-unbound",
    "calendar-clock",
    "check",
    "chevrons-down-up",
    "chevrons-up-down",
    "circle-dot",
    "code",
    "coffee",
    "cog",
    "columns-2",
    "copy",
    "crosshair",
    "database",
    "debug",
    "ellipsis",
    "external-link",
    "file-code",
    "file-cog",
    "file-text",
    "files",
    "flask-conical",
    "folder",
    "folder-open",
    "git-branch",
    "git-compare",
    "globe",
    "hammer",
    "here",
    "info",
    "layers",
    "link-2-off",
    "list-tree",
    "mail",
    "package",
    "panel-left",
    "play",
    "plug",
    "power",
    "radio",
    "resume",
    "rotate-cw",
    "route",
    "search",
    "send",
    "sparkles",
    "square",
    "step-into",
    "step-out",
    "step-over",
    "table-2",
    "terminal",
    "triangle-alert",
    "undo-2",
    "wand-sparkles",
    "workflow",
    "zap"
];

/// 색이 있는 로고
pub const LOGO: &str = "beanlens/app-icon.svg";

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == LOGO {
            return Ok(Some(Cow::Borrowed(include_bytes!("../../../packaging/icon/beanlens.svg"))));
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
