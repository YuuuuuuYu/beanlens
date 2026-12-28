//! 패널을 배치대로 그리고, 끌거나 메뉴로 옮긴다.

use super::*;
use gpui_kit::component::menu::PopupMenu;
use look::icon;
use std::cell::Cell;
use std::time::Instant;

/// 화면에 그려진 자리. 창 왼쪽 위에서 센다
#[derive(Clone, Default)]
pub(super) struct Spots {
    body: Rc<Cell<Bounds<Pixels>>>,
    panes: Rc<RefCell<HashMap<Pane, Bounds<Pixels>>>>,
}

pub(super) struct GripMenu {
    pane: Pane,
    menu: Entity<PopupMenu>,
    _closed: Subscription,
}

/// 끌고 있는 패널
struct Held {
    name: SharedString,
    picture: &'static str,
}

/// 무엇을 끄는지는 `moving`에 있다. 이것은 다른 끌기(크기 조절 등)와 구분하는 표다
#[derive(Clone, Copy)]
struct Carry;

impl Render for Held {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        h_flex()
            .px_2()
            .h(px(28.))
            .gap_1p5()
            .items_center()
            .rounded(t.radius)
            .border_1()
            .border_color(t.primary)
            .bg(t.background)
            .text_color(t.foreground)
            .text_size(px(12.5))
            .shadow_md()
            .child(icon(self.picture).size(px(13.)).text_color(t.primary))
            .child(self.name.clone())
    }
}

fn name(l: Lang, p: Pane) -> &'static str {
    match p {
        Pane::List => l.pick("목록", "List"),
        Pane::Source => l.pick("소스", "Source"),
        Pane::Commands => l.pick("실행과 에이전트", "Runs and agents"),
        Pane::Debug => l.pick("디버그", "Debug"),
    }
}

fn picture(p: Pane) -> &'static str {
    match p {
        Pane::List => "list-tree",
        Pane::Source => "file-code",
        Pane::Commands => "terminal",
        Pane::Debug => "debug",
    }
}

fn side_name(l: Lang, s: Side) -> &'static str {
    match s {
        Side::Left => l.pick("왼쪽", "Left"),
        Side::Right => l.pick("오른쪽", "Right"),
        Side::Top => l.pick("위", "Top"),
        Side::Bottom => l.pick("아래", "Bottom"),
    }
}

/// 자주 쓰는 배치
pub(super) fn presets(view: &Entity<Workspace>, mut menu: PopupMenu, cx: &App) -> PopupMenu {
    let this = view.read(cx);
    let l = this.lang;
    let all = [
        (l.pick("목록 | 소스 | 실행 (기본)", "List | Source | Runs (default)"), Place::default()),
        (l.pick("목록 | 소스, 그 아래 실행", "List | Source, runs below it"), Place::runs_below()),
        (l.pick("실행 | 소스 | 목록", "Runs | Source | List"), Place::mirrored()),
    ];
    for (name, place) in all {
        let view = view.clone();
        let on = this.settings.panes.same_shape(&place);
        menu = menu.item(PopupMenuItem::new(name).checked(on).on_click(move |_, _, cx| {
            view.update(cx, |t, cx| t.place(place.clone(), cx));
        }));
    }
    menu.separator()
        .label(l.pick("패널 머리의 점 여섯 개를 끌면 어디로든 옮깁니다", "Drag the six dots on a panel to move it"))
}

impl Workspace {
    fn place(&mut self, p: Place, cx: &mut Context<Self>) {
        self.settings.panes = p;
        self.settings.save();
        cx.notify();
    }

    pub(super) fn move_pane(&mut self, p: Pane, beside: Beside, side: Side, cx: &mut Context<Self>) {
        let mut all = self.settings.panes.clone();
        all.put(p, beside, side);
        self.place(all, cx);
    }

    fn shown(&self) -> Vec<Pane> {
        let mut v = match self.settings.layout {
            Layout::Command => return vec![Pane::Commands],
            Layout::Source => vec![Pane::List, Pane::Source],
            Layout::Split => vec![Pane::List, Pane::Source, Pane::Commands],
        };
        if self.stopped() {
            v.push(Pane::Debug);
        }
        v
    }

    #[cfg(test)]
    pub(super) fn spot(&self, p: Pane) -> Option<Bounds<Pixels>> {
        self.spots.panes.borrow().get(&p).copied()
    }

    /// 옆으로 넓은 자리인가. 위나 아래에 두면 그렇다
    pub(super) fn is_wide(&self, p: Pane) -> bool {
        self.spots.panes.borrow().get(&p).is_some_and(|b| b.size.width > b.size.height * 1.5)
    }

    /// 세로로 긴 자리인가
    pub(super) fn is_tall(&self, p: Pane) -> bool {
        self.spots.panes.borrow().get(&p).is_some_and(|b| b.size.height > b.size.width * 1.1)
    }

    pub(super) fn panes(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // 놓지 않고 끝난 끌기
        if !cx.has_active_drag() {
            self.moving = None;
        }
        let shown = self.shown();
        self.spots.panes.borrow_mut().retain(|p, _| shown.contains(p));
        let place = self.settings.panes.clone();
        let body = self.spots.body.clone();
        div()
            .relative()
            .size_full()
            .child(canvas(move |b, _, _| body.set(b), |_, _, _, _| {}).absolute().size_full())
            .children(self.panes_in(&place, &[], &shown, window, cx))
            .into_any_element()
    }

    fn panes_in(
        &self,
        at: &Place,
        path: &[usize],
        shown: &[Pane],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (axis, parts) = match (at, at.split()) {
            (Place::Pane(p), _) => return shown.contains(p).then(|| self.pane(*p, cx)),
            (_, split) => split?,
        };
        let room = window.viewport_size();
        let room = f32::from(if axis == Axis::Horizontal { room.width } else { room.height });
        let seen = |p: &Place| p.panes().into_iter().filter(|p| shown.contains(p)).collect::<Vec<_>>();
        let inside: Vec<(usize, Vec<Pane>)> =
            parts.iter().enumerate().map(|(i, p)| (i, seen(&p.what))).filter(|(_, v)| !v.is_empty()).collect();
        let below = |i: usize| path.iter().copied().chain([i]).collect::<Vec<_>>();
        if let [(i, _)] = inside[..] {
            return self.panes_in(&parts[i].what, &below(i), shown, window, cx);
        }
        // 남는 자리는 소스가 갖는다. 소스가 없으면 마지막 칸이 갖는다.
        let loose = inside.iter().position(|(_, v)| v.contains(&Pane::Source)).unwrap_or(inside.len().checked_sub(1)?);
        // 모양이 바뀌면 이름도 바뀌어, 앞 배치의 크기를 물려받지 않는다.
        let id = format!("split-{path:?}-{axis:?}-{inside:?}");
        let size_of = |i: usize| parts[i].size.unwrap_or_else(|| parts[i].what.first_size(axis, room));
        // 막 옮겨 크기를 맞추지 않은 패널이 있으면, 소스가 너무 좁아지지 않게 모두 조금씩 줄인다.
        let sized = inside.iter().enumerate().filter(|(n, _)| *n != loose).map(|(_, (i, _))| *i);
        let (total, new) = sized.fold((0., false), |(t, new), i| (t + size_of(i), new || parts[i].size.is_none()));
        let squeeze = if new && total > room * 0.65 { room * 0.65 / total } else { 1. };
        let mut group = if axis == Axis::Horizontal { h_resizable(id) } else { v_resizable(id) };
        for (n, (i, _)) in inside.iter().enumerate() {
            let part = &parts[*i];
            let least = part.what.least(axis);
            let child = self.panes_in(&part.what, &below(*i), shown, window, cx)?;
            let mut panel = resizable_panel().size_range(px(least)..Pixels::MAX).child(child);
            if n != loose {
                panel = panel.size(px((size_of(*i) * squeeze).min(room * 0.6).max(least)));
            }
            group = group.child(panel);
        }
        let (view, path) = (cx.weak_entity(), path.to_vec());
        let sized: Vec<(usize, usize)> =
            inside.iter().enumerate().filter(|(n, _)| *n != loose).map(|(n, (i, _))| (n, *i)).collect();
        Some(
            group
                .on_resize(move |state, _, cx| {
                    let sizes = state.read(cx).sizes().clone();
                    let _ = view.update(cx, |t, _| {
                        for (n, i) in &sized {
                            if let Some(s) = sizes.get(*n) {
                                t.settings.panes.resize(&path, *i, f32::from(*s).round());
                            }
                        }
                        t.settings.save();
                    });
                })
                .into_any_element(),
        )
    }

    fn pane(&self, p: Pane, cx: &mut Context<Self>) -> AnyElement {
        let inner = match p {
            Pane::List => self.nav(cx),
            Pane::Source => self.source(cx),
            Pane::Commands => self.commands(cx),
            Pane::Debug => v_flex()
                .size_full()
                .bg(cx.theme().sidebar)
                .children(self.debug_bar(cx))
                .child(div().flex_1().min_h_0().children(self.debug_panel(cx)))
                .into_any_element(),
        };
        let (spots, view) = (self.spots.clone(), cx.weak_entity());
        let shape = (self.is_wide(p), self.is_tall(p));
        let watch = canvas(
            move |b, window, cx| {
                spots.panes.borrow_mut().insert(p, b);
                // 넓은 자리와 좁은 자리의 모양이 다르다. 바뀌었으면 한 번 더 그린다.
                window.defer(cx, move |_, cx| {
                    let _ = view.update(cx, |t, cx| {
                        if (t.is_wide(p), t.is_tall(p)) != shape {
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        );
        div().relative().size_full().child(watch.absolute().size_full()).child(inner).into_any_element()
    }

    /// 패널을 옮기는 손잡이. 끌면 옮기고, 누르면 자리를 고른다.
    pub(super) fn grip(&self, p: Pane, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let l = self.lang;
        let view = cx.entity();
        let id = match p {
            Pane::List => "grip-list",
            Pane::Source => "grip-source",
            Pane::Commands => "grip-commands",
            Pane::Debug => "grip-debug",
        };
        // 그림만 있는 단추라, 화면을 읽어 주는 프로그램에 이름을 알려 준다.
        let label = match l {
            Lang::Ko => format!("{} 패널 옮기기", name(l, p)),
            Lang::En => format!("Move {}", name(l, p)),
        };
        let mut grip = Button::new(id)
            .accessibility_label(label)
            .ghost()
            .xsmall()
            .flex_none()
            .cursor_grab()
            .icon(icon("grip-vertical").size(px(13.)).text_color(cx.theme().muted_foreground))
            .tooltip(l.pick("끌어서 옮기기. 누르면 자리를 고릅니다", "Drag to move, click to choose a side"));
        let dragged = view.downgrade();
        grip.interactivity().on_drag(Carry, move |_, _, _, cx| {
            let _ = dragged.update(cx, |t, cx| {
                t.moving = Some((p, None));
                cx.notify();
            });
            cx.new(|_| Held { name: name(l, p).into(), picture: picture(p) })
        });
        let open = self.grip_menu.as_ref().filter(|m| m.pane == p).map(|m| m.menu.clone());
        div()
            .flex_none()
            .child(grip.selected(open.is_some()).on_click(cx.listener(move |t, _, w, cx| t.open_grip_menu(p, w, cx))))
            .children(open.map(|m| {
                let at = anchored().snap_to_window_with_margin(px(8.)).child(div().pt_1().occlude().child(m));
                deferred(at).with_priority(1)
            }))
    }

    /// 자리를 고르는 메뉴. 부품의 드롭다운은 누르는 순간 열려서 끌기와 겹치므로, 눌렀다 뗐을 때 직접 연다.
    fn open_grip_menu(&mut self, p: Pane, window: &mut Window, cx: &mut Context<Self>) {
        // 열린 메뉴 밖을 눌러 닫은 것이 바로 이 손잡이였다.
        if self.grip_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300)) {
            return;
        }
        let (l, view, now) = (self.lang, cx.entity(), self.settings.panes.edge_of(p));
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            let mut menu = menu.label(match l {
                Lang::Ko => format!("{} 패널을 화면의", name(l, p)),
                Lang::En => format!("Move {} to the", name(l, p)),
            });
            for side in Side::ALL {
                let view = view.clone();
                let picture = match side {
                    Side::Left => "panel-left",
                    Side::Right => "panel-right",
                    Side::Top => "panel-top",
                    Side::Bottom => "panel-bottom",
                };
                menu = menu.item(
                    PopupMenuItem::new(side_name(l, side))
                        .icon(icon(picture))
                        .disabled(now == Some(side))
                        .on_click(move |_, _, cx| view.update(cx, |t, cx| t.move_pane(p, Beside::Edge, side, cx))),
                );
            }
            let view = view.clone();
            menu.separator().item(
                PopupMenuItem::new(l.pick("기본 배치로", "Default layout"))
                    .icon(icon("undo-2"))
                    .on_click(move |_, _, cx| view.update(cx, |t, cx| t.place(Place::default(), cx))),
            )
        });
        menu.focus_handle(cx).focus(window, cx);
        let closed = cx.subscribe(&menu, |t, _, _: &DismissEvent, cx| {
            t.grip_menu = None;
            t.grip_closed = Some(Instant::now());
            cx.notify();
        });
        self.grip_menu = Some(GripMenu { pane: p, menu, _closed: closed });
        cx.notify();
    }

    /// 끄는 동안 놓을 자리를 칠해 보여준다.
    pub(super) fn drop_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (pane, spot) = self.moving?;
        let l = self.lang;
        let t = cx.theme();
        let (color, back, radius) = (t.primary, t.background, t.radius);
        let origin = self.spots.body.get().origin;
        let mark = spot.map(|s| {
            let text = match (s.beside, l) {
                (Beside::Edge, Lang::Ko) => format!("화면 {}", side_name(l, s.side)),
                (Beside::Edge, Lang::En) => format!("{} of the window", side_name(l, s.side)),
                (Beside::Pane(p), Lang::Ko) => format!("{}의 {}", name(l, p), side_name(l, s.side)),
                (Beside::Pane(p), Lang::En) => format!("{} of {}", side_name(l, s.side), name(l, p)),
            };
            div()
                .absolute()
                .left(s.area.origin.x - origin.x)
                .top(s.area.origin.y - origin.y)
                .w(s.area.size.width)
                .h(s.area.size.height)
                .p_1()
                .child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius)
                        .border_2()
                        .border_color(color)
                        .bg(color.opacity(0.18))
                        .child(
                            div().px_2().py_1().rounded(radius).bg(back).text_color(color).font_semibold().child(text),
                        ),
                )
        });
        let land = cx.listener(move |t, _: &Carry, _, cx| {
            if let Some((p, Some(s))) = t.moving.take() {
                t.move_pane(p, s.beside, s.side, cx);
            }
            cx.notify();
        });
        Some(
            div()
                .id("drop-layer")
                .absolute()
                .inset_0()
                .occlude()
                .on_drag_move(cx.listener(move |t, e: &DragMoveEvent<Carry>, _, cx| {
                    let all: Vec<_> = t.spots.panes.borrow().iter().map(|(p, b)| (*p, *b)).collect();
                    let spot = panes::drop_at(e.event.position, t.spots.body.get(), &all, pane);
                    if t.moving != Some((pane, spot)) {
                        t.moving = Some((pane, spot));
                        cx.notify();
                    }
                }))
                .on_drop(land)
                .children(mark)
                .into_any_element(),
        )
    }
}
