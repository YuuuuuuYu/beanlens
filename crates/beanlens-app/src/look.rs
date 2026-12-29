//! 무엇이 무엇인지 알아보게 하는 그림과 색.
//!
//! 색은 두 가지 뜻으로만 쓴다. 그림의 색은 "무엇인가"(컨트롤러, 서비스, 쿼리…)이고,
//! 오른쪽 끝의 글자표와 왼쪽 선의 색은 "어떻게 바뀌었나"(추가, 변경, 삭제, 영향)이다.

use crate::nav::Mark;
use beanlens_core::index::EntryKind;
use beanlens_core::review::Status;
use beanlens_core::text::{self, Lang};
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _};
use gpui_kit::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Blue,
    Violet,
    Teal,
    Green,
    Orange,
    Red,
    Pink,
    Gray,
    /// 홀수 번째 깊이의 폴더
    Sand,
    /// 짝수 번째 깊이의 폴더
    Sky,
}

impl Tone {
    /// 글자로 써도 읽히는 진하기
    pub fn color(self, cx: &App) -> Hsla {
        let t = cx.theme();
        let (light, dark) = match self {
            Tone::Blue => (0x2563c9, 0x7fb2f8),
            Tone::Violet => (0x7447c0, 0xb99df2),
            Tone::Teal => (0x0a7a80, 0x5fc9cb),
            Tone::Green => (0x1d7a48, 0x72d09d),
            Tone::Orange => (0xb05a08, 0xeba75f),
            Tone::Red => (0xc23434, 0xf28d87),
            Tone::Pink => (0xb0367a, 0xee97c7),
            Tone::Sand => (0x8f6320, 0xd8b67c),
            Tone::Sky => (0x33689e, 0x8db9e4),
            Tone::Gray => return t.muted_foreground,
        };
        rgb(if t.is_dark() { dark } else { light }).into()
    }

    /// 글자표의 바탕
    pub fn soft(self, cx: &App) -> Hsla {
        self.color(cx).opacity(if cx.theme().is_dark() { 0.18 } else { 0.12 })
    }
}

pub fn icon(name: &str) -> Icon {
    Icon::default().path(format!("beanlens/{name}.svg"))
}

pub fn status_tone(s: Status) -> Tone {
    match s {
        Status::Added => Tone::Green,
        Status::Removed => Tone::Red,
        Status::Changed => Tone::Orange,
        Status::Affected => Tone::Blue,
    }
}

/// Swagger 화면에서 익숙한 색을 따른다.
pub fn method_tone(verb: &str) -> Tone {
    match verb {
        "GET" => Tone::Blue,
        "POST" => Tone::Green,
        "PUT" => Tone::Orange,
        "PATCH" => Tone::Teal,
        "DELETE" => Tone::Red,
        _ => Tone::Gray,
    }
}

pub fn mark(m: Mark) -> Option<(&'static str, Tone)> {
    Some(match m {
        Mark::None => return None,
        Mark::Entry(k) => match k {
            EntryKind::Http | EntryKind::Graphql => ("globe", Tone::Blue),
            EntryKind::Common => ("layers", Tone::Gray),
            EntryKind::Message => ("mail", Tone::Pink),
            EntryKind::Event => ("radio", Tone::Pink),
            EntryKind::Schedule => ("calendar-clock", Tone::Violet),
            EntryKind::Startup => ("power", Tone::Green),
        },
        Mark::Controller => ("globe", Tone::Blue),
        Mark::Service => ("cog", Tone::Violet),
        Mark::Repository => ("database", Tone::Teal),
        Mark::Component => ("box", Tone::Gray),
        Mark::Query => ("code", Tone::Teal),
        Mark::Table => ("table-2", Tone::Teal),
        Mark::Entity => ("box", Tone::Pink),
        Mark::Config => ("file-cog", Tone::Gray),
        Mark::Code => ("file-code", Tone::Gray),
        Mark::Warning => ("triangle-alert", Tone::Orange),
        Mark::Changed => ("git-compare", Tone::Orange),
        Mark::Affected => ("route", Tone::Blue),
        Mark::Unreached => ("link-2-off", Tone::Gray),
        Mark::Folder => ("folder", Tone::Orange),
        Mark::File => ("files", Tone::Gray),
        Mark::Commit => ("git-commit-horizontal", Tone::Blue),
        Mark::Merge => ("git-merge", Tone::Violet),
        Mark::Work => ("circle-dot", Tone::Orange),
        Mark::More => ("chevrons-up-down", Tone::Gray),
    })
}

/// 폴더의 깊이(0부터)를 번갈아 두 색으로 나타낸다. 어디까지가 한 폴더인지 눈으로 따라갈 수 있다.
/// 노랑과 파랑 계열이라 색을 구분하기 어려운 사람에게도 다르게 보인다.
pub fn depth(d: usize) -> Tone {
    if d.is_multiple_of(2) { Tone::Sand } else { Tone::Sky }
}

/// 파일 이름에서 고른 그림
pub fn file(name: &str) -> (&'static str, Tone) {
    let n = name.rsplit('/').next().unwrap_or(name);
    if matches!(n, "pom.xml") || n.contains(".gradle") || n.starts_with("gradle") || n.ends_with(".toml") {
        return ("hammer", Tone::Green);
    }
    match n.rsplit('.').next().unwrap_or("") {
        "java" if test_name(n) => ("flask-conical", Tone::Green),
        "kt" if test_name(n) => ("flask-conical", Tone::Green),
        "java" => ("coffee", Tone::Orange),
        "kt" | "kts" => ("file-code", Tone::Violet),
        "xml" => ("code", Tone::Teal),
        "sql" => ("database", Tone::Teal),
        "md" | "markdown" => ("file-text", Tone::Blue),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "svg" => ("image", Tone::Violet),
        "yml" | "yaml" | "properties" => ("file-cog", Tone::Pink),
        _ => ("file-text", Tone::Gray),
    }
}

fn test_name(n: &str) -> bool {
    let n = n.split('.').next().unwrap_or(n);
    n.ends_with("Test") || n.ends_with("Tests") || n.ends_with("IT")
}

/// 옅은 바탕의 짧은 글자표
pub fn chip(text: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    div()
        .flex_none()
        .px_1p5()
        .h(px(17.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .bg(tone.soft(cx))
        .text_color(tone.color(cx))
        .text_size(px(10.5))
        .font_semibold()
        .child(text.into())
}

pub fn status_chip(l: Lang, s: Status, cx: &App) -> Div {
    chip(text::status(l, s), status_tone(s), cx)
}

/// `GET`, `POST`. 폭을 맞춰 뒤의 주소가 한 줄로 선다.
pub fn verb(v: impl Into<SharedString>, cx: &App) -> Div {
    let v = v.into();
    let tone = method_tone(&v);
    chip(v, tone, cx).min_w(px(48.)).justify_center()
}

pub fn key(k: impl Into<SharedString>, cx: &App) -> Div {
    let t = cx.theme();
    div()
        .flex_none()
        .px_1p5()
        .h(px(18.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(t.border)
        .bg(t.muted)
        .text_size(px(11.))
        .text_color(t.muted_foreground)
        .child(k.into())
}
