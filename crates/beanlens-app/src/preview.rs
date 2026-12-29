//! 마크다운과 그림의 미리보기, 글이 아닌 파일을 보여주는 자리.

use super::*;
use crate::settings::View;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::component::tooltip::Tooltip;
use look::icon;
use std::cell::Cell;
use std::path::{Component, Path};
use std::sync::Mutex;
use std::time::SystemTime;

/// 이보다 큰 그림 파일은 열지 않는다.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
/// 그래픽 카드가 한 장으로 받을 수 있는 크기. 넘으면 줄여서 그린다
const MAX_SIDE: u32 = 8192;
const ZOOMS: [f32; 14] = [0.05, 0.1, 0.25, 0.5, 0.75, 1., 1.5, 2., 3., 4., 6., 8., 12., 16.];
/// 움직이는 그림을 다 풀어 두는 한도. 넘으면 첫 장면만 보인다
const MAX_MOVING: usize = 256 * 1024 * 1024;
/// 그림 둘레의 여백
const PAD: f32 = 16.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Markdown,
    /// 글로 된 그림. 고치면서 볼 수 있다
    Svg,
    /// 글이 아닌 그림
    Picture,
}

pub fn shape(path: &str) -> Option<Shape> {
    let ext = path.rsplit('/').next()?.rsplit_once('.')?.1.to_lowercase();
    Some(match ext.as_str() {
        "md" | "markdown" => Shape::Markdown,
        "svg" => Shape::Svg,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" => Shape::Picture,
        _ => return None,
    })
}

/// 열면 실행되는 파일. '기본 프로그램으로 열기'를 내놓지 않는다.
pub fn runs(path: &str) -> bool {
    let ext = path.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_lowercase());
    const RUN: &[&str] = &[
        "exe", "com", "bat", "cmd", "ps1", "psm1", "msi", "msix", "scr", "cpl", "jar", "vb", "vbs", "vbe", "js", "jse",
        "wsf", "wsh", "hta", "lnk", "url", "reg", "inf", "sh", "bash", "zsh", "command", "tool", "app", "pkg",
        "appimage", "desktop", "run", "py", "pyw", "rb", "pl", "scpt", "workflow",
    ];
    ext.is_some_and(|e| RUN.contains(&e.as_str()))
}

// ── 그림 ────────────────────────────────────────────────────

pub struct Drawing {
    pub image: Arc<RenderImage>,
    pub size: (u32, u32),
    pub format: &'static str,
    /// 움직이는 그림의 장면 수
    pub frames: usize,
}

/// GIF와 WebP의 크기와 장면 수. 풀지 않고 센다
fn moving(b: &[u8]) -> Option<(usize, usize, usize)> {
    let num = |at: usize, n: usize| -> Option<usize> {
        Some(b.get(at..at + n)?.iter().rev().fold(0, |sum, x| sum << 8 | *x as usize))
    };
    let mut n = 0;
    if b.starts_with(b"GIF8") {
        let palette = |flags: u8| if flags & 0x80 != 0 { 3 << ((flags & 7) + 1) } else { 0 };
        let mut at = 13 + palette(*b.get(10)?);
        while let Some(kind) = b.get(at) {
            at += match kind {
                0x21 => 2,
                0x2c => {
                    n += 1;
                    11 + b.get(at + 9).map_or(0, |f| palette(*f))
                }
                _ => break,
            };
            while let Some(len) = b.get(at).filter(|l| **l > 0) {
                at += 1 + *len as usize;
            }
            at += 1;
        }
        return Some((num(6, 2)?, num(8, 2)?, n));
    }
    if b.get(12..16)? != b"VP8X" {
        return None;
    }
    let mut at = 12;
    while let (Some(id), Some(len)) = (b.get(at..at + 4), num(at + 4, 4)) {
        n += (id == b"ANMF") as usize;
        at += 8 + len + len % 2;
    }
    Some((num(24, 3)? + 1, num(27, 3)? + 1, n))
}

fn format_of(b: &[u8]) -> Option<(ImageFormat, &'static str)> {
    Some(match b {
        [0x89, b'P', b'N', b'G', ..] => (ImageFormat::Png, "PNG"),
        [0xff, 0xd8, 0xff, ..] => (ImageFormat::Jpeg, "JPEG"),
        [b'G', b'I', b'F', b'8', ..] => (ImageFormat::Gif, "GIF"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => (ImageFormat::Webp, "WebP"),
        [b'B', b'M', ..] => (ImageFormat::Bmp, "BMP"),
        [0, 0, 1, 0, ..] => (ImageFormat::Ico, "ICO"),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => (ImageFormat::Tiff, "TIFF"),
        _ => return None,
    })
}

/// 이름이 아니라 내용으로 형식을 알아낸다. 확장자가 틀린 그림도 열린다.
pub fn draw(bytes: Vec<u8>, svg: bool, renderer: &SvgRenderer) -> Option<Drawing> {
    if svg {
        // 부품은 두 배로 그린다. 작은 아이콘은 키워 봐도 선명하게 더 크게 그려 둔다.
        let size = |i: &RenderImage| (i.size(0).width.0.max(0) as u32 / 2, i.size(0).height.0.max(0) as u32 / 2);
        let first = renderer.render_single_frame(&bytes, 1.).ok()?;
        let (w, h) = size(&first);
        let more = 1024. / w.max(h).max(1) as f32;
        let image = if more > 1. { renderer.render_single_frame(&bytes, more.min(16.)).ok()? } else { first };
        return Some(Drawing { image, size: (w.max(1), h.max(1)), format: "SVG", frames: 1 });
    }
    let (kind, format) = format_of(&bytes)?;
    let (w, h, frames) = moving(&bytes).unwrap_or((0, 0, 1));
    let image = if w * h * 4 * frames > MAX_MOVING {
        let mut first = image::load_from_memory(&bytes).ok()?.into_rgba8();
        // 화면은 파랑을 먼저 놓는다.
        first.pixels_mut().for_each(|p| p.0.swap(0, 2));
        Arc::new(RenderImage::new(vec![image::Frame::new(first)]))
    } else {
        Image::from_bytes(kind, bytes).to_image_data(renderer.clone()).ok()?
    };
    let size = (image.size(0).width.0 as u32, image.size(0).height.0 as u32);
    Some(Drawing { image: fit_card(image, size)?, size, format, frames })
}

/// 문서 안의 그림. SVG는 적힌 크기로 그린다
fn draw_inline(file: &Path, renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
    if std::fs::metadata(file).ok()?.len() > MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(file).ok()?;
    match format_of(&bytes) {
        Some(_) => draw(bytes, false, renderer).map(|d| d.image),
        None => renderer.render_single_frame(&bytes, 1.).ok(),
    }
}

fn fit_card(i: Arc<RenderImage>, (w, h): (u32, u32)) -> Option<Arc<RenderImage>> {
    if w.max(h) <= MAX_SIDE {
        return Some(i);
    }
    let scale = MAX_SIDE as f64 / w.max(h) as f64;
    let side = |n: u32| ((n as f64 * scale) as u32).max(1);
    let whole = image::RgbaImage::from_raw(w, h, i.as_bytes(0)?.to_vec())?;
    let small = image::imageops::thumbnail(&whole, side(w), side(h));
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(small)])))
}

pub enum Shown {
    Reading,
    Ready(Drawing),
    Failed,
}

pub struct Picture {
    pub shown: Shown,
    /// 없으면 자리에 맞춘다
    pub zoom: Option<f32>,
    room: Rc<Cell<Size<Pixels>>>,
    scroll: ScrollHandle,
    task: Option<Task<()>>,
}

impl Picture {
    fn new() -> Self {
        Self { shown: Shown::Reading, zoom: None, room: Rc::default(), scroll: ScrollHandle::new(), task: None }
    }

    /// 지금 보이는 배율. 맞출 때는 원래 크기보다 키우지 않는다.
    pub fn scale(&self) -> f32 {
        let Shown::Ready(d) = &self.shown else { return 1. };
        self.zoom.unwrap_or_else(|| {
            let room = self.room.get();
            let fit = |room: Pixels, n: u32| (f32::from(room) - PAD * 2.).max(1.) / n as f32;
            fit(room.width, d.size.0).min(fit(room.height, d.size.1)).clamp(0.001, 1.)
        })
    }

    /// 다음 단계로 키우거나 줄인다.
    pub fn step(&mut self, up: bool) {
        let now = self.scale();
        let next =
            if up { ZOOMS.iter().find(|z| **z > now * 1.001) } else { ZOOMS.iter().rev().find(|z| **z < now * 0.999) };
        if let Some(z) = next {
            self.zoom_to(*z, None);
        }
    }

    /// 배율을 바꾼다. `at`(창에서의 자리)에 보이던 곳이 그 자리에 남는다. 없으면 가운데다.
    pub fn zoom_to(&mut self, new: f32, at: Option<Point<Pixels>>) {
        let Shown::Ready(d) = &self.shown else { return };
        let (old, room, offset) = (self.scale(), self.room.get(), self.scroll.offset());
        let at = at.map(|a| a - self.scroll.bounds().origin).unwrap_or(point(room.width / 2., room.height / 2.));
        let keep = |at: Pixels, offset: Pixels, room: Pixels, n: u32| {
            let edge = |scale: f32| ((f32::from(room) - n as f32 * scale) / 2.).max(PAD);
            let here = (f32::from(at - offset) - edge(old)) / old;
            px((f32::from(at) - edge(new) - here * new).min(0.))
        };
        let to = point(keep(at.x, offset.x, room.width, d.size.0), keep(at.y, offset.y, room.height, d.size.1));
        self.zoom = Some(new);
        self.scroll.set_offset(to);
    }

    fn drop_image(&mut self, cx: &mut App) {
        if let Shown::Ready(d) = std::mem::replace(&mut self.shown, Shown::Reading) {
            cx.drop_image(d.image, None);
        }
    }
}

/// 편집기로 열 수 없는 파일
pub struct Viewer {
    pub path: String,
    pub picture: Option<Picture>,
    stamp: Option<(u64, SystemTime)>,
}

fn stamp(p: &Path) -> Option<(u64, SystemTime)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)))
}

fn bytes(n: u64) -> String {
    match n {
        0..1024 => format!("{n}B"),
        1024..1_048_576 => format!("{:.1}KB", n as f64 / 1024.),
        _ => format!("{:.1}MB", n as f64 / 1_048_576.),
    }
}

// ── 마크다운 ────────────────────────────────────────────────

/// 문서 안의 그림 하나
pub struct Inline {
    /// 프로젝트 밖이나 인터넷의 것이면 없다
    file: Option<PathBuf>,
    stamp: Option<(u64, SystemTime)>,
    /// 읽는 중이면 없고, 읽지 못했으면 안쪽이 없다
    pub image: Option<Option<Arc<RenderImage>>>,
}

/// 문서에 적힌 주소마다의 그림
pub type Pictures = Arc<Mutex<HashMap<String, Inline>>>;

fn lock(p: &Pictures) -> std::sync::MutexGuard<'_, HashMap<String, Inline>> {
    p.lock().unwrap_or_else(|e| e.into_inner())
}

/// 뒤에서 읽고, 다 읽으면 문서를 다시 놓는다.
fn fetch(all: &Pictures, url: String, file: PathBuf, state: WeakEntity<TextViewState>, cx: &mut App) {
    let (all, renderer) = (all.clone(), cx.svg_renderer());
    let job = cx.background_executor().spawn(async move { draw_inline(&file, &renderer) });
    cx.spawn(async move |cx| {
        let image = job.await;
        cx.update(|cx| {
            // 그동안 닫았으면 버린다.
            let old = match lock(&all).get_mut(&url) {
                Some(p) => p.image.replace(image),
                None => return,
            };
            if let Some(Some(old)) = old {
                cx.drop_image(old, None);
            }
            let _ = state.update(cx, |s, cx| s.invalidate_inline_layout(cx));
        });
    })
    .detach();
}

/// 글로 된 파일의 미리보기
pub enum Preview {
    Markdown {
        state: Entity<TextViewState>,
        images: Pictures,
        /// 다 그려지면 찾아갈 제목
        goal: Rc<RefCell<Option<String>>>,
        _watch: Subscription,
    },
    Svg(Picture),
}

impl Preview {
    /// 화면에서 쓰던 그림을 메모리에서 내린다.
    fn release(self, cx: &mut App) {
        match self {
            Self::Svg(mut p) => p.drop_image(cx),
            Self::Markdown { images, .. } => {
                let all = std::mem::take(&mut *lock(&images));
                all.into_values().filter_map(|p| p.image.flatten()).for_each(|i| cx.drop_image(i, None));
            }
        }
    }

    /// 디스크에서 바뀐 그림만 다시 읽는다. 그동안은 전의 것을 보인다.
    fn follow_images(&self, cx: &mut App) {
        let Self::Markdown { state, images, .. } = self else { return };
        let mut changed = vec![];
        for (url, p) in lock(images).iter_mut() {
            let Some(file) = &p.file else { continue };
            let now = stamp(file);
            if now != p.stamp {
                p.stamp = now;
                changed.push((url.clone(), file.clone()));
            }
        }
        changed.into_iter().for_each(|(url, file)| fetch(images, url, file, state.downgrade(), cx));
    }
}

/// 문서에 적힌 주소를 프로젝트 안의 경로로 바꾼다. 밖으로 나가는 것과 인터넷 주소는 없다고 본다.
/// `/`로 시작하면 GitHub처럼 저장소의 맨 위에서 찾는다.
pub fn inside(from: &str, url: &str) -> Option<String> {
    let url = url.split(['#', '?']).next()?;
    let plain = decode(url);
    if plain.is_empty() || plain.contains([':', '\\', '\0']) {
        return None;
    }
    let mut at: Vec<&str> = match plain.starts_with('/') {
        true => vec![],
        false => from.rsplit_once('/').map(|(d, _)| d.split('/').collect()).unwrap_or_default(),
    };
    for c in Path::new(plain.trim_start_matches('/')).components() {
        match c {
            Component::Normal(n) => at.push(n.to_str()?),
            Component::ParentDir => drop(at.pop()?),
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!at.is_empty()).then(|| at.join("/"))
}

/// `%20` 같은 표기를 푼다.
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let hex = |n: usize| b.get(n).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(a), Some(c)) => {
                out.push((a * 16 + c) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// 제목마다의 이름과 글에서의 자리. GitHub이 제목에 붙이는 이름과 같게 만든다.
pub fn headings(text: &str) -> Vec<(String, std::ops::Range<usize>)> {
    let mut out: Vec<(String, std::ops::Range<usize>)> = vec![];
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut fence: Option<&str> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let t = line.trim();
        if let Some(f) = ["```", "~~~"].into_iter().find(|f| t.starts_with(f)) {
            fence = match fence {
                None => Some(f),
                Some(open) if open == f => None,
                open => open,
            };
            continue;
        }
        let rest = t.trim_start_matches('#');
        let depth = t.len() - rest.len();
        if fence.is_some() || !(1..=6).contains(&depth) || !rest.starts_with([' ', '\t']) {
            continue;
        }
        let title = rest.trim().trim_end_matches('#').trim();
        // 링크는 보이는 글자만 센다: `[a](b)`
        let mut plain = String::new();
        let mut parts = title.split("](");
        plain.push_str(parts.next().unwrap_or(""));
        parts.for_each(|p| plain.push_str(p.split_once(')').map(|(_, x)| x).unwrap_or(p)));
        let name: String = plain
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .map(|c| if c == ' ' { '-' } else { c })
            .collect();
        let n = seen.entry(name.clone()).or_default();
        let from = start + (title.as_ptr() as usize - line.as_ptr() as usize);
        out.push((if *n == 0 { name.clone() } else { format!("{name}-{n}") }, from..from + title.len()));
        *n += 1;
    }
    out
}

impl Workspace {
    // ── 열기 ────────────────────────────────────────────────

    /// 글이 아닌 파일을 연다.
    pub(super) fn open_viewer(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        self.active = None;
        self.close_viewer(cx);
        let stamp = stamp(&root.join(path));
        let picture =
            (shape(path) == Some(Shape::Picture) && stamp.is_some_and(|s| s.0 <= MAX_BYTES)).then(Picture::new);
        self.viewer = Some(Viewer { path: path.into(), picture, stamp });
        self.read_picture(cx);
    }

    pub(super) fn close_viewer(&mut self, cx: &mut Context<Self>) {
        if let Some(mut p) = self.viewer.take().and_then(|v| v.picture) {
            p.drop_image(cx);
        }
    }

    /// 디스크에서 바뀌었으면 다시 읽는다.
    pub(super) fn follow_viewer(&mut self, cx: &mut Context<Self>) {
        let (Some(root), Some(v)) = (&self.root, &mut self.viewer) else { return };
        let now = stamp(&root.join(&v.path));
        if now.is_none() {
            return self.close_viewer(cx);
        }
        if v.stamp != now {
            v.stamp = now;
            self.read_picture(cx);
        }
    }

    fn read_picture(&mut self, cx: &mut Context<Self>) {
        let Some(root) = &self.root else { return };
        let Some(v) = &mut self.viewer else { return };
        let (file, path) = (root.join(&v.path), v.path.clone());
        let Some(p) = &mut v.picture else { return };
        let renderer = cx.svg_renderer();
        let job = cx.background_executor().spawn(async move { draw(std::fs::read(file).ok()?, false, &renderer) });
        p.task = Some(cx.spawn(async move |this, cx| {
            let d = job.await;
            let _ = this.update(cx, |t, cx| {
                if let Some(p) = t.viewer.as_mut().filter(|v| v.path == path).and_then(|v| v.picture.as_mut()) {
                    p.drop_image(cx);
                    p.shown = d.map(Shown::Ready).unwrap_or(Shown::Failed);
                    cx.notify();
                }
            });
        }));
    }

    /// 글로 된 파일을 열 때 함께 만든다.
    pub(super) fn new_preview(&self, path: &str, text: &str, cx: &mut Context<Self>) -> Option<Preview> {
        match shape(path)? {
            Shape::Markdown => {
                let state = cx.new(|cx| TextViewState::markdown(text, cx));
                let goal: Rc<RefCell<Option<String>>> = Rc::default();
                let g = goal.clone();
                let watch = cx.observe(&state, move |_, s, cx| {
                    if g.borrow().is_some() && !s.read(cx).is_parsing() {
                        let g = g.clone();
                        // 자기 갱신을 끝낸 다음에 옮긴다.
                        cx.defer(move |cx| {
                            if let Some(name) = g.borrow_mut().take() {
                                go_to(&s, &name, cx);
                            }
                        });
                    }
                });
                Some(Preview::Markdown { state, images: Pictures::default(), goal, _watch: watch })
            }
            Shape::Svg => Some(Preview::Svg(Picture::new())),
            Shape::Picture => None,
        }
    }

    /// 고친 내용을 미리보기에 옮긴다. 치는 동안 매번 그리지 않도록 잠깐 기다린다.
    pub(super) fn follow_preview(&mut self, path: &str, wait: bool, cx: &mut Context<Self>) {
        let renderer = cx.svg_renderer();
        let Some(c) = self.codes.iter_mut().find(|c| c.path == path && !c.removed) else { return };
        let text = c.editor.read(cx).value().to_string();
        match &mut c.preview {
            Some(Preview::Markdown { state, .. }) => state.update(cx, |s, cx| s.set_text(&text, cx)),
            Some(Preview::Svg(p)) => {
                let path = path.to_string();
                p.task = Some(cx.spawn(async move |this, cx| {
                    if wait {
                        cx.background_executor().timer(Duration::from_millis(200)).await;
                    }
                    let d =
                        cx.background_executor().spawn(async move { draw(text.into_bytes(), true, &renderer) }).await;
                    let _ = this.update(cx, |t, cx| {
                        let Some(c) = t.codes.iter_mut().find(|c| c.path == path && !c.removed) else { return };
                        let Some(Preview::Svg(p)) = &mut c.preview else { return };
                        match d {
                            Some(d) => {
                                p.drop_image(cx);
                                p.shown = Shown::Ready(d);
                            }
                            // 고치는 도중에는 잠깐 깨질 수 있다. 마지막으로 그린 것을 그대로 둔다.
                            None if matches!(p.shown, Shown::Ready(_)) => {}
                            None => p.shown = Shown::Failed,
                        }
                        cx.notify();
                    });
                }));
            }
            None => {}
        }
    }

    /// 문서 안의 그림이 디스크에서 바뀌었으면 따라간다.
    pub(super) fn follow_images(&mut self, cx: &mut Context<Self>) {
        self.codes.iter().filter_map(|c| c.preview.as_ref()).for_each(|p| p.follow_images(cx));
    }

    pub(super) fn close_code(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.codes.remove(i).preview {
            p.release(cx);
        }
    }

    pub(super) fn set_view(&mut self, v: View, cx: &mut Context<Self>) {
        self.settings.view = v;
        self.settings.save();
        if let Some(c) = self.active.map(|a| &mut self.codes[a]) {
            (c.view, c.show_diff) = (v, false);
        }
        self.update_diff(cx);
        cx.notify();
    }

    /// 문서의 링크를 따라간다. 프로젝트의 파일은 여기서 열고, 인터넷 주소는 브라우저로 연다.
    pub(super) fn follow_link(&mut self, from: &str, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let low = url.to_lowercase();
        if ["http://", "https://", "mailto:"].iter().any(|s| low.starts_with(s)) {
            return cx.open_url(url);
        }
        let part = url.split_once('#').map(|(_, f)| decode(f)).filter(|f| !f.is_empty());
        let target = if url.starts_with('#') { Some(from.to_string()) } else { inside(from, url) };
        let Some(path) = target else { return };
        if path != from {
            let full = self.root.as_ref().map(|r| r.join(&path));
            if !full.is_some_and(|f| f.is_file()) {
                self.notice = Some(format!("{}: {path}", self.t("파일이 없습니다", "File not found")));
                return cx.notify();
            }
            // `Order.java#L20`
            let line = part.as_ref().and_then(|p| p.strip_prefix('L')?.split('-').next()?.parse().ok());
            let line = line.unwrap_or(1);
            self.title = None;
            self.open_file(&Goto { path: path.clone(), line, end_line: line, removed: false }, window, cx);
        }
        let found = self.active.map(|a| &self.codes[a]).filter(|c| c.path == path);
        if let (Some(name), Some(Preview::Markdown { state, goal, .. })) =
            (part, found.and_then(|c| c.preview.as_ref()))
        {
            if state.read(cx).is_parsing() {
                *goal.borrow_mut() = Some(name);
            } else {
                go_to(state, &name, cx);
            }
        }
    }

    // ── 그리기 ──────────────────────────────────────────────

    pub(super) fn preview_body(&self, c: &Code, p: &Preview, cx: &mut Context<Self>) -> AnyElement {
        match p {
            Preview::Svg(p) => self.picture_body(p, cx),
            Preview::Markdown { state, images, .. } => {
                let (root, from, images) = (self.root.clone().unwrap_or_default(), c.path.clone(), images.clone());
                let (view, here, shown) = (cx.weak_entity(), c.path.clone(), state.downgrade());
                let text = TextView::new(state)
                    .selectable(true)
                    .scrollable(true)
                    .image_source(move |url| {
                        let (all, url, state) = (images.clone(), url.to_string(), shown.clone());
                        let file = inside(&from, &url).map(|p| root.join(p));
                        // 인터넷의 그림은 받지 않는다. 문서를 열었다는 것이 밖으로 알려지지 않게 한다.
                        ImageSource::from(move |_: &mut Window, cx: &mut App| {
                            let known = lock(&all).get(&url).map(|p| p.image.clone());
                            let image = known.unwrap_or_else(|| {
                                let stamp = file.as_deref().and_then(stamp);
                                // 없는 파일은 기다리지 않는다.
                                let image = stamp.is_none().then_some(None);
                                lock(&all)
                                    .insert(url.clone(), Inline { file: file.clone(), stamp, image: image.clone() });
                                if let Some(f) = file.clone().filter(|_| image.is_none()) {
                                    fetch(&all, url.clone(), f, state.clone(), cx);
                                }
                                image
                            });
                            image.map(|i| i.ok_or(ImageCacheError::Asset("unreadable".into())))
                        })
                    })
                    .on_link_click(move |url, _, w, cx| {
                        let _ = view.update(cx, |t, cx| t.follow_link(&here, url, w, cx));
                    });
                div().size_full().px_6().py_3().text_size(px(14.)).child(text).into_any_element()
            }
        }
    }

    fn picture_mut(&mut self) -> Option<&mut Picture> {
        match self.active {
            Some(a) => match &mut self.codes[a].preview {
                Some(Preview::Svg(p)) => Some(p),
                _ => None,
            },
            None => self.viewer.as_mut()?.picture.as_mut(),
        }
    }

    fn picture_body(&self, p: &Picture, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let d = match &p.shown {
            Shown::Ready(d) => d,
            Shown::Reading => {
                return v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(Spinner::new().color(muted))
                    .into_any_element();
            }
            Shown::Failed => {
                return v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_color(muted)
                    .child(icon("image-off").size(px(28.)))
                    .child(self.t("읽을 수 없는 그림", "Unreadable image").to_string())
                    .into_any_element();
            }
        };
        let scale = p.scale();
        let (w, h) = (px(d.size.0 as f32 * scale), px(d.size.1 as f32 * scale));
        let room = p.room.get();
        let (known, seen, view) = (p.room.clone(), room, cx.weak_entity());
        let measure = canvas(
            move |b, window, cx| {
                known.set(b.size);
                if b.size != seen {
                    window.defer(cx, move |_, cx| drop(view.update(cx, |_, cx| cx.notify())));
                }
            },
            |_, _, _, _| {},
        );
        // 투명한 곳이 보이게 옅은 바둑판을 깐다.
        let board = checkerboard(cx.theme().foreground.opacity(0.07), 16.);
        let picture = div()
            .flex_none()
            .w(w)
            .h(h)
            .bg(board)
            .child(img(d.image.clone()).id("image").size_full().object_fit(ObjectFit::Fill));
        div()
            .relative()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(measure.absolute().size_full())
            // 자리를 재기 전에는 배율을 모른다.
            .when(room.width > px(0.), |d| {
                d.child(
                    div()
                        .id("picture")
                        .size_full()
                        .overflow_scroll()
                        .track_scroll(&p.scroll)
                        .on_scroll(cx.listener(|t, e: &ScrollEvent, _, cx| {
                            let y = f32::from(e.delta.pixel_delta(px(20.)).y);
                            if e.modifiers.secondary(cx) && y != 0. {
                                cx.stop_propagation();
                                if let Some(p) = t.picture_mut() {
                                    let to = (p.scale() * (y / 200.).exp()).clamp(ZOOMS[0], ZOOMS[13]);
                                    p.zoom_to(to, Some(e.position));
                                }
                                cx.notify();
                            }
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(room.width.max(w + px(PAD * 2.)))
                                .h(room.height.max(h + px(PAD * 2.)))
                                .child(picture),
                        ),
                )
            })
            .into_any_element()
    }

    /// 배율 단추
    pub(super) fn zoom_bar(&self, p: &Picture, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !matches!(p.shown, Shown::Ready(_)) {
            return None;
        }
        let l = self.lang;
        let scale = p.scale();
        let percent = if scale < 0.1 { format!("{:.1}%", scale * 100.) } else { format!("{:.0}%", scale * 100.) };
        let button = |id: &'static str, picture: &str, tip: &str| {
            Button::new(id)
                .accessibility_label(tip.to_string())
                .ghost()
                .xsmall()
                .icon(icon(picture).size(px(13.)))
                .tooltip(tip.to_string())
        };
        let act = |f: fn(&mut Picture)| {
            cx.listener(move |t: &mut Self, _: &ClickEvent, _, cx| {
                if let Some(p) = t.picture_mut() {
                    f(p);
                }
                cx.notify();
            })
        };
        Some(
            h_flex()
                .flex_none()
                .gap_0p5()
                .items_center()
                .child(button("zoom-out", "zoom-out", l.pick("축소", "Zoom out")).on_click(act(|p| p.step(false))))
                .child(
                    Button::new("zoom-actual")
                        .ghost()
                        .xsmall()
                        .min_w(px(50.))
                        .label(percent)
                        .tooltip(l.pick("실제 크기", "Actual size").to_string())
                        .on_click(act(|p| p.zoom_to(1., None))),
                )
                .child(button("zoom-in", "zoom-in", l.pick("확대", "Zoom in")).on_click(act(|p| p.step(true))))
                .child(
                    button("zoom-fit", "maximize", l.pick("창에 맞추기", "Fit"))
                        .selected(p.zoom.is_none())
                        .on_click(act(|p| p.zoom = None)),
                )
                .into_any_element(),
        )
    }

    /// 그림의 크기와 형식
    pub(super) fn picture_facts(p: &Picture) -> Option<String> {
        let Shown::Ready(d) = &p.shown else { return None };
        let more = if d.frames > 1 { format!(" ×{}", d.frames) } else { String::new() };
        Some(format!("{} × {}   {}{more}", d.size.0, d.size.1, d.format))
    }

    pub(super) fn viewer_pane(&self, v: &Viewer, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let name = v.path.rsplit('/').next().unwrap_or(&v.path).to_string();
        let (picture, tone) = look::file(&name);
        let status = self.title.as_ref().and_then(|t| t.status);
        let size = v.stamp.map(|s| bytes(s.0)).unwrap_or_default();
        let facts = match v.picture.as_ref().and_then(Self::picture_facts) {
            Some(f) => format!("{f}   {size}"),
            None => size,
        };
        let (view, path) = (cx.entity(), v.path.clone());
        let more = Button::new("more")
            .ghost()
            .xsmall()
            .icon(IconName::Ellipsis)
            .tooltip(l.pick("더 보기", "More"))
            .dropdown_menu(move |menu, window, cx| {
                let menu = menu::git_items(&view, menu, &path, None, window, cx).separator();
                menu::file_items(&view, menu, &path, None, cx)
            });
        let head = v_flex()
            .px_3()
            .py_2()
            .gap_1()
            .bg(cx.theme().sidebar)
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_2()
                    .h(px(24.))
                    .items_center()
                    .child(icon(picture).size(px(15.)).flex_none().text_color(tone.color(cx)))
                    .child(div().min_w_0().truncate().font_semibold().child(name.clone()))
                    .children(status.map(|s| look::status_chip(l, s, cx)))
                    .child(div().flex_1())
                    .children(v.picture.as_ref().and_then(|p| self.zoom_bar(p, cx)))
                    .child(more),
            )
            .child(
                h_flex()
                    .gap_2()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(div().flex_1().min_w_0().truncate().child(v.path.clone()))
                    .child(div().flex_none().child(facts)),
            );
        let body = match &v.picture {
            Some(p) if !matches!(p.shown, Shown::Failed) => self.picture_body(p, cx),
            broken => {
                let (picture, tone) = if broken.is_some() { ("image-off", Tone::Gray) } else { (picture, tone) };
                let full = self.root.as_ref().map(|r| menu::native(&r.join(&v.path)));
                let other = full.clone().filter(|_| !runs(&v.path));
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(icon(picture).size(px(36.)).text_color(tone.color(cx).opacity(0.7)))
                    .child(div().font_semibold().child(name))
                    .child(
                        h_flex()
                            .gap_2()
                            .children(other.map(|f| {
                                Button::new("open-outside")
                                    .outline()
                                    .small()
                                    .icon(icon("external-link").size(px(13.)))
                                    .label(menu::open_outside(l))
                                    .on_click(move |_, _, cx| cx.open_with_system(&f))
                            }))
                            .children(full.map(|f| {
                                Button::new("reveal")
                                    .outline()
                                    .small()
                                    .icon(icon("folder-open").size(px(13.)))
                                    .label(menu::reveal(l))
                                    .on_click(move |_, _, cx| cx.reveal_path(&f))
                            })),
                    )
                    .into_any_element()
            }
        };
        v_flex()
            .size_full()
            .child(head)
            .children(self.banners(cx))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    /// 코드, 나란히, 미리보기, 비교를 고르는 단추. 미리보기가 없는 파일은 `view_switch`를 쓴다
    pub(super) fn preview_switch(&self, c: &Code, cx: &mut Context<Self>) -> Option<AnyElement> {
        c.preview.as_ref()?;
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let all = [
            (View::Code, "file-code", l.pick("코드", "Code")),
            (View::Split, "columns-2", l.pick("코드와 미리보기", "Code and preview")),
            (View::Preview, "eye", l.pick("미리보기", "Preview")),
        ];
        let n = c.marks.lines.borrow().len();
        let diff = l.pick("변경 비교", "Compare");
        let keys = self.key_context();
        let choice = |id: &'static str, name: &'static str, on: bool, picture: &str, tone: Tone| {
            h_flex()
                .id(id)
                .role(Role::Button)
                .aria_label(name)
                .px_1p5()
                .h(px(20.))
                .gap_1()
                .items_center()
                .rounded(px(4.))
                .when(on, |d| d.bg(cx.theme().tab_active))
                .child(icon(picture).size(px(13.)).text_color(if on || tone == Tone::Orange {
                    tone.color(cx)
                } else {
                    muted
                }))
        };
        Some(
            h_flex()
                .id("preview-switch")
                .flex_none()
                .p_0p5()
                .gap_0p5()
                .rounded(px(6.))
                .bg(cx.theme().tab_bar_segmented)
                .children(all.into_iter().map(|(v, picture, name)| {
                    choice(picture, name, !c.show_diff && c.view == v, picture, Tone::Blue)
                        .cursor_pointer()
                        .tooltip(move |w, cx| Tooltip::new(name).build(w, cx))
                        .on_click(cx.listener(move |t, _, _, cx| t.set_view(v, cx)))
                }))
                // 바뀐 것이 없으면 비교할 것도 없다.
                .when(n > 0 || c.show_diff, |d| {
                    d.child(
                        choice("git-compare", diff, c.show_diff, "git-compare", Tone::Orange)
                            .cursor_pointer()
                            .when(n > 0, |d| {
                                d.child(
                                    div().text_size(px(11.)).text_color(Tone::Orange.color(cx)).child(n.to_string()),
                                )
                            })
                            .tooltip(move |w, cx| Tooltip::new(diff).action(&ToggleDiff, Some(&keys)).build(w, cx))
                            .on_click(cx.listener(|t, _, w, cx| t.toggle_diff(&ToggleDiff, w, cx))),
                    )
                })
                .into_any_element(),
        )
    }
}

fn go_to(state: &Entity<TextViewState>, name: &str, cx: &mut App) {
    state.update(cx, |s, cx| {
        let shown = s.rendered_text();
        let found = headings(shown.source()).into_iter().find(|(n, _)| *n == name.to_lowercase());
        if let Some(r) = found.and_then(|(_, at)| shown.range_for_source(at)) {
            // 부품은 되도록 조금만 옮긴다. 끝에서 거슬러 올라오게 하면 제목이 맨 위에 온다.
            let list = s.list_state();
            list.scroll_to(ListOffset { item_ix: list.item_count(), offset_in_item: px(0.) });
            let _ = s.reveal_range(r.start..r.start, cx);
        }
    });
}

#[cfg(test)]
mod tests {
    // `gpui_kit::test`가 기본 `#[test]`를 가리지 않게 필요한 것만 가져온다.
    use super::{Shape, headings, inside, moving, runs, shape};

    #[test]
    fn links_stay_inside_the_project() {
        let at = |url: &str| inside("docs/guide/a.md", url);
        assert_eq!(at("img/x.png").as_deref(), Some("docs/guide/img/x.png"));
        assert_eq!(at("../b%20c.md#part").as_deref(), Some("docs/b c.md"));
        assert_eq!(at("/README.md?raw=true").as_deref(), Some("README.md"));
        assert_eq!(at("./%ED%95%9C.png").as_deref(), Some("docs/guide/한.png"));
        for url in [
            "../../../etc/passwd",
            "/../x",
            "https://a.b/c.png",
            "file:///etc/passwd",
            "C:/x.png",
            "\\\\server\\share\\x.png",
            "%5C%5Cserver%5Cx.png",
            "..%2F..%2F..%2Fx",
            "",
            "#part",
        ] {
            assert_eq!(at(url), None, "{url}");
        }
        // `//서버/공유`는 저장소 안의 폴더로 본다. Windows의 공유 폴더로 나가지 않는다.
        assert_eq!(at("//server/share/x.png").as_deref(), Some("server/share/x.png"));
    }

    #[test]
    fn heading_names_match_github() {
        let text = "# 실행 방법\n## What's `new`?\n```\n# not this\n```\n## [A](x) B\n## A B ##\n#hash\n";
        let found = headings(text);
        let names: Vec<&str> = found.iter().map(|h| h.0.as_str()).collect();
        assert_eq!(names, ["실행-방법", "whats-new", "a-b", "a-b-1"]);
        assert_eq!(&text[found[1].1.clone()], "What's `new`?");
    }

    #[test]
    fn shapes() {
        assert_eq!(shape("a/README.MD"), Some(Shape::Markdown));
        assert_eq!(shape("a.b/logo.svg"), Some(Shape::Svg));
        assert_eq!(shape("x.JPG"), Some(Shape::Picture));
        assert_eq!((shape("png"), shape("a.md/x")), (None, None));
        assert!(runs("a/x.BAT") && runs("lib/a.jar") && !runs("a.pdf") && !runs("exe"));
    }

    #[test]
    fn scenes_are_counted_without_decoding() {
        let mut gif = vec![];
        {
            let mut e = image::codecs::gif::GifEncoder::new(&mut gif);
            let scene = |c: u8| image::Frame::new(image::RgbaImage::from_pixel(300, 20, image::Rgba([c, 0, 0, 255])));
            e.encode_frames((0..5).map(|i| scene(i * 40))).unwrap();
        }
        assert_eq!(moving(&gif), Some((300, 20, 5)));
        // 잘린 파일에서도 멈춘다.
        assert_eq!(moving(&gif[..gif.len() / 2]).map(|m| (m.0, m.1)), Some((300, 20)));
        assert_eq!(moving(b"GIF89a"), None);
        assert_eq!(moving(b"RIFF\x10\0\0\0WEBPVP8L\x04\0\0\0abcd"), None);
        let webp = b"RIFF\x2e\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0\x63\0\0\x31\0\0ANMF\x01\0\0\0a\0ANMF\0\0\0\0";
        assert_eq!(moving(webp), Some((100, 50, 2)));
    }
}
