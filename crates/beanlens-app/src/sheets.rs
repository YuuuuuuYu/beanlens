//! 화면 위에 뜨는 창: IDE 설정 가져오기, 커밋, 새 브랜치.

use super::debug_view::update_name;
use super::env_grid::{self, EnvGrid};
use super::*;
use beanlens_core::run::RunKind;
use beanlens_core::run::ide::{self, Ide, Offer, Options};
use beanlens_core::run::jdk::{self, Jdk};
use beanlens_core::run::server::{self, Saved, Tomcat, Update};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Textarea;
use look::icon;

pub enum Sheet {
    Import(ImportSheet),
    Commit(vcs::CommitSheet),
    Branch(vcs::BranchSheet),
    Server(Box<ServerSheet>),
}

/// 톰캣 설정
pub struct ServerSheet {
    /// 실행 구성의 이름
    pub name: String,
    pub found: Vec<Tomcat>,
    /// 지금 쓸 톰캣
    pub home: Option<Tomcat>,
    /// 사용자가 이 폴더를 골랐다. 아니면 저절로 정해진 것이다
    pub picked: bool,
    pub port: Entity<InputState>,
    pub jdks: Vec<Jdk>,
    /// 직접 고른 JRE. 없으면 IDE나 프로젝트의 것
    pub jre: Option<PathBuf>,
    pub jmx: Entity<InputState>,
    pub vm: Entity<InputState>,
    /// IDE의 실행 구성에 적힌 환경 변수
    pub ide_env: Vec<(String, String)>,
    /// 여기서 더하거나 바꾼 환경 변수
    pub vars: Vec<(String, String)>,
    /// 열려 있는 환경 변수 표
    pub grid: Option<EnvGrid>,
    pub apps: Vec<SheetApp>,
    pub build: bool,
    pub tasks: Entity<InputState>,
    pub browse: bool,
    pub url: Entity<InputState>,
    pub update: Update,
    pub leave: Update,
    /// IDE에 적힌 그대로의 값. 이것과 다른 것만 저장한다
    pub written: server::Server,
    /// 저장하면 이어서 실행할지. 참이면 디버그
    pub then: Option<bool>,
    pub error: Option<String>,
}

pub struct SheetApp {
    pub name: String,
    pub path: Entity<InputState>,
    /// war 파일로 올릴지. 만들어진 파일을 그대로 올리는 것은 고를 것이 없다
    pub packed: Option<bool>,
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
        // 환경 변수 표가 떠 있으면 그것만 닫는다.
        if !self.close_env_grid()
            && let Some(Sheet::Import(_)) = self.sheet.take()
        {
            self.remember_asked();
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
        for i in (0..self.codes.len()).rev().filter(|i| !self.codes[*i].dirty).collect::<Vec<_>>() {
            self.close_code(i, cx);
        }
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
        let root = self.root.clone();
        let job = cx.background_executor().spawn(async move {
            let found = server::installed(&m.project.root);
            let jdks = jdk::Machine::read(root.as_deref()).installed;
            let mut now = c.clone();
            server::resolve(&mut now, &m.project, saved.as_ref(), &found);
            (c, now, found, jdks, saved)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (c, now, found, jdks, saved) = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let ide_env = env_grid::once(&c.env);
                let (RunKind::Server(old), RunKind::Server(now)) = (&c.kind, &now.kind) else { return };
                let l = this.lang;
                let saved = saved.unwrap_or_default();
                let input = |v: String, hint: &str, window: &mut Window, cx: &mut Context<Self>| {
                    let hint = hint.to_string();
                    cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(v))
                };
                let number = |n: Option<u16>| n.map(|p| p.to_string()).unwrap_or_default();
                let port = input(number(now.port), l.pick("server.xml에 적힌 대로", "As in server.xml"), window, cx);
                let jmx = input(number(now.jmx), l.pick("끔", "Off"), window, cx);
                let shown = |p: &str| if p.is_empty() { "/".to_string() } else { p.to_string() };
                let apps = now
                    .apps
                    .iter()
                    .map(|a| SheetApp {
                        name: a.name.clone(),
                        path: input(shown(&a.path), "/", window, cx),
                        packed: a.ready.is_none().then_some(a.packed),
                    })
                    .collect();
                let vm = input(server::join_args(&now.vm), "-Xmx1g -Dspring.profiles.active=local", window, cx);
                let tasks = input(
                    server::join_args(&now.tasks),
                    l.pick("추가로 할 Gradle 작업이나 Maven 골", "Extra Gradle tasks or Maven goals"),
                    window,
                    cx,
                );
                let url = input(
                    now.url.clone().unwrap_or_default(),
                    l.pick("비우면 첫 애플리케이션의 주소", "Empty: the first application's address"),
                    window,
                    cx,
                );
                let home = now.home.as_ref().and_then(|h| Tomcat::at(h));
                let picked = saved.home.is_some() && saved.home == now.home;
                this.sheet = Some(Sheet::Server(Box::new(ServerSheet {
                    name,
                    found,
                    home,
                    picked,
                    port,
                    jdks,
                    jre: saved.java_home.clone(),
                    jmx,
                    vm,
                    ide_env,
                    vars: env_grid::once(&saved.variables()),
                    grid: None,
                    apps,
                    build: !now.skip_build,
                    tasks,
                    browse: now.browse,
                    url,
                    update: now.update.unwrap_or(Update::Restart),
                    leave: now.leave.unwrap_or(Update::Nothing),
                    written: old.clone(),
                    then,
                    error: None,
                })));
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
                        let why =
                            this.t("톰캣 폴더가 아닙니다 (bin, lib 없음)", "Not a Tomcat folder (no bin and lib)");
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
        let read = |i: &Entity<InputState>| i.read(cx).value().trim().to_string();
        let number = |text: String| match text.parse::<u16>() {
            Ok(p) if p > 0 => Ok(Some(p)),
            _ if text.is_empty() => Ok(None),
            _ => Err(()),
        };
        let (Ok(port), Ok(jmx)) = (number(read(&s.port)), number(read(&s.jmx))) else {
            s.error = Some(l.pick("포트는 1부터 65535까지의 숫자입니다", "A port is a number from 1 to 65535").into());
            return cx.notify();
        };
        if run && s.home.is_none() {
            s.error = Some(l.pick("톰캣 폴더를 먼저 고르세요", "Pick a Tomcat folder first").into());
            return cx.notify();
        }
        let old = &s.written;
        let paths = s.apps.iter().zip(&old.apps).filter_map(|(a, o)| {
            let p = server::context(&read(&a.path));
            (p != o.path).then(|| (a.name.clone(), p))
        });
        let packed = s.apps.iter().zip(&old.apps).filter_map(|(a, o)| {
            let p = a.packed?;
            (p != o.packed).then(|| (a.name.clone(), p))
        });
        let (vm, url, tasks) = (read(&s.vm), read(&s.url), read(&s.tasks));
        let saved = Saved {
            home: s.home.as_ref().filter(|_| s.picked).map(|t| t.home.clone()),
            port: port.filter(|p| Some(*p) != old.port),
            paths: paths.collect(),
            packed: packed.collect(),
            vm: (vm != server::join_args(&old.vm)).then_some(vm),
            java_home: s.jre.clone(),
            jmx: (jmx != old.jmx).then_some(jmx.unwrap_or(0)),
            browse: (s.browse != old.browse).then_some(s.browse),
            url: (url != old.url.clone().unwrap_or_default()).then_some(url),
            build: (s.build == old.skip_build).then_some(s.build),
            tasks: (tasks != server::join_args(&old.tasks)).then_some(tasks),
            env: None,
            vars: s.vars.clone(),
            update: Some(s.update).filter(|u| *u != old.update.unwrap_or(Update::Restart)),
            leave: Some(s.leave).filter(|u| *u != old.leave.unwrap_or(Update::Nothing)),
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

    /// 고치고 있는 톰캣 설정
    fn server_sheet(&mut self, f: impl FnOnce(&mut ServerSheet), cx: &mut Context<Self>) {
        if let Some(Sheet::Server(s)) = &mut self.sheet {
            f(s);
        }
        cx.notify();
    }

    fn server_body(&self, s: &ServerSheet, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let part = |name: &str| {
            div().px_5().pt_3().pb_1().text_size(px(11.5)).font_semibold().text_color(muted).child(name.to_string())
        };
        let row = |name: String, body: AnyElement| {
            h_flex()
                .px_5()
                .py_1()
                .gap_3()
                .items_center()
                .child(div().w(px(110.)).flex_none().font_semibold().child(name))
                .child(div().flex_1().min_w_0().child(body))
        };
        let text = |name: &str, i: &Entity<InputState>| row(name.to_string(), Input::new(i).small().into_any_element());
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
        let auto = l.pick("IDE나 프로젝트의 JDK", "The IDE's or project's JDK");
        let jre = match &s.jre {
            Some(h) => match s.jdks.iter().find(|j| j.home == *h) {
                Some(j) => format!("JDK {}   {}", j.version, h.display()),
                None => h.display().to_string(),
            },
            None => auto.to_string(),
        };
        let (view, jdks, chosen) = (cx.entity(), s.jdks.clone(), s.jre.clone());
        let jre = Button::new("pick-jre").outline().small().max_w_full().label(jre).dropdown_caret(true).dropdown_menu(
            move |menu, _, _| {
                let pick = |home: Option<PathBuf>| {
                    let view = view.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        view.update(cx, |w, cx| w.server_sheet(|s| s.jre = home.clone(), cx))
                    }
                };
                let mut menu = menu.max_h(px(360.)).scrollable(true);
                menu = menu.item(PopupMenuItem::new(auto).checked(chosen.is_none()).on_click(pick(None))).separator();
                for j in jdks.iter().rev() {
                    let name = format!("JDK {}   {}", j.version, j.home.display());
                    let on = chosen.as_ref() == Some(&j.home);
                    menu = menu.item(PopupMenuItem::new(name).checked(on).on_click(pick(Some(j.home.clone()))));
                }
                menu
            },
        );
        let one = s.apps.len() == 1;
        let mut apps = vec![];
        for (i, a) in s.apps.iter().enumerate() {
            if !one {
                apps.push(div().px_5().pt_1().font_semibold().child(a.name.clone()));
            }
            apps.push(text(l.pick("컨텍스트 경로", "Context path"), &a.path));
            if let Some(packed) = a.packed {
                let kinds = TabBar::new(("artifact", i))
                    .segmented()
                    .small()
                    .selected_index(usize::from(packed))
                    .child(Tab::new().label(l.pick("펼친 채 (war exploded)", "Exploded (war exploded)")))
                    .child(Tab::new().label(l.pick("war 파일", "war file")))
                    .on_click(cx.listener(move |t, at: &usize, _, cx| {
                        let packed = *at == 1;
                        t.server_sheet(|s| s.apps[i].packed = Some(packed), cx)
                    }));
                apps.push(row(l.pick("아티팩트", "Artifact").into(), h_flex().child(kinds).into_any_element()));
            }
        }
        let checked =
            |id: &'static str, name: &str, on: bool, set: fn(&mut ServerSheet, bool), cx: &mut Context<Self>| {
                Checkbox::new(id)
                    .checked(on)
                    .label(name.to_string())
                    .on_click(cx.listener(move |t, on: &bool, _, cx| t.server_sheet(|s| set(s, *on), cx)))
            };
        let build = checked("server-build", l.pick("빌드", "Build"), s.build, |s, on| s.build = on, cx);
        let browse =
            checked("server-browse", l.pick("브라우저 열기", "Open browser"), s.browse, |s, on| s.browse = on, cx);
        let with_box = |b: Checkbox, i: &Entity<InputState>| {
            h_flex()
                .px_5()
                .py_1()
                .gap_3()
                .items_center()
                .child(div().w(px(110.)).flex_none().child(b))
                .child(div().flex_1().min_w_0().child(Input::new(i).small()))
        };
        let pick_update = |id: &'static str,
                           among: &'static [Update],
                           on: Update,
                           set: fn(&mut ServerSheet, Update),
                           cx: &mut Context<Self>| {
            let mut bar =
                TabBar::new(id).segmented().small().selected_index(among.iter().position(|a| *a == on).unwrap_or(0));
            for a in among {
                bar = bar.child(Tab::new().label(update_name(*a, l)));
            }
            h_flex()
                .child(bar.on_click(cx.listener(move |t, at: &usize, _, cx| {
                    if let Some(a) = among.get(*at).copied() {
                        t.server_sheet(|s| set(s, a), cx)
                    }
                })))
                .into_any_element()
        };
        const PRESS: &[Update] = &[Update::Resources, Update::Classes, Update::Redeploy, Update::Restart];
        const LEAVE: &[Update] = &[Update::Nothing, Update::Resources, Update::Classes];
        let press = pick_update("server-update", PRESS, s.update, |s, a| s.update = a, cx);
        let leave = pick_update("server-leave", LEAVE, s.leave, |s, a| s.leave = a, cx);
        v_flex()
            .child(self.sheet_head(
                "server",
                Tone::Teal,
                l.pick("톰캣 설정", "Tomcat settings").into(),
                Some(&s.name),
                cx,
            ))
            .child(
                v_flex()
                    .id("server-rows")
                    .max_h(px(520.))
                    .overflow_y_scroll()
                    .pb_3()
                    .child(part(l.pick("서버", "Server")))
                    .child(row(l.pick("톰캣", "Tomcat").into(), pick.into_any_element()))
                    .child(row("JRE".into(), jre.into_any_element()))
                    .child(text(l.pick("HTTP 포트", "HTTP port"), &s.port))
                    .child(text(l.pick("JMX 포트", "JMX port"), &s.jmx))
                    .child(text(l.pick("VM 옵션", "VM options"), &s.vm))
                    .child(row(l.pick("환경 변수", "Environment").into(), self.env_summary(s, cx)))
                    .child(part(l.pick("배포", "Deployment")))
                    .children(apps)
                    .child(part(l.pick("실행 전", "Before launch")))
                    .child(with_box(build, &s.tasks))
                    .child(part(l.pick("실행 후", "After launch")))
                    .child(with_box(browse, &s.url))
                    .child(part(l.pick("떠 있는 동안", "While running")))
                    .child(row(l.pick("업데이트", "Update").into(), press))
                    .child(row(l.pick("창을 벗어날 때", "On leaving").into(), leave)),
            )
            .children(
                s.error
                    .clone()
                    .map(|e| div().px_5().py_1().text_size(px(12.5)).text_color(Tone::Red.color(cx)).child(e)),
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
        // 설정 창 위에 겹쳐 뜨는 환경 변수 표
        let over = match self.sheet.as_ref()? {
            Sheet::Server(s) => s.grid.as_ref().map(|g| self.env_grid_body(g, cx)),
            _ => None,
        };
        let t = cx.theme();
        let shade = hsla(0., 0., 0., if t.is_dark() { 0.5 } else { 0.28 });
        let window = |width: Pixels, body: AnyElement| {
            div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(shade).child(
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
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .child(window(width, body))
                .children(over.map(|b| window(px(600.), b)))
                .into_any_element(),
        )
    }

    pub(super) fn sheet_head(&self, picture: &str, tone: Tone, title: String, about: Option<&str>, cx: &App) -> Div {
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
            .children(
                about.map(|a| div().text_size(px(12.5)).text_color(cx.theme().muted_foreground).child(a.to_string())),
            )
    }

    pub(super) fn sheet_foot(&self, cx: &App) -> Div {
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
                None => vec![j.name.clone(), l.pick("이 컴퓨터에 없음", "Not found on this computer").into()],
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
                v.push(format!("{}: {n}", l.pick("선택됨", "Selected")));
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
            row(Part::Encoding, "file-text", Tone::Pink, l.pick("인코딩", "Encoding"), vec![e.clone()], None, true, cx);
        }
        let keys = vec![format!("{} {}", o.ide.label(), l.pick("방식", "style"))];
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
            Lang::Ko => format!("{} 설정 가져오기", o.ide.label()),
            Lang::En => format!("Import {} settings", o.ide.label()),
        };
        v_flex()
            .size_full()
            .child(self.sheet_head("import", Tone::Blue, title, None, cx))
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
                            .label(l.pick("적용", "Apply"))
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
            .child(format!("{picked} / {}", s.files.len()));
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
                Lang::Ko => format!("{b} 진행 중: 스테이징된 파일이 모두 커밋됩니다"),
                Lang::En => format!("{b} in progress: everything staged is committed"),
            })
        });
        let can_push = state.as_ref().is_some_and(|s| !s.remotes.is_empty());
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(self.sheet_head("git-commit-horizontal", Tone::Blue, title, None, cx))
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
                        d.child(div().px_5().py_2().text_color(muted).child(l.pick("변경 없음", "No changes")))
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
                            .label(l.pick("마지막 커밋 수정 (amend)", "Amend last commit"))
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
                Some(&about),
                cx,
            ))
            .child(v_flex().px_5().pb_4().gap_2().child(Input::new(&s.name)).children(
                s.error.as_ref().map(|e| div().text_size(px(12.)).text_color(Tone::Red.color(cx)).child(e.text(l))),
            ))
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
