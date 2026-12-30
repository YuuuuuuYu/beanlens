//! 실행 구성과 디버깅: 그리기.

use super::debug::{CONTINUE, INTO, OUT, OVER, Session};
use super::*;
use beanlens_core::index::BeanKind;
use beanlens_core::run::{RunKind, jdk, server::Update};
use beanlens_debug::{Frame, Note, VarKind, Variable};
use gpui_kit::component::Icon;
use gpui_kit::component::menu::PopupMenu;
use look::icon;

const LINE: Pixels = px(22.);

/// 쓸 JDK 고르기. `again`이 있으면 고른 다음 그 실행을 다시 한다.
pub(super) fn jdk_items(view: &Entity<Workspace>, mut menu: PopupMenu, again: Option<JobId>, cx: &App) -> PopupMenu {
    let this = view.read(cx);
    let l = this.lang;
    let picked = this.picked_jdk().map(|p| p.to_path_buf());
    let machine = jdk::Machine::read(this.root.as_deref());
    let auto = this.model.as_ref().zip(this.config()).and_then(|(m, c)| jdk::pick(c, &m.project, &machine, None).ok());
    let auto = match auto.and_then(|c| c.jdk) {
        Some(j) => format!("{} (JDK {})", l.pick("저절로 고르기", "Automatic"), j.version),
        None => l.pick("저절로 고르기", "Automatic").into(),
    };
    let on = |home: Option<PathBuf>| {
        let view = view.clone();
        move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
            view.update(cx, |t, cx| {
                t.choose_jdk(home.clone(), cx);
                if let Some(id) = again {
                    t.run_again(id, w, cx);
                }
            })
        }
    };
    menu = menu.max_h(px(420.)).scrollable(true);
    menu = menu.item(PopupMenuItem::new(auto).checked(picked.is_none()).on_click(on(None))).separator();
    for j in machine.installed.iter().rev() {
        let name = format!("JDK {}   {}", j.version, j.home.display());
        menu = menu.item(
            PopupMenuItem::new(name).checked(picked.as_ref() == Some(&j.home)).on_click(on(Some(j.home.clone()))),
        );
    }
    if machine.installed.is_empty() {
        menu = menu.label(l.pick("찾은 JDK가 없습니다", "No JDK found"));
    }
    let view = view.clone();
    menu.separator().item(
        PopupMenuItem::new(l.pick("폴더 고르기…", "Choose a folder…"))
            .icon(icon("folder-open"))
            .on_click(move |_, w, cx| view.update(cx, |t, cx| t.browse_jdk(w, cx))),
    )
}

impl Workspace {
    // ── 위쪽 줄 ─────────────────────────────────────────────

    pub(super) fn run_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let configs = self.model.as_ref()?.configs.configs.clone();
        let view = cx.entity();
        let current = self.config().cloned();
        let label = current.as_ref().map(|c| c.name.clone()).unwrap_or_else(|| self.t("실행 구성", "Run").into());
        let running = self.config_job();
        let attach = matches!(current.as_ref().map(|c| &c.kind), Some(RunKind::Attach { .. }));
        let name = current.as_ref().map(|c| c.name.clone());
        let l = self.lang;
        let picker = Button::new("config")
            .outline()
            .small()
            .max_w(px(240.))
            .label(label)
            .icon(icon("power").size(px(13.)).text_color(Tone::Green.color(cx)))
            .dropdown_caret(true)
            .tooltip(l.pick("실행 구성", "Run configuration").to_string())
            .dropdown_menu(move |menu, window, cx| {
                let mut menu = menu.label(l.pick("실행 구성", "Run configurations"));
                let owner = view.clone();
                for c in &configs {
                    let (view, n) = (view.clone(), c.name.clone());
                    let from = match &c.kind {
                        RunKind::Unsupported(_) => l.pick("지원하지 않음", "not supported"),
                        _ => c.origin.label().unwrap_or(""),
                    };
                    menu = menu.item(
                        PopupMenuItem::new(format!("{}   {from}", c.name).trim_end().to_string())
                            .checked(name.as_deref() == Some(&c.name))
                            .on_click(move |_, _, cx| view.update(cx, |t, cx| t.choose_config(n.clone(), cx))),
                    );
                }
                if configs.is_empty() {
                    menu = menu.label(l.pick("main 클래스 없음", "No main class"));
                }
                menu = menu.separator().submenu_with_icon(Some(icon("coffee")), "JDK", window, cx, move |m, _, cx| {
                    jdk_items(&owner, m, None, cx)
                });
                menu = menu.separator().label(l.pick("JVM에 연결", "Attach to JVM"));
                for port in [5005u16, 8000] {
                    let view = view.clone();
                    let at = format!("localhost:{port}");
                    menu = menu.item(PopupMenuItem::new(at.clone()).on_click(move |_, w, cx| {
                        view.update(cx, |t, cx| t.attach(at.clone(), "localhost".into(), port, w, cx))
                    }));
                }
                menu
            });
        let server = current.as_ref().filter(|c| matches!(c.kind, RunKind::Server(_))).map(|c| {
            let name = c.name.clone();
            Button::new("server-settings")
                .outline()
                .small()
                .icon(icon("server").size(px(13.)).text_color(Tone::Teal.color(cx)))
                .tooltip(l.pick("톰캣 설정", "Tomcat settings").to_string())
                .on_click(cx.listener(move |t, _, w, cx| t.open_server(name.clone(), None, w, cx)))
        });
        let mut bar = h_flex().gap_1p5().items_center().child(picker).children(server);
        if let Some((_, s)) = self.served_now() {
            let busy = self.updating.is_some();
            let ready = s.up && !busy;
            let view = cx.entity();
            let what = s.live.update;
            bar = bar
                .child(
                    Button::new("update-server")
                        .outline()
                        .small()
                        .icon(icon("refresh-cw").size(px(13.)).text_color(Tone::Teal.color(cx)))
                        .label(if busy {
                            l.pick("업데이트 중…", "Updating…")
                        } else {
                            l.pick("업데이트", "Update")
                        })
                        .disabled(!ready && what != Update::Restart)
                        .tooltip_with_action(update_name(what, l).to_string(), &UpdateServer, Some(&self.key_context()))
                        .on_click(cx.listener(|t, _, w, cx| t.update_server(None, w, cx))),
                )
                .child(Button::new("update-menu").outline().small().dropdown_caret(true).dropdown_menu(
                    move |mut menu, _, _| {
                        for a in [Update::Resources, Update::Classes, Update::Redeploy, Update::Restart] {
                            let view = view.clone();
                            menu = menu.item(
                                PopupMenuItem::new(update_name(a, l))
                                    .checked(a == what)
                                    .disabled(!ready && a != Update::Restart)
                                    .on_click(move |_, w, cx| view.update(cx, |t, cx| t.update_server(Some(a), w, cx))),
                            );
                        }
                        menu
                    },
                ));
        }
        if let Some(id) = running {
            bar = bar.child(
                Button::new("stop-config")
                    .outline()
                    .small()
                    .icon(icon("square").size(px(13.)).text_color(Tone::Red.color(cx)))
                    .label(l.pick("멈추기", "Stop"))
                    .tooltip_with_action(
                        l.pick("멈추기", "Stop").to_string(),
                        &StopConfigured,
                        Some(&self.key_context()),
                    )
                    .on_click(cx.listener(move |t, _, w, cx| t.close_job(id, w, cx))),
            );
        } else {
            if !attach {
                bar = bar.child(
                    Button::new("run-config")
                        .outline()
                        .small()
                        .icon(icon("play").size(px(13.)).text_color(Tone::Green.color(cx)))
                        .label(l.pick("실행", "Run"))
                        .tooltip_with_action(
                            l.pick("실행", "Run").to_string(),
                            &RunConfigured,
                            Some(&self.key_context()),
                        )
                        .on_click(cx.listener(|t, _, w, cx| t.run_selected(false, w, cx))),
                );
            }
            let text = if attach { l.pick("연결", "Attach") } else { l.pick("디버그", "Debug") };
            bar = bar.child(
                Button::new("debug-config")
                    .outline()
                    .small()
                    .icon(icon("debug").size(px(13.)).text_color(Tone::Orange.color(cx)))
                    .label(text)
                    .tooltip_with_action(text.to_string(), &DebugConfigured, Some(&self.key_context()))
                    .on_click(cx.listener(|t, _, w, cx| t.run_selected(true, w, cx))),
            );
        }
        Some(bar.into_any_element())
    }

    // ── 소스 아래 ───────────────────────────────────────────

    /// 디버깅 중이거나 중단점이 있을 때 나오는 한 줄
    pub(super) fn debug_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.debug.is_none() && self.bps.is_empty() {
            return None;
        }
        let l = self.lang;
        let t = cx.theme();
        let (muted, border, danger) = (t.muted_foreground, t.border, t.danger);
        let (warning, go) = (Tone::Orange.color(cx), Tone::Green.color(cx));
        let stopped = self.debug.as_ref().and_then(|d| d.stop.as_ref());
        let status = match (&self.debug, stopped) {
            (None, _) => String::new(),
            (Some(_), Some(s)) => {
                let why = if s.breakpoints.is_empty() { "" } else { l.pick("중단점에서 ", "breakpoint, ") };
                format!("{why}{}   {}", l.pick("멈춤", "stopped"), s.thread)
            }
            (Some(d), None) if d.connected => {
                format!("{}   {}", l.pick("실행 중", "Running"), d.title)
            }
            (Some(d), None) => format!("{}   {}", l.pick("연결 대기", "Connecting"), d.title),
        };
        let is_stopped = stopped.is_some();
        let context = self.key_context();
        // 누를 수 있을 때는 이름까지 보인다. 옆에 좁게 세워 두면 그림만으로도 벅차다.
        let roomy = is_stopped && !self.is_tall(Pane::Debug);
        let step = |id: &'static str, name: &'static str, short: &'static str, action: &dyn Action| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon(name).when(is_stopped, |i| i.text_color(go)))
                .when(roomy, |b| b.label(short))
                .disabled(!is_stopped)
                .tooltip_with_action(short, action, Some(&context))
        };
        let own = self.debug.as_ref().is_some_and(|d| d.job.is_some());
        let n = self.bps.len();
        let list: Vec<(u64, String)> = self
            .bps
            .iter()
            .map(|b| (b.id, format!("{}:{}   {}", b.path.rsplit('/').next().unwrap_or(""), b.line, short(&b.text, 50))))
            .collect();
        let missing = self.bps.iter().filter(|b| b.places == Some(0)).count();
        let view = cx.entity();
        let grip = is_stopped.then(|| self.grip(Pane::Debug, cx));
        let bar = h_flex()
            .px_2()
            .h(px(32.))
            .flex_none()
            .gap_1()
            .items_center()
            .border_t_1()
            .border_color(border)
            .text_size(px(12.))
            .children(grip)
            .when(self.debug.is_some(), |d| {
                d.child(
                    step("dbg-go", "resume", l.pick("계속", "Continue"), &Continue)
                        .on_click(cx.listener(|t, _, _, cx| t.debug_step(CONTINUE, cx))),
                )
                .child(
                    step("dbg-over", "step-over", l.pick("한 줄", "Over"), &StepOver)
                        .on_click(cx.listener(|t, _, _, cx| t.debug_step(OVER, cx))),
                )
                .child(
                    step("dbg-into", "step-into", l.pick("안으로", "Into"), &StepInto)
                        .on_click(cx.listener(|t, _, _, cx| t.debug_step(INTO, cx))),
                )
                .child(
                    step("dbg-out", "step-out", l.pick("밖으로", "Out"), &StepOut)
                        .on_click(cx.listener(|t, _, _, cx| t.debug_step(OUT, cx))),
                )
                .child(
                    Button::new("dbg-stop")
                        .ghost()
                        .xsmall()
                        .icon(icon(if own { "square" } else { "plug" }).text_color(danger))
                        .tooltip(
                            if own {
                                l.pick("프로그램 멈추기", "Stop the program")
                            } else {
                                l.pick("연결 끊기", "Detach")
                            }
                            .to_string(),
                        )
                        .on_click(cx.listener(|t, _, w, cx| t.stop_debug(w, cx))),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_1()
                    .truncate()
                    .text_color(if is_stopped { warning } else { muted })
                    .child(status),
            )
            .when(missing > 0, |d| {
                d.child(div().text_color(muted).child(format!("{} {missing}", l.pick("대기 중", "pending"))))
            })
            .child(
                Button::new("breakpoints")
                    .ghost()
                    .xsmall()
                    .icon(icon("breakpoint").text_color(danger))
                    .label(format!("{} {n}", l.pick("중단점", "Breakpoints")))
                    .dropdown_menu(move |menu, _, _| {
                        let mut menu = menu.max_h(px(360.)).scrollable(true);
                        for (id, name) in &list {
                            let (view, id) = (view.clone(), *id);
                            menu = menu.item(
                                PopupMenuItem::new(name.clone())
                                    .on_click(move |_, w, cx| view.update(cx, |t, cx| t.show_breakpoint(id, w, cx))),
                            );
                        }
                        if list.is_empty() {
                            menu = menu.label(l.pick("중단점 없음", "No breakpoints"));
                        } else {
                            let view = view.clone();
                            menu = menu.separator().item(
                                PopupMenuItem::new(l.pick("모두 지우기", "Remove all"))
                                    .on_click(move |_, _, cx| view.update(cx, |t, cx| t.clear_breakpoints(cx))),
                            );
                        }
                        menu
                    }),
            );
        Some(bar.into_any_element())
    }

    /// 멈췄을 때의 스택과 변수
    /// 중단점에서 멈춰 있나. 그동안 디버그 패널이 나온다
    pub(super) fn stopped(&self) -> bool {
        self.debug.as_ref().is_some_and(|d| d.stop.is_some())
    }

    pub(super) fn debug_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.debug.as_ref()?;
        let stop = d.stop.as_ref()?;
        let l = self.lang;
        let t = cx.theme();
        let (muted, border, sidebar) = (t.muted_foreground, t.border, t.sidebar);
        let stale = d.here.as_ref().is_some_and(|h| !h.sure).then(|| {
            div().px_3().py_1().text_size(px(12.)).text_color(t.warning).child(l.pick(
                "실행한 뒤 바뀐 코드라 줄이 다를 수 있습니다",
                "Source changed since launch, the line may be off",
            ))
        });

        let mut rows: Vec<AnyElement> = vec![];
        let mut i = 0;
        while i < stop.frames.len() {
            if stop.frames[i].file.is_some() || d.all_frames {
                rows.push(self.frame_row(d, i, &stop.frames[i], cx));
                i += 1;
                continue;
            }
            // 프록시와 라이브러리는 한 줄로 접는다. 컨트롤러 → 서비스 → 저장소가 바로 이어진다.
            let n = stop.frames[i..].iter().take_while(|f| f.file.is_none()).count();
            rows.push(
                div()
                    .id(("folded", i))
                    .h(LINE)
                    .flex_none()
                    .px_2()
                    .pl(px(24.))
                    .text_color(muted)
                    .cursor_pointer()
                    .child(format!("{} {n}", l.pick("라이브러리", "library frames:")))
                    .on_click(cx.listener(|t, _, _, cx| {
                        if let Some(d) = &mut t.debug {
                            d.all_frames = true;
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
            i += n;
        }

        let mut vars: Vec<AnyElement> = vec![];
        match &d.vars {
            None => {}
            Some(v) if v.is_empty() => vars.push(
                div().px_3().py_1().text_color(muted).child(l.pick("변수 없음", "No variables")).into_any_element(),
            ),
            Some(v) => self.var_rows(d, v, "", 0, &mut vars, cx),
        }
        let pane = |id: &'static str, name: &'static str, rows: Vec<AnyElement>| {
            v_flex()
                .size_full()
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .flex_none()
                        .border_b_1()
                        .border_color(border)
                        .text_size(px(11.5))
                        .font_semibold()
                        .text_color(muted)
                        .child(name),
                )
                .child(v_flex().id(id).flex_1().min_h_0().py_1().overflow_y_scroll().text_size(px(12.5)).children(rows))
        };
        Some(
            v_flex()
                .size_full()
                .bg(sidebar)
                .border_t_1()
                .border_color(border)
                .children(stale)
                .child(
                    div().flex_1().min_h_0().child(
                        // 옆에 세워 두면 위아래로 나눈다.
                        if self.is_tall(Pane::Debug) { v_resizable("debug-tall") } else { h_resizable("debug-panes") }
                            .child(resizable_panel().size(px(240.)).size_range(px(160.)..px(700.)).child(pane(
                                "frames",
                                l.pick("호출 스택", "Call stack"),
                                rows,
                            )))
                            .child(resizable_panel().child(pane("variables", l.pick("변수", "Variables"), vars))),
                    ),
                )
                .into_any_element(),
        )
    }

    fn frame_row(&self, d: &Session, i: usize, f: &Frame, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let own = f.file.is_some();
        let on = d.frame == i;
        let role = own.then(|| self.role(f)).flatten();
        // 고른 프레임은 지금 소스에서 찾은 줄을 보여준다.
        let now = d.here.as_ref().filter(|_| on).map(|h| h.line);
        let place = match (&f.file, now.or(f.line)) {
            // 파일 이름이 클래스와 같으면 줄만 보여준다.
            (Some(n), Some(l)) if n.rsplit_once('.').is_some_and(|(n, _)| f.class.split('$').next() == Some(n)) => {
                format!(":{l}")
            }
            (Some(n), Some(l)) => format!("{n}:{l}"),
            _ => f.package.clone(),
        };
        h_flex()
            .id(("frame", i))
            .h(LINE)
            .flex_none()
            .px_2()
            .gap_2()
            .items_center()
            .cursor_pointer()
            .when(on, |x| x.bg(t.list_active))
            .hover(|x| x.bg(t.list_hover))
            .text_color(if own { t.foreground } else { t.muted_foreground })
            .child(
                div()
                    .size(px(8.))
                    .flex_none()
                    .rounded_full()
                    .map(|x| if own { x.bg(t.primary) } else { x.border_1().border_color(t.muted_foreground) }),
            )
            .child(div().flex_none().max_w(relative(0.75)).truncate().child(method_name(self.lang, f)))
            .children(role.map(|r| div().flex_none().text_size(px(11.)).text_color(t.primary).child(r)))
            .child(div().flex_1().min_w_0().truncate().text_size(px(11.)).text_color(t.muted_foreground).child(place))
            .on_click(cx.listener(move |t, _, w, cx| t.select_frame(i, w, cx)))
            .into_any_element()
    }

    /// Spring에서 맡은 역할
    fn role(&self, f: &Frame) -> Option<&'static str> {
        let m = self.model.as_ref()?;
        let class = f.class.split("$$").next()?.replace('$', ".");
        let ty = m.index.type_by_fqn(&if f.package.is_empty() { class } else { format!("{}.{class}", f.package) })?;
        let l = self.lang;
        Some(match m.index.bean(ty)?.kind {
            BeanKind::Controller => l.pick("컨트롤러", "controller"),
            BeanKind::Service => l.pick("서비스", "service"),
            BeanKind::Repository | BeanKind::Mapper => l.pick("저장소", "repository"),
            _ => return None,
        })
    }

    fn var_rows(
        &self,
        d: &Session,
        vars: &[Variable],
        at: &str,
        depth: usize,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        for (n, v) in vars.iter().enumerate() {
            let key = format!("{at}/{n}");
            let open = v.value.object.filter(|_| d.open.contains(&key));
            out.push(self.var_row(v, key.clone(), depth, open.is_some(), out.len(), cx));
            // 서로 가리키는 객체를 계속 펼쳐도 화면이 버티게 한다.
            if let Some(kids) = open.filter(|_| depth < 30 && out.len() < 3000).and_then(|o| d.children.get(&o)) {
                self.var_rows(d, kids, &key, depth + 1, out, cx);
                if v.value.len.is_some_and(|n| n > kids.len()) {
                    let rest = v.value.len.unwrap_or(0) - kids.len();
                    let more = match self.lang {
                        Lang::Ko => format!("… {rest}개 더"),
                        Lang::En => format!("… {rest} more"),
                    };
                    out.push(
                        div()
                            .h(LINE)
                            .flex_none()
                            .pl(px(36. + 14. * depth as f32))
                            .text_color(cx.theme().muted_foreground)
                            .child(more)
                            .into_any_element(),
                    );
                }
            }
        }
    }

    fn var_row(
        &self,
        v: &Variable,
        key: String,
        depth: usize,
        open: bool,
        n: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme();
        let l = self.lang;
        let mut value = v.value.text.clone();
        if let Some(n) = v.value.len {
            value = format!("{} {n}", l.pick("크기", "size"));
        }
        let note = match v.value.note {
            Some(Note::NotLoaded) => Some(l.pick("지연 로딩 전", "not loaded yet")),
            Some(Note::Proxy) => Some(l.pick("프록시", "proxy")),
            None => None,
        };
        let object = v.value.object;
        let literal = v.value.object.is_none() && value != "null";
        h_flex()
            .id(("var", n))
            .h(LINE)
            .flex_none()
            .pr_2()
            .pl(px(8. + 14. * depth as f32))
            .gap_1p5()
            .items_center()
            .hover(|x| x.bg(t.list_hover))
            .child(div().w(px(12.)).flex_none().when(object.is_some(), |x| {
                let i = if open { IconName::ChevronDown } else { IconName::ChevronRight };
                x.child(Icon::new(i).size(px(12.)).text_color(t.muted_foreground))
            }))
            .child(
                div()
                    .flex_none()
                    .max_w(relative(0.4))
                    .truncate()
                    .when(v.kind == VarKind::This, |x| x.text_color(t.muted_foreground))
                    .child(v.name.clone()),
            )
            .child(div().flex_none().text_size(px(11.)).text_color(t.muted_foreground).child(v.value.ty.clone()))
            .children(note.map(|n| div().flex_none().text_size(px(11.)).text_color(t.warning).child(n)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(t.mono_font_family.clone())
                    .text_size(px(12.))
                    .when(literal, |x| x.text_color(t.primary))
                    .child(value),
            )
            .when_some(object, |x, o| {
                x.cursor_pointer().on_click(cx.listener(move |t, _, _, cx| t.toggle_variable(key.clone(), o, cx)))
            })
            .into_any_element()
    }
}

/// `lambda$place$0` → `place 안의 람다`
fn method_name(l: Lang, f: &Frame) -> String {
    let class = f.class.split("$$").next().unwrap_or(&f.class).replace('$', ".");
    let class = class.trim_end_matches(|c: char| c == '.' || c.is_ascii_digit());
    let m = f.method.as_str();
    let within = m.strip_prefix("lambda$").or_else(|| m.contains("$lambda$").then_some(m));
    match within.and_then(|w| w.split('$').next()) {
        Some("new") => format!("{class} {}", l.pick("생성자 안의 람다", "constructor lambda")),
        Some(w) => format!("{class}.{w} {}", l.pick("안의 람다", "lambda")),
        None if m == "<init>" => format!("{class} {}", l.pick("생성자", "constructor")),
        None if m == "<clinit>" => format!("{class} {}", l.pick("정적 초기화", "static initializer")),
        None => format!("{class}.{m}"),
    }
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.into() } else { s.chars().take(n).chain(['…']).collect() }
}

pub(super) fn update_name(a: Update, l: Lang) -> &'static str {
    match a {
        Update::Nothing => l.pick("아무것도 하지 않음", "Do nothing"),
        Update::Resources => l.pick("화면·설정 파일만", "Update resources"),
        Update::Classes => l.pick("클래스까지", "Update classes and resources"),
        Update::Redeploy => l.pick("애플리케이션 재배포", "Redeploy"),
        Update::Restart => l.pick("서버 재시작", "Restart server"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Frame, Lang, method_name};

    #[test]
    fn frames_have_readable_names() {
        let f = |class: &str, method: &str| Frame {
            package: "a".into(),
            class: class.into(),
            method: method.into(),
            file: None,
            line: None,
        };
        let ko = |c, m| method_name(Lang::Ko, &f(c, m));
        assert_eq!(ko("OrderService$$SpringCGLIB$$0", "place"), "OrderService.place");
        assert_eq!(ko("OrderService", "lambda$place$3"), "OrderService.place 안의 람다");
        assert_eq!(ko("ShopKt", "main$lambda$0"), "ShopKt.main 안의 람다");
        assert_eq!(ko("Order$Item", "<init>"), "Order.Item 생성자");
        assert_eq!(ko("Main$1", "run"), "Main.run");
    }
}
