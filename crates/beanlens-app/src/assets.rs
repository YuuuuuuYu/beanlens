//! 부품이 주는 아이콘에 디버깅 아이콘을 더한다.

use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub struct Assets;

macro_rules! own {
    ($($n:literal),*) => {
        &[$((concat!("beanlens/", $n, ".svg"), include_bytes!(concat!("../assets/", $n, ".svg")).as_slice())),*]
    };
}

const OWN: &[(&str, &[u8])] =
    own!["breakpoint", "breakpoint-unbound", "here", "resume", "step-over", "step-into", "step-out", "debug"];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match OWN.iter().find(|(n, _)| *n == path) {
            Some((_, b)) => Ok(Some(Cow::Borrowed(b))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}
