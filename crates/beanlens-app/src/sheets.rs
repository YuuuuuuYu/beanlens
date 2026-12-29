//! 화면 위에 뜨는 창: IDE 설정 가져오기, 커밋, 새 브랜치.

use super::*;
use beanlens_core::run::RunKind;
use beanlens_core::run::ide::{self, Ide, Offer, Options};
use beanlens_core::run::jdk::{self, Jdk};
use beanlens_core::run::server::{self, Saved, Tomcat};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Textarea;
use look::icon;

pub enum Sheet {
    Import(ImportSheet),
    Commit(vcs::CommitSheet),
    Branch(vcs::BranchSheet),
    Server(ServerSheet),
}

/// 톰캣 설정
pub struct ServerSheet {
    /// 실행 구성의 이름
    pub name: String,
    pub from: Option<&'static str>,
    pub found: Vec<Tomcat>,
    /// 지금 쓸 톰캣
    pub home: Option<Tomcat>,
    /// 사용자가 이 폴더를 골랐다. 아니면 저절로 정해진 것이다
    pub picked: bool,
    pub port: Entity<InputState>,
    /// 애플리케이션의 이름과 주소
    pub apps: Vec<(String, Entity<InputState>)>,
    pub vm: Entity<InputState>,
    /// 바꾸기 전의 값: 포트, 주소들, VM 옵션
    pub written: (Option<u16>, Vec<String>, String),
    /// 저장하면 이어서 실행할지. 참이면 디버그
    pub then: Option<bool>,
    pub error: Option<String>,
}

/// 가져올 수 있는 것들
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Java,
    Configs,
    Gradle,
    Maven,
    Encoding,
    Keys,
}

pub struct ImportSheet {
    pub offers: Vec<Offer>,
    /// 보고 있는 IDE
    pub at: usize,
    pub off: HashSet<Part>,
    /// 이 컴퓨터에서 대신 고른 JDK
    pub jdk: Option<Jdk>,
}

impl ImportSheet {
    pub fn offer(&self) -> Option<&Offer> {
        self.offers.get(self.at)
    }

    fn on(&self, p: Part) -> bool {
        !self.off.contains(&p)
    }
}

impl Workspace {
    /// 이 프로젝트를 IDE에서 연 흔적을 찾는다. `ask`면 찾았을 때 한 번 물어본다.
    pub(super) fn look_for_ide(&mut self, ask: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(m), Some(root)) = (self.model.clone(), self.root.clone()) else { return };
        if ask && self.settings.asked.contains(&root) {
            return;
        }
        let job = cx.background_executor().spawn(async move {
            let machine = jdk::Machine::read(Some(&m.project.root));
            // 이미 가져온 IDE의 것만 보이는 상태일 수 있어 다시 찾는다.
            let all = beanlens_core::run::find(&m.project, &m.index, None);
            ide::offers(&m.project, &all, &machine)
        });
        cx.spawn_in(window, async move |this, cx| {
            let offers = job.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.root.as_ref() != Some(&root) || (ask && this.sheet.is_some()) {
                    return;
                }
                if offers.is_empty() {
                    if !ask {
                        let why = this.t(
                            "이 프로젝트에서 IntelliJ나 Eclipse의 설정을 찾지 못했습니다",
                            "No IntelliJ or Eclipse settings were found for this project",
                        );
                        this.hint = Some(why.into());
                    }
                    return cx.notify();
                }
                let chosen = this.settings.ide.get(&root);
                let at = chosen.and_then(|c| offers.iter().position(|o| o.ide == c.ide)).unwrap_or(0);
                // 단축키는 컴퓨터 전체의 설정이라, 아직 고르지 않은 사람에게만 켜 둔다.
                let off = if this.settings.keys.is_some() { HashSet::from([Part::Keys]) } else { HashSet::new() };
                this.sheet = Some(Sheet::Import(ImportSheet { offers, at, off, jdk: None }));
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn close_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Sheet::Import(_)) = self.sheet.take() {
            self.remember_asked();
            self.hint = Some(
                self.t(
                    "나중에 가져오려면 오른쪽 위 설정(톱니바퀴)에서 'IDE 설정 가져오기'를 고르세요",
                    "To import later, pick 'Import IDE settings' under Settings (the gear, top right)",
                )
                .into(),
            );
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn remember_asked(&mut self) {
        if let Some(r) = self.root.clone().filter(|r| !self.settings.asked.contains(r)) {
            self.settings.asked.push(r);
        }
        self.settings.save();
    }

    pub(super) fn apply_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let Some(Sheet::Import(s)) = self.sheet.take() else { return };
        let Some(o) = s.offer().cloned() else { return };
        let l = self.lang;
        let mut did: Vec<String> = vec![];
        let found = s.jdk.clone().or_else(|| o.java.as_ref().and_then(|j| j.jdk.clone()));
        if s.on(Part::Java)
            && let Some(j) = found
        {
            did.push(format!("JDK {}", j.version));
            self.settings.jdk.insert(root.clone(), j.home);
        }
        let configs = s.on(Part::Configs) && !o.configs.is_empty();
        if configs {
            did.push(match l {
                Lang::Ko => format!("실행 구성 {}개", o.configs.len()),
                Lang::En => format!("{} run configurations", o.configs.len()),
            });
            match o.selected.clone() {
                Some(n) => self.settings.run.insert(root.clone(), n),
                None => self.settings.run.remove(&root),
            };
        }
        let gradle = o.gradle.clone().filter(|_| s.on(Part::Gradle));
        let maven = o.maven.clone().filter(|_| s.on(Part::Maven));
        let encoding = o.encoding.clone().filter(|_| s.on(Part::Encoding));
        did.extend(gradle.is_some().then(|| "Gradle".into()));
        did.extend(maven.is_some().then(|| "Maven".into()));
        did.extend(encoding.clone());
        self.settings.ide.insert(root, Options { ide: o.ide, configs, gradle, maven, encoding });
        self.remember_asked();
        (self.notice, self.undo) = (None, None);
        if s.on(Part::Keys) {
            did.push(l.pick("단축키", "shortcuts").into());
            match o.ide {
                Ide::IntelliJ if keymap::intellij_dir().is_some() => self.import_intellij(window, cx),
                // 이 컴퓨터에 IntelliJ가 없으면 기본 단축키를 쓴다.
                Ide::IntelliJ => self.change_settings(|s| s.keys = Some(Keys::IntelliJ), window, cx),
                Ide::Eclipse => self.import_eclipse_keys(window, cx),
            }
            self.notice = None;
        }
        let what = if did.is_empty() { l.pick("바꾼 것 없음", "nothing changed").into() } else { did.join(", ") };
        self.hint = Some(format!("{} {}: {what}", o.ide.label(), l.pick("설정을 적용했습니다", "settings applied")));
        self.codes.retain(|c| c.dirty);
        self.active = None;
        self.pending.git = true;
        self.load(window, cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    // ── 톰캣 ────────────────────────────────────────────────

    pub(super) fn saved_server(&self, name: &str) -> Option<&Saved> {
        self.settings.servers.get(self.root.as_ref()?)?.get(name)
    }

    /// 이 구성의 톰캣 설정을 연다. `then`이 있으면 저장한 다음 실행까지 이어진다.
    pub(super) fn open_server(
        &mut self,
        name: String,
        then: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(m) = self.model.clone() else { return };
        let Some(c) = m.configs.configs.iter().find(|c| c.name == name).cloned() else { return };
        let saved = self.saved_server(&name).cloned();
        let job = cx.background_executor().spawn(async move {
            let found = server::installed(&m.project.root);
            let mut now = c.clone();
            server::resolve(&mut now, &m.project, saved.as_ref(), &found);
            (c, now, found, saved)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (c, now, found, saved) = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let (RunKind::Server(old), RunKind::Server(now)) = (&c.kind, &now.kind) else { return };
                let l = this.lang;
                let input = |v: String, hint: &str, window: &mut Window, cx: &mut Context<Self>| {
                    let hint = hint.to_string();
                    cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(v))
                };
                let port = now.port.map(|p| p.to_string()).unwrap_or_default();
                let as_written = l.pick("비우면 server.xml에 적힌 대로", "Empty means whatever server.xml says");
                let port = input(port, as_written, window, cx);
                let shown = |p: &str| if p.is_empty() { "/".to_string() } else { p.to_string() };
                let apps = now.apps.iter().map(|a| (a.name.clone(), input(shown(&a.path), "/", window, cx))).collect();
                let vm = input(server::join_args(&now.vm), "-Xmx1g -Dspring.profiles.active=local", window, cx);
                let written = (old.port, old.apps.iter().map(|a| a.path.clone()).collect(), server::join_args(&old.vm));
                let home = now.home.as_ref().and_then(|h| Tomcat::at(h));
                let picked = saved.as_ref().is_some_and(|s| s.home.is_some() && s.home == now.home);
                let from = c.origin.label();
                this.sheet = Some(Sheet::Server(ServerSheet {
                    name,
                    from,
                    found,
                    home,
                    picked,
                    port,
                    apps,
                    vm,
                    written,
                    then,
                    error: None,
                }));
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_tomcat(&mut self, t: Tomcat, cx: &mut Context<Self>) {
        if let Some(Sheet::Server(s)) = &mut self.sheet {
            (s.home, s.picked, s.error) = (Some(t), true, None);
        }
        cx.notify();
    }

    fn browse_tomcat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ask = self.t("톰캣 폴더", "Tomcat folder").to_string();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(ask.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(p))) = rx.await else { return };
            let Some(p) = p.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                // 압축을 풀면 같은 이름의 폴더가 한 겹 더 생기곤 한다. Homebrew는 `libexec`에 둔다.
                let inner = std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path());
                match Tomcat::at(&p).or_else(|| inner.filter_map(|d| Tomcat::at(&d)).next()) {
                    Some(t) => this.pick_tomcat(t, cx),
                    None => {
                        let why = this.t(
                            "톰캣 폴더가 아닙니다. bin과 lib가 들어 있는 폴더를 고르세요",
                            "Not a Tomcat folder. Pick the one that has bin and lib in it",
                        );
                        if let Some(Sheet::Server(s)) = &mut this.sheet {
                            s.error = Some(why.into());
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// 바꾼 것만 기억한다. 그래야 나중에 IDE에서 고친 것이 가려지지 않는다.
    pub(super) fn save_server(&mut self, run: bool, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.lang;
        let Some(root) = self.root.clone() else { return };
        let Some(Sheet::Server(s)) = &mut self.sheet else { return };
        let port = s.port.read(cx).value().trim().to_string();
        let port = match port.parse::<u16>() {
            Ok(p) if p > 0 => Some(p),
            _ if port.is_empty() => None,
            _ => {
                s.error =
                    Some(l.pick("포트는 1부터 65535까지의 숫자입니다", "The port is a number from 1 to 65535").into());
                return cx.notify();
            }
        };
        if run && s.home.is_none() {
            s.error = Some(l.pick("톰캣 폴더를 먼저 고르세요", "Pick a Tomcat folder first").into());
            return cx.notify();
        }
        let vm = s.vm.read(cx).value().trim().to_string();
        let (old_port, old_paths, old_vm) = &s.written;
        let paths = s.apps.iter().zip(old_paths).filter_map(|((n, i), old)| {
            let p = server::context(i.read(cx).value().as_ref());
            (p != *old).then(|| (n.clone(), p))
        });
        let saved = Saved {
            home: s.home.as_ref().filter(|_| s.picked).map(|t| t.home.clone()),
            port: port.filter(|p| Some(*p) != *old_port),
            paths: paths.collect(),
            vm: (vm != *old_vm).then_some(vm),
        };
        let (name, then) = (s.name.clone(), s.then);
        let all = self.settings.servers.entry(root).or_default();
        if saved == Saved::default() {
            all.remove(&name);
        } else {
            all.insert(name.clone(), saved);
        }
        self.settings.save();
        self.sheet = None;
        self.notice = None;
        self.focus.focus(window, cx);
        self.find_java(cx);
        cx.notify();
        if run {
            let c = self.model.as_ref().and_then(|m| m.configs.configs.iter().find(|c| c.name == name).cloned());
            if let Some(c) = c {
                self.run_config(c, then == Some(true), window, cx);
            }
        }
    }

    fn server_body(&self, s: &ServerSheet, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let row = |name: String, about: Option<&str>, body: AnyElement| {
            h_flex()
                .px_5()
                .py_1p5()
                .gap_3()
                .items_start()
                .child(div().w(px(110.)).flex_none().pt(px(1.)).font_semibold().child(name))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(body)
                        .children(about.map(|a| div().text_size(px(12.)).text_color(muted).child(a.to_string()))),
                )
        };
        let view = cx.entity();
        let found = s.found.clone();
        let at = s.home.clone();
        let label = match &s.home {
            Some(t) => format!("{}   {}", t.label(), t.home.display()),
            None => l.pick("톰캣 폴더 고르기", "Pick a Tomcat folder").into(),
        };
        let pick =
            Button::new("pick-tomcat").outline().small().max_w_full().label(label).dropdown_caret(true).dropdown_menu(
                move |menu, _, _| {
                    let mut menu = menu.max_h(px(360.)).scrollable(true);
                    for t in &found {
                        let (view, one) = (view.clone(), t.clone());
                        let on = at.as_ref().is_some_and(|a| a.home == t.home);
                        menu = menu.item(
                            PopupMenuItem::new(format!("{}   {}", t.label(), t.home.display()))
                                .checked(on)
                                .on_click(move |_, _, cx| view.update(cx, |w, cx| w.pick_tomcat(one.clone(), cx))),
                        );
                    }
                    if found.is_empty() {
                        menu = menu.label(l.pick("찾은 톰캣이 없습니다", "No Tomcat found"));
                    }
                    let view = view.clone();
                    menu.separator().item(
                        PopupMenuItem::new(l.pick("폴더 고르기…", "Choose a folder…"))
                            .icon(icon("folder-open"))
                            .on_click(move |_, w, cx| view.update(cx, |t, cx| t.browse_tomcat(w, cx))),
                    )
                },
            );
        let safe = l.pick(
            "설치 폴더는 고치지 않습니다. 설정을 복사해서 씁니다",
            "The installation is not changed. A copy of its configuration is used",
        );
        let one = s.apps.len() == 1;
        let apps = s.apps.iter().map(|(n, i)| {
            let name = if one { l.pick("주소", "Context path").to_string() } else { n.clone() };
            let about = one.then(|| l.pick("예: /shop. 맨 위에서 열려면 /", "e.g. /shop, or / for the root"));
            row(name, about, Input::new(i).small().into_any_element())
        });
        let about = match s.from {
            Some(from) => match l {
                Lang::Ko => format!("{}   {from}에서 읽은 값에서 바꾼 것만 여기에 저장합니다", s.name),
                Lang::En => format!("{}   Only what differs from {from} is kept here", s.name),
            },
            None => s.name.clone(),
        };
        v_flex()
            .child(self.sheet_head("server", Tone::Teal, l.pick("톰캣 설정", "Tomcat settings").into(), &about, cx))
            .child(
                v_flex()
                    .pb_3()
                    .child(row(l.pick("톰캣", "Tomcat").into(), Some(safe), pick.into_any_element()))
                    .child(row(
                        l.pick("HTTP 포트", "HTTP port").into(),
                        None,
                        Input::new(&s.port).small().into_any_element(),
                    ))
                    .children(apps)
                    .child(row(
                        l.pick("VM 옵션", "VM options").into(),
                        None,
                        Input::new(&s.vm).small().into_any_element(),
                    ))
                    .children(
                        s.error
                            .clone()
                            .map(|e| div().px_5().pt_1().text_size(px(12.5)).text_color(Tone::Red.color(cx)).child(e)),
                    ),
            )
            .child(
                self.sheet_foot(cx)
                    .child(div().flex_1())
                    .child(self.later(l.pick("취소", "Cancel"), cx))
                    .child(
                        Button::new("server-save")
                            .when(s.then.is_none(), |b| b.primary())
                            .when(s.then.is_some(), |b| b.outline())
                            .small()
                            .label(l.pick("저장", "Save"))
                            .on_click(cx.listener(|t, _, w, cx| t.save_server(false, w, cx))),
                    )
                    .when_some(s.then, |d, debug| {
                        let name = if debug {
                            l.pick("저장하고 디버그", "Save and debug")
                        } else {
                            l.pick("저장하고 실행", "Save and run")
                        };
                        d.child(
                            Button::new("server-run")
                                .primary()
                                .small()
                                .label(name)
                                .on_click(cx.listener(|t, _, w, cx| t.save_server(true, w, cx))),
                        )
                    }),
            )
            .into_any_element()
    }

    // ── 그리기 ──────────────────────────────────────────────

    /// 뒤를 가리고 가운데에 띄운다.
    pub(super) fn sheet_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (width, body) = match self.sheet.as_ref()? {
            Sheet::Import(s) => (px(620.), self.import_body(s, cx)),
            // 커밋은 바뀐 내용을 보면서 하므로 목록 자리에 띄운다.
            Sheet::Commit(_) => return None,
            Sheet::Branch(s) => (px(440.), self.branch_body(s, cx)),
            Sheet::Server(s) => (px(620.), self.server_body(s, cx)),
        };
        let t = cx.theme();
        let shade = hsla(0., 0., 0., if t.is_dark() { 0.5 } else { 0.28 });
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(shade)
                .child(
                    v_flex()
                        .w(width)
                        .max_w(relative(0.94))
                        .max_h(relative(0.86))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(t.border)
                        .bg(t.background)
                        .shadow_lg()
                        .overflow_hidden()
                        .child(body),
                )
                .into_any_element(),
        )
    }

    fn sheet_head(&self, picture: &str, tone: Tone, title: String, about: &str, cx: &App) -> Div {
        v_flex()
            .px_5()
            .pt_4()
            .pb_3()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(icon(picture).size(px(17.)).flex_none().text_color(tone.color(cx)))
                    .child(div().text_size(px(15.)).font_semibold().child(title)),
            )
            .child(div().text_size(px(12.5)).text_color(cx.theme().muted_foreground).child(about.to_string()))
    }

    fn sheet_foot(&self, cx: &App) -> Div {
        h_flex()
            .px_5()
            .py_3()
            .gap_2()
            .items_center()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
    }

    fn later(&self, name: &str, cx: &mut Context<Self>) -> Button {
        Button::new("sheet-close")
            .ghost()
            .small()
            .label(name.to_string())
            .on_click(cx.listener(|t, _, w, cx| t.close_sheet(w, cx)))
    }

    fn import_body(&self, s: &ImportSheet, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let Some(o) = s.offer() else { return div().into_any_element() };
        let mut rows: Vec<AnyElement> = vec![];
        let mut row =
            |p: Part,
             picture: &str,
             tone: Tone,
             name: &str,
             value: Vec<String>,
             extra: Option<AnyElement>,
             usable: bool,
             cx: &mut Context<Self>| {
                let on = s.on(p) && usable;
                rows.push(
                    h_flex()
                        .px_5()
                        .py_2()
                        .gap_3()
                        .items_start()
                        .child(div().pt(px(3.)).child(
                            Checkbox::new(("part", p as usize)).checked(on).disabled(!usable).on_click(cx.listener(
                                move |t, on: &bool, _, cx| {
                                    if let Some(Sheet::Import(s)) = &mut t.sheet {
                                        if *on {
                                            s.off.remove(&p)
                                        } else {
                                            s.off.insert(p)
                                        };
                                    }
                                    cx.notify();
                                },
                            )),
                        ))
                        .child(icon(picture).size(px(15.)).mt(px(2.)).flex_none().text_color(tone.color(cx)))
                        .child(div().w(px(96.)).flex_none().font_semibold().child(name.to_string()))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .children(value.into_iter().enumerate().map(|(i, v)| {
                                    div().when(i > 0, |d| d.text_size(px(12.)).text_color(muted)).child(v)
                                }))
                                .children(extra),
                        )
                        .into_any_element(),
                );
            };
        if let Some(j) = &o.java {
            let jdk = s.jdk.as_ref().or(j.jdk.as_ref());
            let value = match jdk {
                Some(x) => vec![format!("{}  →  JDK {}", j.name, x.version), x.home.display().to_string()],
                None => vec![
                    j.name.clone(),
                    l.pick(
                        "이 컴퓨터에서 찾지 못했습니다. 아래에서 고르세요",
                        "Not found on this computer. Pick one below",
                    )
                    .into(),
                ],
            };
            let view = cx.entity();
            let label = if jdk.is_some() {
                l.pick("다른 JDK 고르기", "Pick another JDK")
            } else {
                l.pick("JDK 고르기", "Pick a JDK")
            };
            let pick = h_flex()
                .pt_1()
                .child(
                    Button::new("import-jdk")
                        .xsmall()
                        .outline()
                        .label(label)
                        .dropdown_caret(true)
                        .dropdown_menu(move |menu, _, cx| import_jdks(&view, menu, cx)),
                )
                .into_any_element();
            row(Part::Java, "coffee", Tone::Orange, l.pick("자바", "Java"), value, Some(pick), jdk.is_some(), cx);
        }
        if !o.configs.is_empty() {
            let names = o.configs.iter().take(6).cloned().collect::<Vec<_>>().join(", ");
            let rest = o.configs.len().saturating_sub(6);
            let mut v = vec![if rest > 0 { format!("{names} +{rest}") } else { names }];
            if let Some(n) = &o.selected {
                v.push(format!("{}: {n}", l.pick("처음 고를 것", "Selected")));
            }
            row(Part::Configs, "play", Tone::Green, l.pick("실행 구성", "Run configs"), v, None, true, cx);
        }
        let offline = l.pick("오프라인 모드", "offline mode");
        let place = |name: &str, p: &Option<PathBuf>| p.as_ref().map(|p| format!("{name}: {}", p.display()));
        if let Some(g) = &o.gradle {
            let mut v: Vec<String> = vec![];
            v.extend(place(l.pick("설치 폴더", "Installation"), &g.home));
            v.extend(place(l.pick("사용자 폴더", "User home"), &g.user_home));
            v.extend(g.offline.then(|| offline.to_string()));
            v.extend((!g.vm.is_empty()).then(|| format!("VM: {}", g.vm.join(" "))));
            row(Part::Gradle, "hammer", Tone::Teal, "Gradle", v, None, true, cx);
        }
        if let Some(m) = &o.maven {
            let mut v: Vec<String> = vec![];
            v.extend(place("settings.xml", &m.settings));
            v.extend(place(l.pick("저장소", "Repository"), &m.repository));
            v.extend(place(l.pick("설치 폴더", "Installation"), &m.home));
            v.extend(
                (!m.profiles.is_empty())
                    .then(|| format!("{}: {}", l.pick("프로필", "Profiles"), m.profiles.join(", "))),
            );
            v.extend(m.offline.then(|| offline.to_string()));
            v.extend((!m.vm.is_empty()).then(|| format!("VM: {}", m.vm.join(" "))));
            row(Part::Maven, "hammer", Tone::Teal, "Maven", v, None, true, cx);
        }
        if let Some(e) = &o.encoding {
            let about =
                l.pick("이 인코딩으로 읽고, 고쳐도 그대로 저장합니다", "Files are read and saved in this encoding");
            row(
                Part::Encoding,
                "file-text",
                Tone::Pink,
                l.pick("인코딩", "Encoding"),
                vec![e.clone(), about.into()],
                None,
                true,
                cx,
            );
        }
        let about = match l {
            Lang::Ko => format!("내 {}에서 바꾼 단축키까지 가져옵니다. 모든 프로젝트에 적용됩니다", o.ide.label()),
            Lang::En => format!("Includes keys you changed in your {}. Applies to every project", o.ide.label()),
        };
        let keys = vec![format!("{} {}", o.ide.label(), l.pick("방식", "style")), about];
        row(Part::Keys, "zap", Tone::Violet, l.pick("단축키", "Shortcuts"), keys, None, true, cx);

        let tabs = (s.offers.len() > 1).then(|| {
            div().px_5().pb_2().child(
                TabBar::new("import-ide")
                    .segmented()
                    .small()
                    .selected_index(s.at)
                    .children(s.offers.iter().map(|o| Tab::new().label(o.ide.label())))
                    .on_click(cx.listener(|t, i: &usize, _, cx| {
                        if let Some(Sheet::Import(s)) = &mut t.sheet {
                            (s.at, s.jdk) = (*i, None);
                        }
                        cx.notify();
                    })),
            )
        });
        let title = match l {
            Lang::Ko => format!("{}에서 쓰던 설정을 찾았습니다", o.ide.label()),
            Lang::En => format!("Found your {} settings", o.ide.label()),
        };
        let about = l.pick(
            "고른 것만 beanlens에 적용합니다. IDE의 파일은 바꾸지 않습니다",
            "Only what you pick is applied here. The IDE's own files are not changed",
        );
        v_flex()
            .size_full()
            .child(self.sheet_head("import", Tone::Blue, title, about, cx))
            .children(tabs)
            .child(v_flex().id("import-rows").flex_1().min_h_0().overflow_y_scroll().pb_2().children(rows))
            .child(
                self.sheet_foot(cx)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(muted)
                            .child(o.from.display().to_string()),
                    )
                    .child(self.later(l.pick("나중에", "Not now"), cx))
                    .child(
                        Button::new("import-apply")
                            .primary()
                            .small()
                            .label(l.pick("고른 설정 적용", "Apply selected"))
                            .on_click(cx.listener(|t, _, w, cx| t.apply_import(w, cx))),
                    ),
            )
            .into_any_element()
    }

    /// 목록 자리에 뜨는 커밋 창
    pub(super) fn commit_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(Sheet::Commit(s)) = &self.sheet else { return None };
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let state = self.repo();
        let picked = s.files.iter().filter(|f| f.2).count();
        let empty = s.message.read(cx).value().trim().is_empty();
        let ready = !empty && (picked > 0 || s.amend);
        let all = picked == s.files.len();
        let branch = state.as_ref().and_then(|s| s.branch.clone().or(s.detached.clone())).unwrap_or_default();
        let title = match l {
            Lang::Ko => format!("{branch}에 커밋"),
            Lang::En => format!("Commit to {branch}"),
        };
        let about = l.pick(
            "고른 파일만 커밋합니다. 파일 이름을 누르면 바뀐 내용을 볼 수 있습니다",
            "Only the selected files are committed. Click a name to see what changed",
        );
        let head = h_flex()
            .px_5()
            .py_1p5()
            .gap_3()
            .items_center()
            .border_y_1()
            .border_color(border)
            .text_size(px(12.5))
            .child(Checkbox::new("commit-all").checked(all && picked > 0).indeterminate(picked > 0 && !all).on_click(
                cx.listener(move |t, _: &bool, _, cx| {
                    if let Some(Sheet::Commit(s)) = &mut t.sheet {
                        s.files.iter_mut().for_each(|f| f.2 = !all);
                    }
                    cx.notify();
                }),
            ))
            .child(match l {
                Lang::Ko => format!("파일 {}개 가운데 {picked}개", s.files.len()),
                Lang::En => format!("{picked} of {} files", s.files.len()),
            });
        let rows = s.files.iter().enumerate().map(|(i, (path, status, on))| {
            let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
            let (picture, tone) = look::file(name);
            let p = path.clone();
            h_flex()
                .px_5()
                .h(px(26.))
                .gap_2()
                .items_center()
                .child(Checkbox::new(("commit-file", i)).checked(*on).on_click(cx.listener(
                    move |t, on: &bool, _, cx| {
                        if let Some(Sheet::Commit(s)) = &mut t.sheet {
                            s.files[i].2 = *on;
                        }
                        cx.notify();
                    },
                )))
                .child(
                    h_flex()
                        .id(("commit-name", i))
                        .flex_1()
                        .min_w_0()
                        .gap_1p5()
                        .items_center()
                        .cursor_pointer()
                        .child(icon(picture).size(px(14.)).flex_none().text_color(tone.color(cx)))
                        .child(div().flex_none().max_w(relative(0.6)).truncate().child(name.to_string()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(muted)
                                .child(dir.to_string()),
                        )
                        .on_click(cx.listener(move |t, _, w, cx| {
                            t.compare("HEAD".into(), None, vec![p.clone()], w, cx);
                        })),
                )
                .child(look::status_chip(l, *status, cx))
        });
        let busy = state.as_ref().and_then(|s| s.busy).map(|b| {
            div().px_5().pb_2().text_size(px(12.)).text_color(Tone::Orange.color(cx)).child(match l {
                Lang::Ko => format!("끝나지 않은 {b}이 있습니다. 커밋하면 스테이징된 것까지 모두 들어갑니다"),
                Lang::En => format!("A {b} is in progress. Everything staged goes into this commit"),
            })
        });
        let can_push = state.as_ref().is_some_and(|s| !s.remotes.is_empty());
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(self.sheet_head("git-commit-horizontal", Tone::Blue, title, about, cx))
            .children(busy)
            .child(head)
            .child(
                v_flex()
                    .id("commit-files")
                    .min_h(px(60.))
                    .flex_1()
                    .overflow_y_scroll()
                    .py_1()
                    .when(s.files.is_empty(), |d| {
                        d.child(
                            div()
                                .px_5()
                                .py_2()
                                .text_color(muted)
                                .child(l.pick("바뀐 파일이 없습니다", "Nothing has changed")),
                        )
                    })
                    .children(rows),
            )
            .child(
                v_flex()
                    .px_5()
                    .py_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(border)
                    .child(Textarea::new(&s.message).h(px(92.)))
                    .child(
                        Checkbox::new("amend")
                            .checked(s.amend)
                            .label(l.pick("마지막 커밋을 고치기 (amend)", "Amend the last commit"))
                            .on_click(cx.listener(|t, _: &bool, w, cx| t.toggle_amend(w, cx))),
                    ),
            )
            .child(
                self.sheet_foot(cx)
                    .child(div().flex_1())
                    .child(self.later(l.pick("취소", "Cancel"), cx))
                    .when(can_push, |d| {
                        d.child(
                            Button::new("commit-push")
                                .outline()
                                .small()
                                .disabled(!ready)
                                .label(l.pick("커밋하고 올리기", "Commit and push"))
                                .on_click(cx.listener(|t, _, w, cx| t.commit(true, w, cx))),
                        )
                    })
                    .child(
                        Button::new("commit-now")
                            .primary()
                            .small()
                            .disabled(!ready)
                            .label(l.pick("커밋", "Commit"))
                            .on_click(cx.listener(|t, _, w, cx| t.commit(false, w, cx))),
                    ),
            )
            .into_any_element()
            .into()
    }

    fn branch_body(&self, s: &vcs::BranchSheet, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let from = match &s.from {
            Some(c) => format!("{} {}", c.short(), c.subject),
            None => self.repo().and_then(|r| r.branch.clone()).unwrap_or_else(|| "HEAD".into()),
        };
        let about = format!("{}: {from}", l.pick("시작하는 곳", "Starts from"));
        v_flex()
            .child(self.sheet_head(
                "git-branch-plus",
                Tone::Green,
                l.pick("새 브랜치", "New branch").into(),
                &about,
                cx,
            ))
            .child(
                v_flex().px_5().pb_4().gap_2().child(Input::new(&s.name)).children(
                    s.error.clone().map(|e| div().text_size(px(12.)).text_color(Tone::Red.color(cx)).child(e)),
                ),
            )
            .child(
                self.sheet_foot(cx).child(div().flex_1()).child(self.later(l.pick("취소", "Cancel"), cx)).child(
                    Button::new("branch-create")
                        .primary()
                        .small()
                        .label(l.pick("만들고 옮기기", "Create and switch"))
                        .on_click(cx.listener(|t, _, w, cx| t.create_branch(w, cx))),
                ),
            )
            .into_any_element()
    }
}

/// 가져오기 창에서 대신 쓸 JDK 고르기
fn import_jdks(
    view: &Entity<Workspace>,
    mut menu: gpui_kit::component::menu::PopupMenu,
    cx: &App,
) -> gpui_kit::component::menu::PopupMenu {
    let this = view.read(cx);
    let l = this.lang;
    let machine = jdk::Machine::read(this.root.as_deref());
    menu = menu.max_h(px(360.)).scrollable(true);
    let set = |j: Jdk| {
        let view = view.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            view.update(cx, |t, cx| {
                if let Some(Sheet::Import(s)) = &mut t.sheet {
                    s.jdk = Some(j.clone());
                    s.off.remove(&Part::Java);
                }
                cx.notify();
            })
        }
    };
    for j in machine.installed.iter().rev() {
        menu =
            menu.item(PopupMenuItem::new(format!("JDK {}   {}", j.version, j.home.display())).on_click(set(j.clone())));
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
