//! 패널의 자리. 가로나 세로로 나눈 칸을 겹쳐 담는다. 화면 코드와 떨어져 있어 그대로 테스트한다.
//!
//! 어떤 패널이든 다른 패널의 왼쪽, 오른쪽, 위, 아래나 화면의 끝에 둘 수 있다.

use gpui_kit::{Axis, Bounds, Pixels, Point, point, px, size};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pane {
    /// 변경, 구조, 파일, 히스토리
    List,
    Source,
    /// 실행, 에이전트, 터미널
    Commands,
    /// 호출 순서와 변수. 멈췄을 때만 나온다
    Debug,
}

const ALL: [Pane; 4] = [Pane::List, Pane::Source, Pane::Commands, Pane::Debug];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

    pub fn axis(self) -> Axis {
        if matches!(self, Side::Left | Side::Right) { Axis::Horizontal } else { Axis::Vertical }
    }

    fn first(self) -> bool {
        matches!(self, Side::Left | Side::Top)
    }
}

/// 어디 옆에 둘까
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Beside {
    /// 화면 전체의 끝
    Edge,
    Pane(Pane),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Pane(Pane),
    /// 왼쪽에서 오른쪽으로
    Row(Vec<Part>),
    /// 위에서 아래로
    Column(Vec<Part>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub what: Place,
    /// 나눈 방향의 크기. 사용자가 끌어서 맞춘 값이고, 없으면 처음 크기를 쓴다
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
}

impl From<Place> for Part {
    fn from(what: Place) -> Self {
        Part { what, size: None }
    }
}

impl From<Pane> for Part {
    fn from(p: Pane) -> Self {
        Place::Pane(p).into()
    }
}

impl Default for Place {
    /// 목록 | 소스(아래에 디버그) | 실행
    fn default() -> Self {
        let source = Place::Column(vec![Pane::Source.into(), Pane::Debug.into()]);
        Place::Row(vec![Pane::List.into(), source.into(), Pane::Commands.into()])
    }
}

impl Place {
    /// 목록 | 소스 위, 실행 아래
    pub fn runs_below() -> Self {
        let mut p = Self::default();
        p.put(Pane::Commands, Beside::Pane(Pane::Source), Side::Bottom);
        p
    }

    /// 실행 | 소스 | 목록
    pub fn mirrored() -> Self {
        let mut p = Self::default();
        p.put(Pane::List, Beside::Edge, Side::Right);
        p.put(Pane::Commands, Beside::Edge, Side::Left);
        p
    }

    /// 나눈 방향과 칸들
    pub fn split(&self) -> Option<(Axis, &[Part])> {
        match self {
            Place::Pane(_) => None,
            Place::Row(v) => Some((Axis::Horizontal, v)),
            Place::Column(v) => Some((Axis::Vertical, v)),
        }
    }

    fn parts_mut(&mut self) -> &mut [Part] {
        match self {
            Place::Pane(_) => &mut [],
            Place::Row(v) | Place::Column(v) => v,
        }
    }

    fn new(axis: Axis, v: Vec<Part>) -> Self {
        if axis == Axis::Horizontal { Place::Row(v) } else { Place::Column(v) }
    }

    pub fn panes(&self) -> Vec<Pane> {
        match self {
            Place::Pane(p) => vec![*p],
            Place::Row(v) | Place::Column(v) => v.iter().flat_map(|p| p.what.panes()).collect(),
        }
    }

    /// 크기를 뺀 모양이 같은가
    pub fn same_shape(&self, o: &Place) -> bool {
        match (self.split(), o.split()) {
            (None, None) => self == o,
            (Some((a, v)), Some((b, w))) => {
                a == b && v.len() == w.len() && v.iter().zip(w).all(|(x, y)| x.what.same_shape(&y.what))
            }
            _ => false,
        }
    }

    /// 화면의 어느 끝을 혼자 차지하고 있나
    pub fn edge_of(&self, p: Pane) -> Option<Side> {
        let (axis, v) = self.split()?;
        let own = |x: Option<&Part>| x.is_some_and(|x| x.what == Place::Pane(p));
        let sides = if axis == Axis::Horizontal { [Side::Left, Side::Right] } else { [Side::Top, Side::Bottom] };
        if own(v.first()) { Some(sides[0]) } else { own(v.last()).then_some(sides[1]) }
    }

    /// 이보다 작으면 쓸 수 없는 크기
    pub fn least(&self, axis: Axis) -> f32 {
        match (self, self.split()) {
            (Place::Pane(p), _) => match (p, axis) {
                (Pane::List, Axis::Horizontal) => 180.,
                (Pane::Source, Axis::Horizontal) => 200.,
                (Pane::Commands, Axis::Horizontal) => 220.,
                (Pane::Debug, Axis::Horizontal) => 160.,
                (Pane::List, _) => 100.,
                (Pane::Source, _) => 110.,
                (Pane::Commands, _) => 120.,
                (Pane::Debug, _) => 90.,
            },
            (_, Some((a, v))) if a == axis => v.iter().map(|x| x.what.least(axis)).sum(),
            (_, Some((_, v))) => v.iter().map(|x| x.what.least(axis)).fold(0., f32::max),
            _ => 0.,
        }
    }

    /// 아직 크기를 맞추지 않은 칸의 처음 크기. `room`은 창의 크기
    pub fn first_size(&self, axis: Axis, room: f32) -> f32 {
        match (self, axis) {
            (Place::Pane(Pane::List), Axis::Horizontal) => 420.,
            (Place::Pane(Pane::Commands), Axis::Horizontal) => room * 0.354,
            (Place::Pane(Pane::Debug), Axis::Horizontal) => 340.,
            (Place::Pane(_), _) => 270.,
            _ => self.panes().into_iter().map(|p| Place::Pane(p).first_size(axis, room)).fold(0., f32::max),
        }
    }

    pub fn has(&self, p: Pane) -> bool {
        self.panes().contains(&p)
    }

    /// 파일을 손으로 고쳤거나 다른 판이 적었어도 패널이 사라지거나 겹치지 않게 한다.
    pub fn checked(self) -> Self {
        let mut all = self.panes();
        all.sort_by_key(|p| *p as u8);
        if all == ALL { tidy(self) } else { Self::default() }
    }

    /// `p`를 `beside`의 `side` 쪽으로 옮긴다.
    pub fn put(&mut self, p: Pane, beside: Beside, side: Side) {
        if beside == Beside::Pane(p) {
            return;
        }
        // 왼쪽에서 오른쪽으로처럼 같은 방향으로 옮기면 맞춰 둔 크기를 그대로 쓴다.
        let size = self.size_of(p).filter(|(axis, _)| *axis == side.axis()).map(|(_, s)| s);
        let new = Part { what: Place::Pane(p), size };
        let Some(mut rest) = without(std::mem::take(self), p) else { return };
        match beside {
            Beside::Edge => rest = Place::new(side.axis(), order(side, new, rest.into())),
            Beside::Pane(at) => insert(&mut rest, new, at, side),
        }
        *self = tidy(rest);
    }

    fn size_of(&self, p: Pane) -> Option<(Axis, f32)> {
        let (axis, v) = self.split()?;
        let x = v.iter().find(|x| x.what.has(p))?;
        if x.what == Place::Pane(p) { Some((axis, x.size?)) } else { x.what.size_of(p) }
    }

    /// 나눈 칸의 크기를 적어 둔다. `path`는 위에서부터 몇 번째 칸인지다.
    pub fn resize(&mut self, path: &[usize], ix: usize, size: f32) {
        let mut at = self;
        for i in path {
            let Some(p) = at.parts_mut().get_mut(*i) else { return };
            at = &mut p.what;
        }
        if let Some(p) = at.parts_mut().get_mut(ix) {
            p.size = Some(size);
        }
    }
}

fn order(side: Side, new: Part, old: Part) -> Vec<Part> {
    if side.first() { vec![new, old] } else { vec![old, new] }
}

fn without(at: Place, p: Pane) -> Option<Place> {
    let Some((axis, _)) = at.split() else { return (at != Place::Pane(p)).then_some(at) };
    let (Place::Row(v) | Place::Column(v)) = at else { return None };
    let v: Vec<Part> = v.into_iter().filter_map(|x| Some(Part { what: without(x.what, p)?, size: x.size })).collect();
    (!v.is_empty()).then(|| Place::new(axis, v))
}

fn insert(place: &mut Place, new: Part, at: Pane, side: Side) {
    if *place == Place::Pane(at) {
        *place = Place::new(side.axis(), order(side, new, at.into()));
        return;
    }
    if let Some(x) = place.parts_mut().iter_mut().find(|x| x.what.has(at)) {
        insert(&mut x.what, new, at, side);
    }
}

/// 하나만 든 칸은 벗기고, 같은 방향으로 겹친 칸은 편다.
fn tidy(at: Place) -> Place {
    let Some((axis, _)) = at.split() else { return at };
    let (Place::Row(v) | Place::Column(v)) = at else { return at };
    let mut out: Vec<Part> = vec![];
    for x in v {
        let what = tidy(x.what);
        match what {
            Place::Row(v) if axis == Axis::Horizontal => out.extend(v),
            Place::Column(v) if axis == Axis::Vertical => out.extend(v),
            what => out.push(Part { what, size: x.size }),
        }
    }
    if out.len() == 1 { out.remove(0).what } else { Place::new(axis, out) }
}

/// 끌어다 놓을 자리
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    pub beside: Beside,
    pub side: Side,
    /// 놓으면 차지할 자리. 미리 칠해 보여준다
    pub area: Bounds<Pixels>,
}

/// 화면의 끝으로 보는 폭
const EDGE: f32 = 26.;

/// 마우스가 있는 곳에서 가장 가까운 쪽을 고른다. 화면 끝이면 전체의 끝, 패널 위면 그 패널의 옆이다.
pub fn drop_at(
    at: Point<Pixels>,
    body: Bounds<Pixels>,
    panes: &[(Pane, Bounds<Pixels>)],
    moving: Pane,
) -> Option<Landing> {
    if !body.contains(&at) {
        return None;
    }
    let near = |b: Bounds<Pixels>| {
        let (w, h) = (f32::from(b.size.width).max(1.), f32::from(b.size.height).max(1.));
        let (x, y) = (f32::from(at.x - b.origin.x), f32::from(at.y - b.origin.y));
        [(Side::Left, x, w), (Side::Right, w - x, w), (Side::Top, y, h), (Side::Bottom, h - y, h)]
    };
    let edge = near(body).into_iter().filter(|(_, d, _)| *d < EDGE).min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((side, ..)) = edge {
        return Some(Landing { beside: Beside::Edge, side, area: part_of(body, side, 0.3) });
    }
    let (pane, b) = panes.iter().find(|(p, b)| *p != moving && b.contains(&at))?;
    let (side, ..) = near(*b).into_iter().min_by(|a, b| (a.1 / a.2).total_cmp(&(b.1 / b.2)))?;
    Some(Landing { beside: Beside::Pane(*pane), side, area: part_of(*b, side, 0.5) })
}

fn part_of(b: Bounds<Pixels>, side: Side, share: f32) -> Bounds<Pixels> {
    let (w, h) = (b.size.width, b.size.height);
    let (dx, dy) = (w * share, h * share);
    match side {
        Side::Left => Bounds::new(b.origin, size(dx, h)),
        Side::Right => Bounds::new(b.origin + point(w - dx, px(0.)), size(dx, h)),
        Side::Top => Bounds::new(b.origin, size(w, dy)),
        Side::Bottom => Bounds::new(b.origin + point(px(0.), h - dy), size(w, dy)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Pane::*;

    /// `[..]`는 가로, `(..)`는 세로
    fn show(p: &Place) -> String {
        let all = |v: &[Part]| v.iter().map(|x| show(&x.what)).collect::<Vec<_>>().join(" ");
        match p {
            Place::Pane(p) => format!("{p:?}"),
            Place::Row(v) => format!("[{}]", all(v)),
            Place::Column(v) => format!("({})", all(v)),
        }
    }

    #[test]
    fn moves_to_any_side() {
        let start = Place::default();
        assert_eq!(show(&start), "[List (Source Debug) Commands]");
        let go = |p: Pane, at: Beside, side: Side| {
            let mut x = Place::default();
            x.put(p, at, side);
            show(&x)
        };
        assert_eq!(go(Commands, Beside::Edge, Side::Bottom), "([List (Source Debug)] Commands)");
        assert_eq!(go(Commands, Beside::Edge, Side::Left), "[Commands List (Source Debug)]");
        assert_eq!(go(Commands, Beside::Pane(Source), Side::Bottom), "[List (Source Commands Debug)]");
        assert_eq!(go(Commands, Beside::Pane(List), Side::Bottom), "[(List Commands) (Source Debug)]");
        assert_eq!(go(Commands, Beside::Pane(Source), Side::Right), "[List ([Source Commands] Debug)]");
        assert_eq!(go(List, Beside::Edge, Side::Top), "(List [(Source Debug) Commands])");
        assert_eq!(go(Debug, Beside::Edge, Side::Right), "[List Source Commands Debug]");
        assert_eq!(go(List, Beside::Pane(List), Side::Top), show(&start), "자기 옆으로는 옮길 수 없다");
        assert_eq!(show(&Place::runs_below()), "[List (Source Commands Debug)]");
        assert_eq!(show(&Place::mirrored()), "[Commands (Source Debug) List]");
        assert_eq!((start.edge_of(List), start.edge_of(Commands)), (Some(Side::Left), Some(Side::Right)));
        assert_eq!((start.edge_of(Source), start.edge_of(Debug)), (None, None));
    }

    #[test]
    fn never_loses_a_pane() {
        let mut x = Place::default();
        // 어떤 차례로 옮겨도 네 패널이 하나씩 있다.
        let mut n = 7u32;
        for _ in 0..2000 {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let k = (n >> 8) as usize;
            let beside = if k % 5 == 4 { Beside::Edge } else { Beside::Pane(ALL[k % 5]) };
            x.put(ALL[(k / 5) % 4], beside, Side::ALL[(k / 20) % 4]);
            let mut all = x.panes();
            all.sort_by_key(|p| *p as u8);
            assert_eq!(all, ALL);
            assert_eq!(x.clone().checked(), x);
        }
    }

    #[test]
    fn keeps_sizes_and_survives_bad_files() {
        let mut x = Place::default();
        x.resize(&[], 0, 300.);
        x.resize(&[1], 1, 222.);
        x.resize(&[9], 1, 1.);
        let s = serde_json::to_string(&x).unwrap();
        let back: Place = serde_json::from_str(&s).unwrap();
        assert_eq!(back.clone().checked(), x);
        assert!(x.same_shape(&Place::default()) && !x.same_shape(&Place::mirrored()));
        x.put(Commands, Beside::Edge, Side::Left);
        assert_eq!(x.split().unwrap().1[1].size, Some(300.), "옮기지 않은 패널의 크기는 그대로다: {s}");
        x.put(List, Beside::Edge, Side::Right);
        assert_eq!(x.split().unwrap().1[2].size, Some(300.), "같은 방향이면 옮긴 패널의 크기도 그대로다");
        x.put(List, Beside::Edge, Side::Top);
        assert_eq!(x.split().unwrap().1[0].size, None);
        let twice = Place::Row(vec![List.into(), List.into(), Source.into(), Debug.into()]);
        assert_eq!(twice.checked(), Place::default());
        assert_eq!(Place::Pane(Source).checked(), Place::default());
    }

    #[test]
    fn finds_the_side_under_the_pointer() {
        let b = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        let body = b(0., 30., 1000., 600.);
        let panes = [(List, b(0., 30., 300., 600.)), (Source, b(300., 30., 700., 600.))];
        let at = |x: f32, y: f32, p| drop_at(point(px(x), px(y)), body, &panes, p).map(|d| (d.beside, d.side));
        assert_eq!(at(5., 300., Commands), Some((Beside::Edge, Side::Left)));
        assert_eq!(at(500., 625., Commands), Some((Beside::Edge, Side::Bottom)));
        assert_eq!(at(650., 560., Commands), Some((Beside::Pane(Source), Side::Bottom)));
        assert_eq!(at(330., 330., Commands), Some((Beside::Pane(Source), Side::Left)));
        assert_eq!(at(150., 100., Commands), Some((Beside::Pane(List), Side::Top)));
        assert_eq!(at(150., 300., List), None, "자기 자리");
        assert_eq!(at(500., 10., Commands), None, "제목 줄");
        let d = drop_at(point(px(650.), px(560.)), body, &panes, Commands).unwrap();
        assert_eq!(d.area, b(300., 330., 700., 300.));
    }
}
