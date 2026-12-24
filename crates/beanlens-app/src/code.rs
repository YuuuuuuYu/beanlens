//! 소스 한 파일의 편집 상태.

use beanlens_core::git::LineMark;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::diff::DiffState;
use gpui_kit::component::input::{EditorState, LineDecoration, LineDecorationProvider};
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

pub struct Code {
    pub path: String,
    pub editor: Entity<EditorState>,
    /// 읽었을 때의 내용. 저장 직전에 디스크와 견준다
    pub disk: String,
    pub dirty: bool,
    /// 고치는 사이에 다른 곳에서 파일이 바뀌었다
    pub conflict: bool,
    pub readonly: bool,
    pub removed: bool,
    pub marks: Rc<Marks>,
    pub diff: Option<Entity<DiffState>>,
    pub show_diff: bool,
    pub _watch: Subscription,
}

/// 바뀐 줄과 지금 보고 있는 단위의 배경, 중단점과 멈춘 줄
#[derive(Default)]
pub struct Marks {
    pub lines: RefCell<HashMap<u32, LineMark>>,
    pub unit: RefCell<Option<Range<u32>>>,
    /// 중단점을 걸 수 있는 파일인가
    pub source: Cell<bool>,
    /// 줄 → 걸렸거나 아직 실행 전이면 참. 실행 중인데 걸 곳을 찾지 못했으면 거짓
    pub breaks: RefCell<HashMap<u32, bool>>,
    /// 멈춘 줄. 부른 쪽 프레임을 보고 있으면 거짓
    pub here: RefCell<Option<(u32, bool)>>,
}

impl LineDecorationProvider for Marks {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let t = cx.theme();
        let lines = self.lines.borrow();
        let unit = self.unit.borrow();
        let breaks = self.breaks.borrow();
        let here = *self.here.borrow();
        rows.filter_map(|r| {
            let n = r as u32 + 1;
            let mark = lines.get(&n).map(|m| match m {
                LineMark::Added => t.success.opacity(0.14),
                LineMark::Changed => t.warning.opacity(0.16),
                LineMark::RemovedAbove => t.danger.opacity(0.10),
            });
            let unit = unit.as_ref().is_some_and(|u| u.contains(&n)).then(|| t.muted.opacity(0.55));
            let stopped = here.filter(|h| h.0 == n).map(|h| h.1);
            let background = stopped.map(|top| t.info.opacity(if top { 0.32 } else { 0.16 })).or(mark).or(unit);
            let icon = match (stopped, breaks.get(&n)) {
                (Some(true), b) => Some(("here", if b.is_some() { t.danger } else { t.info })),
                (_, Some(true)) => Some(("breakpoint", t.danger)),
                (_, Some(false)) => Some(("breakpoint-unbound", t.danger)),
                _ => None,
            };
            if background.is_none() && icon.is_none() {
                return None;
            }
            let mut d = LineDecoration::new(r);
            if let Some(c) = background {
                d = d.with_background(c);
            }
            if let Some((name, c)) = icon {
                d = d.with_gutter_icon(format!("beanlens/{name}.svg"), c);
            }
            Some(d)
        })
        .collect()
    }

    fn has_gutter_icons(&self) -> bool {
        self.source.get()
    }
}

pub fn language(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "yml" | "yaml" => "yaml",
        "xml" | "html" => "html",
        "json" => "json",
        _ => "text",
    }
}

pub enum Loaded {
    Text(String),
    /// UTF-8이 아니라서 고치면 원본이 깨진다. 보기만 한다
    Lossy(String),
    Unreadable,
}

/// 글이 아닌 파일이나 아주 큰 파일은 열지 않는다.
pub fn load(p: &Path) -> Loaded {
    match std::fs::metadata(p) {
        Ok(m) if m.is_file() && m.len() <= 4 * 1024 * 1024 => {}
        _ => return Loaded::Unreadable,
    }
    match std::fs::read(p) {
        Ok(b) if b.iter().take(8000).any(|c| *c == 0) => Loaded::Unreadable,
        Ok(b) => match String::from_utf8(b) {
            Ok(s) => Loaded::Text(s),
            Err(e) => Loaded::Lossy(String::from_utf8_lossy(e.as_bytes()).into_owned()),
        },
        Err(_) => Loaded::Unreadable,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Saved {
    Ok,
    /// 읽은 뒤에 다른 곳에서 바뀌었다. 쓰지 않았다
    Conflict,
    Failed(String),
}

/// `expected`와 디스크 내용이 같을 때만 쓴다.
pub fn save(p: &Path, expected: &str, text: &str) -> Saved {
    match std::fs::read(p) {
        Ok(b) if b != expected.as_bytes() => return Saved::Conflict,
        Err(_) => return Saved::Conflict,
        _ => {}
    }
    match std::fs::write(p, text) {
        Ok(()) => Saved::Ok,
        Err(e) => Saved::Failed(e.to_string()),
    }
}

/// 편집기는 `\n`만 쓴다. 원본이 `\r\n`이었으면 되돌려 저장한다.
pub fn restore_newlines(original: &str, text: &str) -> String {
    let crlf = original.matches("\r\n").count();
    let lf = original.matches('\n').count() - crlf;
    if crlf > lf { text.replace("\r\n", "\n").replace('\n', "\r\n") } else { text.to_string() }
}

#[cfg(test)]
mod tests {
    // `gpui_kit::test`가 기본 `#[test]`를 가리지 않게 필요한 것만 가져온다.
    use super::{Loaded, Saved, load, restore_newlines, save};

    #[test]
    fn never_overwrites_someone_elses_change() {
        let f = std::env::temp_dir().join(format!("beanlens-save-{}", std::process::id()));
        std::fs::write(&f, "a").unwrap();
        assert_eq!(save(&f, "a", "b"), Saved::Ok);
        std::fs::write(&f, "agent").unwrap();
        assert_eq!(save(&f, "b", "mine"), Saved::Conflict);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "agent");
        std::fs::remove_file(&f).unwrap();
        assert_eq!(save(&f, "agent", "x"), Saved::Conflict);
        assert!(!f.exists());
    }

    #[test]
    fn keeps_windows_newlines() {
        assert_eq!(restore_newlines("a\r\nb\r\n", "a\nc\n"), "a\r\nc\r\n");
        assert_eq!(restore_newlines("a\nb\n", "a\nc\n"), "a\nc\n");
    }

    #[test]
    fn refuses_binary_and_marks_legacy_encoding() {
        let f = std::env::temp_dir().join(format!("beanlens-load-{}", std::process::id()));
        std::fs::write(&f, [0u8, 1, 2]).unwrap();
        assert!(matches!(load(&f), Loaded::Unreadable));
        // EUC-KR "한글"
        std::fs::write(&f, [0xC7, 0xD1, 0xB1, 0xDB]).unwrap();
        assert!(matches!(load(&f), Loaded::Lossy(_)));
        std::fs::remove_file(&f).unwrap();
    }
}
