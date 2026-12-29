//! 작업 하나의 터미널 화면.

use crate::keys;
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point as Cell, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode, point_to_viewport, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb};
use beanlens_core::text::Lang;
use gpui_kit::component::ActiveTheme as _;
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
        }
    }

    pub fn output(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.parser.advance(&mut self.term, bytes);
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
        cx.emit(TerminalEvent::Input(b));
        cx.notify();
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) else { return };
        let t = t.replace("\r\n", "\r").replace('\n', "\r");
        let b = if self.term.mode().contains(TermMode::BRACKETED_PASTE) {
            // 붙여 넣은 글 안의 끝 표시로 묶음을 빠져나가지 못하게 한다.
            format!("\x1b[200~{}\x1b[201~", t.replace('\x1b', "")).into_bytes()
        } else {
            t.into_bytes()
        };
        self.input(b, cx);
    }

    fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        match self.term.selection_to_string().filter(|s| !s.is_empty()) {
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

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let m = &k.modifiers;
        let mac = cfg!(target_os = "macos");
        let edit = if mac { m.platform } else { m.control && m.shift };
        let insert = !mac && k.key == "insert" && !m.alt;
        // 고른 글이 있을 때만 Ctrl+C가 복사다. 없으면 실행 중인 프로그램에 보낸다.
        let plain = !mac && m.control && !m.shift && !m.alt && k.key == "c" && self.term.selection.is_some();
        if plain && self.copy(cx) {
            self.term.selection = None;
        } else if (edit && k.key == "c") || (insert && m.control && !m.shift) {
            self.copy(cx);
        } else if (edit && k.key == "v") || (insert && m.shift && !m.control) {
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

    fn snapshot(&self, dark: bool, fg: Hsla, bg: Hsla, selection: Hsla) -> Frame {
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
            let back = if sel.is_some_and(|s| s.contains(i.point)) { Some(selection) } else { (b != bg).then_some(b) };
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
        div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .size_full()
            .bg(cx.theme().background)
            .cursor_text()
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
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
                        view.update(cx, |v, cx| {
                            v.layout(bounds, cell, cx);
                            *frame.borrow_mut() = Some(v.snapshot(dark, fg, bg, sel));
                        });
                    },
                    move |bounds, _, window, cx| {
                        let Some(f) = paint_frame.borrow_mut().take() else { return };
                        paint(&paint_view, f, bounds, window, cx);
                    },
                )
                .size_full(),
            )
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
        cx.update(gpui_kit::init);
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
    fn paste_cannot_escape_brackets(cx: &mut TestAppContext) {
        let (t, sent, cx) = open(cx);
        t.update(cx, |t, cx| t.output(b"\x1b[?2004h", cx));
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("a\x1b[201~\nrm -rf /".into()));
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-shift-v" });
        assert_eq!(*sent.borrow(), "\x1b[200~a[201~\rrm -rf /\x1b[201~");
    }
}
