//! 작업 하나의 터미널 화면.

use crate::keys;
use crate::look::icon;
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point as Cell, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::term::{Config, Term, TermMode, point_to_viewport, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb};
use beanlens_core::charset::{self, Charset, Stream, UTF_8};
use beanlens_core::text::Lang;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, h_flex};
use gpui_kit::*;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const HISTORY: usize = 5000;
const FONT: Pixels = px(13.);
const LINE: f32 = 1.35;
const PAD: Pixels = px(8.);

actions!(terminal, [CopyText, PasteText, FindText, ClearText]);

pub fn bind_keys(cx: &mut App) {
    let at = Some("Terminal");
    macro_rules! key {
        ($k:literal) => {
            if cfg!(target_os = "macos") { concat!("cmd-", $k) } else { concat!("ctrl-shift-", $k) }
        };
    }
    cx.bind_keys([
        KeyBinding::new(key!("c"), CopyText, at),
        KeyBinding::new(key!("v"), PasteText, at),
        KeyBinding::new(key!("f"), FindText, at),
        KeyBinding::new(key!("k"), ClearText, at),
    ]);
}

/// 터미널이 되돌려 보내는 응답(커서 위치 질의 등)을 모은다.
#[derive(Clone, Default)]
struct Replies(Arc<Mutex<Vec<u8>>>);

impl EventListener for Replies {
    fn send_event(&self, e: Event) {
        // 클립보드 읽기·쓰기 요청은 실행한 프로그램이 몰래 쓸 수 있어 받지 않는다.
        if let Event::PtyWrite(s) = e {
            self.0.lock().unwrap().extend(s.bytes());
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Size2 {
    rows: usize,
    cols: usize,
}

impl Dimensions for Size2 {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

pub enum TerminalEvent {
    Input(Vec<u8>),
    Resize { rows: u16, cols: u16 },
    Cleared,
}

/// 출력에서 찾기
struct Find {
    input: Entity<InputState>,
    /// 찾고 있는 글
    text: SharedString,
    regex: Option<RegexSearch>,
    /// 지금 보는 것이 몇 번째인지와 모두 몇 개인지
    at: Option<(usize, usize)>,
    _sub: Subscription,
}

pub struct Terminal {
    term: Term<Replies>,
    parser: Processor,
    replies: Replies,
    size: Size2,
    focus: FocusHandle,
    /// 입력기가 조합 중인 글자
    composing: String,
    /// 마지막으로 그린 위치. 마우스와 입력기 창의 자리를 계산할 때 쓴다
    origin: Point<Pixels>,
    cell: Size<Pixels>,
    selecting: bool,
    scroll_rest: f32,
    pub lang: Lang,
    /// 방금 복사했다는 표시. 잠시 뒤에 사라진다
    copied: Option<Task<()>>,
    stream: Stream,
    /// 친 글을 보낼 인코딩
    speaks: Charset,
    find: Option<Find>,
}

impl EventEmitter<TerminalEvent> for Terminal {}

impl Focusable for Terminal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub const START: (u16, u16) = (24, 80);

impl Terminal {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let size = Size2 { rows: START.0 as usize, cols: START.1 as usize };
        let replies = Replies::default();
        let config = Config { scrolling_history: HISTORY, ..Default::default() };
        Self {
            term: Term::new(config, &size, replies.clone()),
            parser: Processor::new(),
            replies,
            size,
            focus: cx.focus_handle(),
            composing: String::new(),
            origin: Point::default(),
            cell: size_of_cell_guess(),
            selecting: false,
            scroll_rest: 0.,
            lang: Lang::En,
            copied: None,
            stream: Stream::new(None, None),
            speaks: UTF_8,
            find: None,
        }
    }

    /// 앞으로 나올 출력을 읽을 인코딩. 이미 나온 글은 그대로다.
    pub fn set_charset(&mut self, chosen: Option<Charset>, project: Option<Charset>) {
        // Windows에서는 콘솔이 코드 페이지대로 읽어 늘 UTF-8로 준다.
        let chosen = if cfg!(windows) { Some(UTF_8) } else { chosen };
        self.stream = Stream::new(chosen, project);
        self.speaks = chosen.unwrap_or(UTF_8);
    }

    pub fn output(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        let text = self.stream.read(bytes);
        self.parser.advance(&mut self.term, &text);
        let r = std::mem::take(&mut *self.replies.0.lock().unwrap());
        if !r.is_empty() {
            cx.emit(TerminalEvent::Input(r));
        }
        cx.notify();
    }

    fn input(&mut self, b: Vec<u8>, cx: &mut Context<Self>) {
        if b.is_empty() {
            return;
        }
        self.term.selection = None;
        self.term.scroll_display(Scroll::Bottom);
        let old = (self.speaks != UTF_8).then(|| std::str::from_utf8(&b).ok()).flatten();
        let b = old.and_then(|t| charset::encode(t, self.speaks)).unwrap_or(b);
        cx.emit(TerminalEvent::Input(b));
        cx.notify();
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
            self.insert(&t, cx);
        }
    }

    /// 붙여 넣은 것처럼 보낸다.
    pub fn insert(&mut self, t: &str, cx: &mut Context<Self>) {
        let t = t.replace("\r\n", "\r").replace('\n', "\r");
        let b = if self.term.mode().contains(TermMode::BRACKETED_PASTE) {
            // 붙여 넣은 글 안의 끝 표시로 묶음을 빠져나가지 못하게 한다.
            format!("\x1b[200~{}\x1b[201~", t.replace('\x1b', "")).into_bytes()
        } else {
            t.into_bytes()
        };
        self.input(b, cx);
    }

    pub fn selected(&self) -> Option<String> {
        self.term.selection_to_string().filter(|s| !s.is_empty())
    }

    fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        let text = self.selected();
        self.copy_text(text, cx)
    }

    pub fn copy_all(&mut self, cx: &mut Context<Self>) {
        let text = self.all_text().trim_matches('\n').to_string();
        self.copy_text(Some(text).filter(|t| !t.is_empty()), cx);
    }

    fn copy_text(&mut self, text: Option<String>, cx: &mut Context<Self>) -> bool {
        match text {
            Some(s) => {
                cx.write_to_clipboard(ClipboardItem::new_string(s));
                self.copied = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(1500)).await;
                    let _ = this.update(cx, |t, cx| {
                        t.copied = None;
                        cx.notify();
                    });
                }));
                cx.notify();
                true
            }
            None => false,
        }
    }

    /// 전체 화면 프로그램(vim, less)이 떠 있는가. 그 화면은 프로그램의 것이다
    pub fn is_full_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    pub fn is_empty(&self) -> bool {
        self.term.grid().history_size() == 0 && self.all_text().trim().is_empty()
    }

    pub fn is_at_bottom(&self) -> bool {
        self.term.grid().display_offset() == 0
    }

    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.term.scroll_display(Scroll::Bottom);
        cx.notify();
    }

    /// 지나간 출력까지 모두 지운다. 커서가 있는 줄은 프롬프트나 치던 글이므로 맨 위로 옮겨 남긴다.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.is_full_screen() {
            return;
        }
        let cursor = self.term.grid().cursor.point;
        let up = self.term.line_search_left(cursor).line.0.max(0);
        let rows = Line(0)..Line(self.size.rows as i32);
        let g = self.term.grid_mut();
        g.scroll_up(&rows, up as usize);
        g.cursor.point.line -= up;
        g.clear_history();
        self.term.selection = None;
        self.scroll_rest = 0.;
        if let Some(f) = &mut self.find {
            f.at = None;
        }
        cx.emit(TerminalEvent::Cleared);
        cx.notify();
    }

    /// 창의 이 자리에 있는 줄. 화면 폭 때문에 나뉜 줄은 이어 붙인다.
    pub fn line_at(&self, p: Point<Pixels>) -> Option<String> {
        let shown = size(self.cell.width * self.size.cols as f32, self.cell.height * self.size.rows as f32);
        if !Bounds::new(self.origin, shown).contains(&p) {
            return None;
        }
        let (at, _) = self.hit(p);
        Some(self.term.bounds_to_string(self.term.line_search_left(at), self.term.line_search_right(at)))
    }

    // ── 찾기 ────────────────────────────────────────────────

    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = self.selected().filter(|t| !t.contains('\n'));
        if self.find.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(self.lang.pick("찾기", "Find")));
            let _sub = cx.subscribe(&input, |t: &mut Self, _, e: &InputEvent, cx| match e {
                // 엔터를 쳐도 바뀌었다고 알려 온다.
                InputEvent::Change if t.find.as_ref().is_some_and(|f| f.input.read(cx).value() != f.text) => t.look(cx),
                InputEvent::PressEnter { shift, .. } => t.step(*shift, cx),
                _ => {}
            });
            self.find = Some(Find { input, text: "".into(), regex: None, at: None, _sub });
        }
        let Some(input) = self.find.as_ref().map(|f| f.input.clone()) else { return };
        input.update(cx, |i, cx| {
            if let Some(t) = asked {
                i.set_value(t, window, cx);
            }
            i.focus(window, cx);
        });
        self.look(cx);
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// 친 글을 찾아 가장 최근 것으로 간다.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(f) = &mut self.find else { return };
        f.text = f.input.read(cx).value();
        let escape = |c: char| c.is_ascii_punctuation().then_some('\\').into_iter().chain([c]);
        let text: String = f.text.chars().flat_map(escape).collect();
        f.regex = if text.is_empty() { None } else { RegexSearch::new(&text).ok() };
        (f.at, self.term.selection) = (None, None);
        self.step(false, cx);
    }

    fn matches(&mut self, from: Line, to: Line) -> Vec<Match> {
        let Some(r) = self.find.as_mut().and_then(|f| f.regex.as_mut()) else { return vec![] };
        let (from, to) = (Cell::new(from, Column(0)), Cell::new(to, self.term.last_column()));
        RegexIter::new(from, to, Direction::Right, &self.term, r).collect()
    }

    /// 위로(`down`이면 아래로) 다음 것. 끝에 닿으면 반대쪽에서 잇는다. 지금 보는 것은 고른 글로 두어, 출력이 더 나와도
    /// 따라 움직이고 바로 복사할 수 있다.
    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        cx.notify();
        let g = self.term.grid();
        let all = self.matches(g.topmost_line(), g.bottommost_line());
        let here = self.term.selection.as_ref().and_then(|s| s.to_range(&self.term)).map(|r| r.start);
        let last = all.len().wrapping_sub(1);
        let next = match here {
            Some(h) if down => all.iter().position(|m| *m.start() > h).unwrap_or(0),
            Some(h) => all.iter().rposition(|m| *m.start() < h).unwrap_or(last),
            None => last,
        };
        let Some(f) = &mut self.find else { return };
        f.at = f.regex.is_some().then_some((if all.is_empty() { 0 } else { next + 1 }, all.len()));
        if let Some(m) = all.get(next) {
            let mut s = Selection::new(SelectionType::Simple, *m.start(), Side::Left);
            s.update(*m.end(), Side::Right);
            self.term.selection = Some(s);
            self.term.scroll_to_point(*m.start());
        }
    }

    fn find_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let f = self.find.as_ref()?;
        let l = self.lang;
        let t = cx.theme();
        let none = f.at.is_some_and(|a| a.1 == 0);
        let button =
            |id: &'static str, i: IconName, name: &'static str| Button::new(id).ghost().xsmall().icon(i).tooltip(name);
        Some(
            h_flex()
                .id("find")
                .occlude()
                .absolute()
                .top_2()
                .right_3()
                .w(px(300.))
                .max_w_full()
                .p_1()
                .gap_1()
                .items_center()
                .rounded(t.radius)
                .border_1()
                .border_color(t.border)
                .bg(t.popover)
                .shadow_md()
                .text_size(px(12.))
                .capture_key_down(cx.listener(|t, e: &KeyDownEvent, w, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        t.close_find(w, cx);
                    }
                }))
                .child(icon("search").size(px(13.)).flex_none().text_color(t.muted_foreground))
                .child(div().flex_1().min_w_0().child(Input::new(&f.input).xsmall().appearance(false)))
                .children(f.at.map(|(i, n)| {
                    let color = if none { t.danger } else { t.muted_foreground };
                    div().flex_none().text_color(color).child(format!("{i}/{n}"))
                }))
                .child(
                    button("find-up", IconName::ChevronUp, l.pick("위로", "Previous"))
                        .on_click(cx.listener(|t, _, _, cx| t.step(false, cx))),
                )
                .child(
                    button("find-down", IconName::ChevronDown, l.pick("아래로", "Next"))
                        .on_click(cx.listener(|t, _, _, cx| t.step(true, cx))),
                )
                .child(
                    button("find-close", IconName::Close, l.pick("닫기", "Close"))
                        .on_click(cx.listener(|t, _, w, cx| t.close_find(w, cx))),
                ),
        )
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let m = &k.modifiers;
        let mac = cfg!(target_os = "macos");
        let insert = !mac && k.key == "insert" && !m.alt;
        // 고른 글이 있을 때만 Ctrl+C가 복사다. 없으면 실행 중인 프로그램에 보낸다.
        let plain = !mac && m.control && !m.shift && !m.alt && k.key == "c" && self.term.selection.is_some();
        if plain && self.copy(cx) {
            self.term.selection = None;
        } else if insert && m.control && !m.shift {
            self.copy(cx);
        } else if insert && m.shift && !m.control {
            self.paste(cx);
        } else if m.shift && matches!(k.key.as_str(), "pageup" | "pagedown") {
            self.term.scroll_display(if k.key == "pageup" { Scroll::PageUp } else { Scroll::PageDown });
            cx.notify();
        } else if !self.composing.is_empty() {
            // 조합 중인 글자는 입력기가 처리한다.
            return;
        } else if let Some(b) = keys::bytes(k, *self.term.mode()) {
            self.input(b, cx);
        } else {
            return;
        }
        cx.stop_propagation();
    }

    fn hit(&self, p: Point<Pixels>) -> (Cell, Side) {
        let x = (p.x - self.origin.x).max(px(0.)) / self.cell.width;
        let y = (p.y - self.origin.y).max(px(0.)) / self.cell.height;
        let col = (x as usize).min(self.size.cols - 1);
        let row = (y as usize).min(self.size.rows - 1);
        let side = if x.fract() < 0.5 { Side::Left } else { Side::Right };
        (viewport_to_point(self.term.grid().display_offset(), Cell::new(row, Column(col))), side)
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w, cx);
        let (p, side) = self.hit(e.position);
        let kind = match e.click_count {
            2 => SelectionType::Semantic,
            3 => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        self.term.selection = Some(Selection::new(kind, p, side));
        self.selecting = true;
        cx.notify();
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        // 창 밖에서 손을 떼면 떼었다는 것을 모를 수 있다.
        if e.pressed_button != Some(MouseButton::Left) {
            return self.finish_selection(cx);
        }
        // 위나 아래로 벗어나면 그쪽으로 넘기며 계속 고른다.
        let bottom = self.origin.y + self.cell.height * self.size.rows as f32;
        if !self.term.mode().contains(TermMode::ALT_SCREEN) {
            if e.position.y < self.origin.y {
                self.term.scroll_display(Scroll::Delta(1));
            } else if e.position.y > bottom {
                self.term.scroll_display(Scroll::Delta(-1));
            }
        }
        let (p, side) = self.hit(e.position);
        if let Some(s) = &mut self.term.selection {
            s.update(p, side);
        }
        cx.notify();
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.finish_selection(cx);
    }

    /// 드래그를 마치면 고른 글을 바로 복사한다. 누르기만 했으면 클립보드를 건드리지 않는다.
    fn finish_selection(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.selecting) {
            return;
        }
        if self.term.selection.as_ref().is_some_and(|s| s.is_empty()) || !self.copy(cx) {
            self.term.selection = None;
        }
        cx.notify();
    }

    fn wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(self.cell.height).y / self.cell.height + self.scroll_rest;
        let n = d.trunc();
        self.scroll_rest = d - n;
        let n = n as i32;
        if n == 0 {
            return;
        }
        // 전체 화면 프로그램(vim, less)에는 화살표 키로 전한다.
        if self.term.mode().contains(TermMode::ALT_SCREEN) {
            let key: &[u8] = if n > 0 { b"\x1bOA" } else { b"\x1bOB" };
            cx.emit(TerminalEvent::Input(key.repeat(n.unsigned_abs() as usize)));
        } else {
            self.term.scroll_display(Scroll::Delta(n));
        }
        cx.notify();
    }

    fn layout(&mut self, bounds: Bounds<Pixels>, cell: Size<Pixels>, cx: &mut Context<Self>) {
        self.origin = bounds.origin + point(PAD, PAD);
        self.cell = cell;
        let cols = ((bounds.size.width - PAD * 2.) / cell.width).floor().max(10.) as usize;
        let rows = ((bounds.size.height - PAD * 2.) / cell.height).floor().max(2.) as usize;
        let size = Size2 { rows, cols };
        if size != self.size {
            self.size = size;
            self.term.resize(size);
            cx.emit(TerminalEvent::Resize { rows: rows as u16, cols: cols as u16 });
        }
    }

    fn snapshot(&mut self, dark: bool, fg: Hsla, bg: Hsla, selection: Hsla, hit: Hsla) -> Frame {
        let top = -(self.term.grid().display_offset() as i32);
        let hits = self.matches(Line(top), Line(top + self.size.rows as i32 - 1));
        let content = self.term.renderable_content();
        let offset = content.display_offset;
        let sel = content.selection;
        let mut f = Frame::default();
        for i in content.display_iter {
            let Some(p) = point_to_viewport(offset, i.point) else { continue };
            let (row, col) = (p.line, p.column.0);
            let c = i.cell;
            let wide = c.flags.contains(Flags::WIDE_CHAR);
            let bold = c.flags.contains(Flags::BOLD);
            let mut a = color(c.fg, dark, fg, bg, bold);
            let mut b = color(c.bg, dark, fg, bg, false);
            if c.flags.contains(Flags::INVERSE) {
                (a, b) = (b, a);
            }
            if c.flags.contains(Flags::DIM) {
                a.a *= 0.65;
            }
            let back = if sel.is_some_and(|s| s.contains(i.point)) {
                Some(selection)
            } else if hits.iter().any(|m| m.contains(&i.point)) {
                Some(hit)
            } else {
                (b != bg).then_some(b)
            };
            if let Some(b) = back {
                match f.backs.last_mut() {
                    Some((r, _, end, x)) if *r == row && *end == col && *x == b => *end = col + 1,
                    _ => f.backs.push((row, col, col + 1, b)),
                }
            }
            let line = c.flags.intersects(Flags::ALL_UNDERLINES);
            let blank = c.c == ' ' && !line;
            if blank || c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN) {
                continue;
            }
            let style = Style {
                color: a,
                bold,
                italic: c.flags.contains(Flags::ITALIC),
                line,
                strike: c.flags.contains(Flags::STRIKEOUT),
            };
            // 폭이 두 칸인 글자는 따로 그려야 뒤 글자의 자리가 밀리지 않는다.
            match f.runs.last_mut() {
                Some(r)
                    if !wide
                        && !r.wide
                        && r.row == row
                        && r.end == col
                        && r.style == style
                        && c.c.is_ascii()
                        && r.ascii =>
                {
                    r.text.push(c.c);
                    r.end += 1;
                }
                _ => {
                    let mut text = c.c.to_string();
                    text.extend(c.zerowidth().into_iter().flatten());
                    f.runs.push(Run { row, col, end: col + 1, text, wide, ascii: c.c.is_ascii(), style });
                }
            }
        }
        if content.cursor.shape != CursorShape::Hidden && offset == 0 {
            let p = content.cursor.point;
            let wide = self.term.grid()[p].flags.contains(Flags::WIDE_CHAR);
            f.cursor = Some((p.line.0.max(0) as usize, p.column.0, wide, content.cursor.shape));
        }
        f
    }

    /// 지나간 출력까지 모두. 화면 폭 때문에 나뉜 줄은 이어 붙인다.
    pub fn all_text(&self) -> String {
        let g = self.term.grid();
        let end = Cell::new(g.bottommost_line(), g.last_column());
        self.term.bounds_to_string(Cell::new(g.topmost_line(), Column(0)), end)
    }

    fn cursor_at(&self) -> Point<Pixels> {
        let p = self.term.grid().cursor.point;
        let row = (p.line.0 + self.term.grid().display_offset() as i32).max(0) as f32;
        self.origin + point(self.cell.width * p.column.0 as f32, self.cell.height * row)
    }

    /// 테스트와 화면 읽기용: 지금 보이는 글
    #[cfg(test)]
    pub fn text(&self) -> String {
        let g = self.term.grid();
        let mut out = String::new();
        for l in 0..self.size.rows {
            for c in 0..self.size.cols {
                let x = &g[alacritty_terminal::index::Line(l as i32)][Column(c)];
                if !x.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    out.push(x.c);
                }
            }
            out.push('\n');
        }
        out
    }
}

fn size_of_cell_guess() -> Size<Pixels> {
    size(px(8.), px(17.))
}

#[derive(Default)]
struct Frame {
    /// 줄, 시작 칸, 끝 칸, 색
    backs: Vec<(usize, usize, usize, Hsla)>,
    runs: Vec<Run>,
    cursor: Option<(usize, usize, bool, CursorShape)>,
}

#[derive(Clone, Copy, PartialEq)]
struct Style {
    color: Hsla,
    bold: bool,
    italic: bool,
    line: bool,
    strike: bool,
}

struct Run {
    row: usize,
    col: usize,
    end: usize,
    text: String,
    wide: bool,
    ascii: bool,
    style: Style,
}

fn rgb_of(c: Rgb) -> Hsla {
    Rgba { r: c.r as f32 / 255., g: c.g as f32 / 255., b: c.b as f32 / 255., a: 1. }.into()
}

/// 밝은 화면과 어두운 화면에서 모두 읽히는 16색
fn ansi(i: u8, dark: bool) -> Hsla {
    const LIGHT: [u32; 16] = [
        0x24292e, 0xb3261e, 0x1a7f37, 0x8a5a00, 0x0b5cad, 0x8250b0, 0x0f7285, 0x6e7781, 0x57606a, 0xc93c37, 0x2da44e,
        0xa06a00, 0x1f6fd0, 0x9a63c9, 0x1b8a9e, 0x8c959f,
    ];
    const DARK: [u32; 16] = [
        0x4b525b, 0xf2777a, 0x7fc98a, 0xe0b354, 0x7ab0f5, 0xc49cec, 0x6bc7d1, 0xc9d1d9, 0x7d8590, 0xff9a9c, 0x9be0a5,
        0xf0cb7a, 0xa1c8ff, 0xd8b8f8, 0x8fdbe3, 0xf0f3f6,
    ];
    rgb(if dark { DARK } else { LIGHT }[i as usize]).into()
}

fn color(c: Color, dark: bool, fg: Hsla, bg: Hsla, bold: bool) -> Hsla {
    match c {
        Color::Spec(r) => rgb_of(r),
        Color::Indexed(i @ 0..=15) => ansi(if bold && i < 8 { i + 8 } else { i }, dark),
        Color::Indexed(i @ 16..=231) => {
            let i = i - 16;
            let v = |x: u8| if x == 0 { 0 } else { 55 + 40 * x };
            rgb_of(Rgb { r: v(i / 36), g: v(i / 6 % 6), b: v(i % 6) })
        }
        Color::Indexed(i) => {
            let v = 8 + 10 * (i - 232);
            rgb_of(Rgb { r: v, g: v, b: v })
        }
        Color::Named(n) => match n {
            NamedColor::Background => bg,
            n if (n as usize) < 16 => ansi(if bold && (n as u8) < 8 { n as u8 + 8 } else { n as u8 }, dark),
            _ => fg,
        },
    }
}

impl EntityInputHandler for Terminal {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.composing.is_empty()).then(|| 0..self.composing.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        // 조합을 확정하지 않고 끝내면 지금까지의 글자를 넣는다.
        let t = std::mem::take(&mut self.composing);
        self.input(t.into_bytes(), cx);
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.composing.clear();
        self.input(text.replace('\n', "\r").into_bytes(), cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composing = text.to_string();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(self.cursor_at(), self.cell))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}

impl Render for Terminal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let paint_view = view.clone();
        let frame: Rc<RefCell<Option<Frame>>> = Rc::default();
        let paint_frame = frame.clone();
        let find = self.find_bar(cx);
        let screen = div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .size_full()
            .bg(cx.theme().background)
            .cursor_text()
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|t, _: &CopyText, _, cx| {
                t.copy(cx);
            }))
            .on_action(cx.listener(|t, _: &PasteText, _, cx| t.paste(cx)))
            .on_action(cx.listener(|t, _: &FindText, w, cx| t.open_find(w, cx)))
            .on_action(cx.listener(|t, _: &ClearText, _, cx| t.clear(cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(|t, _, w, cx| t.focus.focus(w, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::wheel))
            .relative()
            .children(self.copied.as_ref().map(|_| {
                let t = cx.theme();
                div()
                    .absolute()
                    .right_3()
                    .bottom_2()
                    .px_2()
                    .py_0p5()
                    .rounded(px(5.))
                    .bg(t.foreground)
                    .text_color(t.background)
                    .text_size(px(12.))
                    .child(self.lang.pick("복사했습니다", "Copied"))
            }))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let f = font(cx.theme().mono_font_family.clone());
                        let id = window.text_system().resolve_font(&f);
                        let w = window.text_system().ch_advance(id, FONT).unwrap_or(px(8.));
                        let cell = size(w, (FONT * LINE).round());
                        let t = cx.theme();
                        let (dark, fg, bg, sel) = (t.is_dark(), t.foreground, t.background, t.selection);
                        let hit = t.warning.opacity(0.3);
                        view.update(cx, |v, cx| {
                            v.layout(bounds, cell, cx);
                            *frame.borrow_mut() = Some(v.snapshot(dark, fg, bg, sel, hit));
                        });
                    },
                    move |bounds, _, window, cx| {
                        let Some(f) = paint_frame.borrow_mut().take() else { return };
                        paint(&paint_view, f, bounds, window, cx);
                    },
                )
                .size_full(),
            );
        // 찾는 칸은 터미널 밖에 둔다. 안에 있으면 친 글이 실행 중인 프로그램에도 간다.
        div().size_full().relative().child(screen).children(find)
    }
}

fn paint(view: &Entity<Terminal>, f: Frame, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let (origin, cell, focus, composing, cursor_at) = {
        let v = view.read(cx);
        (v.origin, v.cell, v.focus.clone(), v.composing.clone(), v.cursor_at())
    };
    // 고르는 동안에는 터미널 밖으로 나가도 따라간다.
    if view.read(cx).selecting {
        let (a, b) = (view.clone(), view.clone());
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
            if phase == DispatchPhase::Bubble {
                a.update(cx, |t, cx| t.mouse_move(e, w, cx));
            }
        });
        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                b.update(cx, |t, cx| t.finish_selection(cx));
            }
        });
    }
    window.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);
    let (fg, bg, caret) = (cx.theme().foreground, cx.theme().background, cx.theme().caret);
    let family = cx.theme().mono_font_family.clone();
    let at = |row: usize, col: usize| origin + point(cell.width * col as f32, cell.height * row as f32);
    let make = |s: &Style, len: usize| TextRun {
        len,
        font: Font {
            weight: if s.bold { FontWeight::BOLD } else { FontWeight::NORMAL },
            style: if s.italic { FontStyle::Italic } else { FontStyle::Normal },
            ..font(family.clone())
        },
        color: s.color,
        background_color: None,
        underline: s.line.then_some(UnderlineStyle { thickness: px(1.), color: None, wavy: false }),
        strikethrough: s.strike.then_some(StrikethroughStyle { thickness: px(1.), color: None }),
    };
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        for (row, a, b, c) in &f.backs {
            window.paint_quad(fill(Bounds::new(at(*row, *a), size(cell.width * (b - a) as f32, cell.height)), *c));
        }
        let focused = focus.is_focused(window);
        let block = |wide: bool| size(cell.width * if wide { 2. } else { 1. }, cell.height);
        if let Some((row, col, wide, shape)) = f.cursor.filter(|_| composing.is_empty()) {
            let b = Bounds::new(at(row, col), block(wide));
            match shape {
                _ if !focused => window.paint_quad(outline(b, caret.opacity(0.6), BorderStyle::Solid)),
                CursorShape::Beam => window.paint_quad(fill(Bounds::new(b.origin, size(px(2.), cell.height)), caret)),
                CursorShape::Underline => {
                    let y = b.origin + point(px(0.), cell.height - px(2.));
                    window.paint_quad(fill(Bounds::new(y, size(b.size.width, px(2.))), caret))
                }
                _ => window.paint_quad(fill(b, caret.opacity(0.35))),
            }
        }
        for r in &f.runs {
            let run = make(&r.style, r.text.len());
            let force = (!r.wide).then_some(cell.width);
            let line = window.text_system().shape_line(r.text.clone().into(), FONT, &[run], force);
            let _ = line.paint(at(r.row, r.col), cell.height, TextAlign::Left, None, window, cx);
        }
        // 조합 중인 글자는 커서 자리에 밑줄을 그어 보여준다.
        if !composing.is_empty() {
            let s = Style { color: fg, bold: false, italic: false, line: true, strike: false };
            let run = make(&s, composing.len());
            let line = window.text_system().shape_line(composing.into(), FONT, &[run], None);
            window.paint_quad(fill(Bounds::new(cursor_at, size(line.width().max(cell.width), cell.height)), bg));
            let _ = line.paint(cursor_at, cell.height, TextAlign::Left, None, window, cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Terminal, TerminalEvent};
    use gpui_kit::{Entity, EntityInputHandler as _, Focusable as _, TestAppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;

    type Sent = Rc<RefCell<String>>;

    fn open(cx: &mut TestAppContext) -> (Entity<Terminal>, Sent, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            super::bind_keys(cx);
        });
        let (t, cx) = cx.add_window_view(|_, cx| Terminal::new(cx));
        let sent = Sent::default();
        let s = sent.clone();
        cx.update(|window, cx| {
            cx.subscribe(&t, move |_, e: &TerminalEvent, _| {
                if let TerminalEvent::Input(b) = e {
                    s.borrow_mut().push_str(&String::from_utf8_lossy(b));
                }
            })
            .detach();
            t.read(cx).focus_handle(cx).focus(window, cx);
        });
        cx.run_until_parked();
        (t, sent, cx)
    }

    #[gpui_kit::test]
    fn types_korean_and_keys(cx: &mut TestAppContext) {
        let (_, sent, cx) = open(cx);
        cx.simulate_input("한글 ab");
        cx.simulate_keystrokes("enter ctrl-c up");
        assert_eq!(*sent.borrow(), "한글 ab\r\x03\x1b[A");
    }

    #[gpui_kit::test]
    fn composing_text_is_sent_once(cx: &mut TestAppContext) {
        let (t, sent, cx) = open(cx);
        // 두벌식으로 '한'을 치는 동안 입력기가 보내는 순서
        cx.update(|window, cx| {
            t.update(cx, |t, cx| {
                for c in ["ㅎ", "하", "한"] {
                    t.replace_and_mark_text_in_range(None, c, None, window, cx);
                }
            })
        });
        assert_eq!(*sent.borrow(), "", "조합 중인 글자는 보내지 않는다");
        // 조합 중의 Backspace는 입력기 몫이다.
        cx.simulate_keystrokes("backspace");
        assert_eq!(*sent.borrow(), "");
        cx.update(|window, cx| t.update(cx, |t, cx| t.replace_text_in_range(None, "한", window, cx)));
        assert_eq!(*sent.borrow(), "한");
    }

    #[gpui_kit::test]
    fn shows_output_and_answers_queries(cx: &mut TestAppContext) {
        let (t, sent, cx) = open(cx);
        t.update(cx, |t, cx| t.output("가나 \x1b[31mabc\x1b[0m\r\n둘째\x1b[6n".as_bytes(), cx));
        cx.run_until_parked();
        let text = t.read_with(cx, |t, _| t.text());
        let mut lines = text.lines().map(str::trim_end);
        assert_eq!(lines.next(), Some("가나 abc"));
        assert_eq!(lines.next(), Some("둘째"));
        // 한글은 두 칸이므로 커서는 5번째 칸에 있다.
        assert_eq!(*sent.borrow(), "\x1b[2;5R");
    }

    #[gpui_kit::test]
    fn dragging_copies_and_clicking_does_not(cx: &mut TestAppContext) {
        use gpui_kit::{ClipboardItem, Modifiers, MouseButton, point};
        let (t, sent, cx) = open(cx);
        t.update(cx, |t, cx| t.output("2026-12-29 오류 a.b.C\r\nCaused by: x\r\nlast".as_bytes(), cx));
        cx.run_until_parked();
        let (o, c) = t.read_with(cx, |t, _| (t.origin, t.cell));
        let at = |row: f32, col: f32| o + point(c.width * col, c.height * (row + 0.5));
        let clip = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
        let none = Modifiers::default();
        let drag = |cx: &mut VisualTestContext, a, b| {
            cx.simulate_mouse_down(a, MouseButton::Left, none);
            cx.run_until_parked();
            cx.simulate_mouse_move(b, MouseButton::Left, none);
            cx.simulate_mouse_up(b, MouseButton::Left, none);
            cx.run_until_parked();
        };
        drag(cx, at(0., 11.1), at(1., 5.9));
        assert_eq!(clip(cx), "오류 a.b.C\nCaused");
        // 고른 것이 있을 때의 Ctrl+C는 복사, 없으면 프로그램에 보낸다.
        cx.write_to_clipboard(ClipboardItem::new_string("keep".into()));
        if !cfg!(target_os = "macos") {
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!((clip(cx).as_str(), sent.borrow().as_str()), ("오류 a.b.C\nCaused", ""));
            cx.write_to_clipboard(ClipboardItem::new_string("keep".into()));
        }
        cx.simulate_mouse_down(at(1., 3.), MouseButton::Left, none);
        cx.simulate_mouse_up(at(1., 3.), MouseButton::Left, none);
        assert_eq!(clip(cx), "keep", "누르기만 하면 클립보드를 바꾸지 않는다");
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(*sent.borrow(), "\x03");
        // 오른쪽 밖으로 나가서 떼어도 복사한다.
        drag(cx, at(1., 0.1), at(1., 9000.));
        assert_eq!(clip(cx), "Caused by: x");
    }

    #[gpui_kit::test]
    fn dragging_past_the_top_scrolls(cx: &mut TestAppContext) {
        use gpui_kit::{Modifiers, MouseButton, point, px};
        let (t, _, cx) = open(cx);
        let lines: String = (0..200).map(|i| format!("line{i}\r\n")).collect();
        t.update(cx, |t, cx| t.output(lines.as_bytes(), cx));
        cx.run_until_parked();
        let (o, c) = t.read_with(cx, |t, _| (t.origin, t.cell));
        let (m, l) = (Modifiers::default(), MouseButton::Left);
        cx.simulate_mouse_down(o + point(c.width * 6.9, c.height * 0.5), l, m);
        cx.run_until_parked();
        for _ in 0..3 {
            cx.simulate_mouse_move(point(o.x, px(-20.)), l, m);
            cx.run_until_parked();
        }
        cx.simulate_mouse_up(point(o.x, px(-20.)), l, m);
        let s = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
        assert_eq!(s.lines().count(), 4, "{s}");
    }

    #[gpui_kit::test]
    fn clearing_keeps_only_the_line_being_typed(cx: &mut TestAppContext) {
        let (t, sent, cx) = open(cx);
        let lines: String = (0..200).map(|i| format!("line{i}\r\n")).collect();
        t.update(cx, |t, cx| t.output(format!("{lines}$ 주문").as_bytes(), cx));
        cx.run_until_parked();
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-k" } else { "ctrl-shift-k" });
        assert_eq!(t.read_with(cx, |t, _| t.all_text()).trim_end(), "$ 주문");
        assert_eq!(*sent.borrow(), "", "실행 중인 프로그램에는 보내지 않는다");
        // 커서도 함께 옮겨야 다음 글이 이어진다.
        t.update(cx, |t, cx| t.output(" 확인\r\nnext".as_bytes(), cx));
        assert_eq!(t.read_with(cx, |t, _| t.all_text()).trim_end(), "$ 주문 확인\nnext");
        // 전체 화면 프로그램의 화면은 건드리지 않는다.
        t.update(cx, |t, cx| t.output(b"\x1b[?1049hvim\r\nx", cx));
        t.update(cx, |t, cx| t.clear(cx));
        assert!(t.read_with(cx, |t, _| t.text()).contains("vim"));
    }

    #[gpui_kit::test]
    fn finds_from_the_latest_and_wraps_around(cx: &mut TestAppContext) {
        let (t, sent, cx) = open(cx);
        let lines: String =
            (0..200).map(|i| format!("{i} {}\r\n", if i % 50 == 0 { "주문 a.b" } else { "a-b" })).collect();
        t.update(cx, |t, cx| t.output(lines.as_bytes(), cx));
        cx.run_until_parked();
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-shift-f" });
        cx.run_until_parked();
        cx.simulate_input("문 a.b");
        cx.run_until_parked();
        let now = |t: &Entity<Terminal>, cx: &mut VisualTestContext| {
            let r = t.read_with(cx, |t, _| {
                let r = t.term.selection.as_ref().unwrap().to_range(&t.term).unwrap();
                let line = t.term.bounds_to_string(t.term.line_search_left(r.start), r.end);
                (line, t.find.as_ref().unwrap().at)
            });
            (r.0, r.1.unwrap())
        };
        assert_eq!(now(&t, cx), ("150 주문 a.b".into(), (4, 4)));
        cx.simulate_keystrokes("enter");
        assert_eq!(now(&t, cx), ("100 주문 a.b".into(), (3, 4)));
        // 그 사이 출력이 더 나와도 보던 자리에서 잇는다.
        t.update(cx, |t, cx| t.output("tail\r\n".repeat(30).as_bytes(), cx));
        cx.simulate_keystrokes("enter");
        assert_eq!(now(&t, cx), ("50 주문 a.b".into(), (2, 4)));
        cx.simulate_keystrokes("enter enter");
        assert_eq!(now(&t, cx), ("150 주문 a.b".into(), (4, 4)));
        cx.simulate_keystrokes("shift-enter");
        assert_eq!(now(&t, cx), ("0 주문 a.b".into(), (1, 4)));
        cx.simulate_input("없음");
        cx.run_until_parked();
        assert_eq!(t.read_with(cx, |t, _| t.find.as_ref().unwrap().at), Some((0, 0)));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(t.read_with(cx, |t, _| t.find.is_none()));
        assert_eq!(*sent.borrow(), "", "찾는 글은 프로그램에 가지 않는다");
        cx.simulate_input("x");
        assert_eq!(*sent.borrow(), "x");
    }

    #[cfg(not(windows))]
    #[gpui_kit::test]
    fn speaks_the_chosen_encoding(cx: &mut TestAppContext) {
        use beanlens_core::charset::{encode, find};
        let (t, _, cx) = open(cx);
        let bytes = Rc::new(RefCell::new(vec![]));
        let b = bytes.clone();
        cx.update(|_, cx| {
            cx.subscribe(&t, move |_, e: &TerminalEvent, _| {
                if let TerminalEvent::Input(i) = e {
                    b.borrow_mut().extend_from_slice(i);
                }
            })
            .detach()
        });
        let kr = find("EUC-KR").unwrap();
        // 고르지 않아도 EUC-KR 로그를 읽는다.
        t.update(cx, |t, cx| t.output(&encode("주문 확인\r\n", kr).unwrap(), cx));
        t.update(cx, |t, _| t.set_charset(Some(kr), None));
        t.update(cx, |t, cx| t.output(&encode("체크\r\n", kr).unwrap(), cx));
        assert_eq!(t.read_with(cx, |t, _| t.all_text()).trim_end(), "주문 확인\n체크");
        cx.simulate_input("한글");
        assert_eq!(*bytes.borrow(), encode("한글", kr).unwrap());
    }

    #[gpui_kit::test]
    fn paste_cannot_escape_brackets(cx: &mut TestAppContext) {
        let (t, sent, cx) = open(cx);
        t.update(cx, |t, cx| t.output(b"\x1b[?2004h", cx));
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("a\x1b[201~\nrm -rf /".into()));
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-shift-v" });
        assert_eq!(*sent.borrow(), "\x1b[200~a[201~\rrm -rf /\x1b[201~");
    }
}
