//! 실행 구성과 디버깅: 상태와 동작.

use super::*;
use beanlens_core::facts::Lang as Source;
use beanlens_core::parse::lines::breakable;
use beanlens_core::project::FileData;
use beanlens_core::run::{self, PlanError, RunConfig, RunKind, ide, jdk, server};
use beanlens_debug::{Breakpoint, Command, Debugger, Depth, Event, Frame, Sink, Sources, Stop, Variable};
use beanlens_run::Step;
use std::path::Path;

/// 소스에 걸어 둔 중단점
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bp {
    pub id: u64,
    pub path: String,
    pub line: u32,
    /// 줄의 내용. 위아래에 줄이 생겨도 이것으로 따라간다
    pub text: String,
    /// 실행 중인 JVM이 아는 줄. 소스를 고쳐도 이미 떠 있는 코드의 줄은 그대로다
    pub jvm_line: u32,
    /// JVM에 실제로 걸린 곳의 수. 디버깅 중이 아니면 `None`
    pub places: Option<usize>,
}

/// 멈춘 곳을 지금 소스에서 찾은 결과
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Here {
    pub path: String,
    pub line: u32,
    /// 거짓이면 그 줄이 바뀌어 정확한 자리를 모른다
    pub sure: bool,
}

pub struct Session {
    pub d: Debugger,
    /// 우리가 띄운 작업. 떠 있는 JVM에 붙었으면 없다
    pub job: Option<JobId>,
    pub title: String,
    pub connected: bool,
    /// 실행할 때의 소스. 그 뒤에 고쳐도 멈춘 줄을 찾을 수 있다
    pub started_with: HashMap<String, String>,
    pub here: Option<Here>,
    pub stop: Option<Stop>,
    pub frame: usize,
    pub vars: Option<Vec<Variable>>,
    pub children: HashMap<u64, Vec<Variable>>,
    /// 펼친 변수의 위치
    pub open: HashSet<String>,
    pub all_frames: bool,
    pub _tasks: [Task<()>; 2],
}

/// 주소의 서버가 요청에 답하는지. 톰캣은 다 뜨기 전에도 접속은 받는다.
fn answers(url: &str) -> bool {
    use std::io::{Read as _, Write as _};
    use std::net::{TcpStream, ToSocketAddrs as _};
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let (at, path) = rest.split_once('/').unwrap_or((rest, ""));
    let usual = if scheme == "https" { 443 } else { 80 };
    let at = if at.contains(':') { at.to_string() } else { format!("{at}:{usual}") };
    let wait = Duration::from_secs(2);
    let Some(mut s) =
        at.to_socket_addrs().ok().and_then(|mut a| a.find_map(|a| TcpStream::connect_timeout(&a, wait).ok()))
    else {
        return false;
    };
    // https는 접속되는 것까지만 본다.
    if scheme == "https" {
        return true;
    }
    let ask = format!("GET /{path} HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n");
    let mut first = [0; 5];
    s.set_read_timeout(Some(wait)).is_ok()
        && s.write_all(ask.as_bytes()).is_ok()
        && s.read_exact(&mut first).is_ok()
        && first == *b"HTTP/"
}

/// 계획의 것을 실행기의 것으로
fn fill_of(f: &run::Fill) -> beanlens_run::Fill {
    use beanlens_run::Part;
    let part = |p: &run::Part| match p.clone() {
        run::Part::Built { token, target, folder } => Part::Built { token, target, folder },
        run::Part::Named { token, list } => Part::Named { token, list },
        run::Part::Mounted { token, list, classes, own, copies } => Part::Mounted { token, list, classes, own, copies },
    };
    beanlens_run::Fill { from: f.from.clone(), to: f.to.clone(), parts: f.parts.iter().map(part).collect() }
}

impl Workspace {
    // ── 중단점 ──────────────────────────────────────────────

    pub(super) fn toggle_breakpoint(&mut self, line: u32, cx: &mut Context<Self>) {
        let Some(c) = self.active.map(|a| &self.codes[a]).filter(|c| !c.removed) else { return };
        let Some(lang) = source_lang(&c.path) else { return };
        let (path, text) = (c.path.clone(), c.editor.read(cx).value().to_string());
        let at = |bps: &[Bp], l: u32| bps.iter().position(|b| b.path == path && b.line == l);
        if let Some(i) = at(&self.bps, line) {
            self.bps.remove(i);
        } else {
            match breakable(lang, &text, line) {
                None => {
                    self.notice = Some(
                        self.t("이 줄에는 멈출 코드가 없습니다", "There is no code to stop at on this line").into(),
                    );
                }
                Some(l) if at(&self.bps, l).is_none() => {
                    self.next_bp += 1;
                    let content = text.lines().nth(l as usize - 1).unwrap_or("").trim().to_string();
                    let places = self.debug.as_ref().filter(|d| d.connected).map(|_| 0);
                    // 실행 중인 코드에는 실행할 때의 줄로 건다.
                    let old = self.debug.as_ref().and_then(|d| d.started_with.get(&path));
                    let jvm_line = old.and_then(|old| map_line(&text, old, l)).unwrap_or(l);
                    self.bps.push(Bp { id: self.next_bp, path, line: l, text: content, jvm_line, places });
                }
                Some(_) => {}
            }
        }
        self.send_breakpoints();
        self.mark_debug();
        cx.notify();
    }

    pub(super) fn toggle_at_cursor(&mut self, _: &ToggleBreakpoint, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = self.active.map(|a| &self.codes[a]) {
            let line = c.editor.read(cx).cursor_position().line + 1;
            self.toggle_breakpoint(line, cx);
        }
    }

    pub(super) fn clear_breakpoints(&mut self, cx: &mut Context<Self>) {
        self.bps.clear();
        self.send_breakpoints();
        self.mark_debug();
        cx.notify();
    }

    pub(super) fn show_breakpoint(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(b) = self.bps.iter().find(|b| b.id == id) {
            let g = Goto { path: b.path.clone(), line: b.line, end_line: b.line, removed: false };
            self.title = None;
            self.open_file(&g, window, cx);
        }
    }

    fn send_breakpoints(&self) {
        let Some(d) = &self.debug else { return };
        d.d.send(Command::Breakpoints(self.wire_breakpoints()));
    }

    fn wire_breakpoints(&self) -> Vec<Breakpoint> {
        let Some(m) = &self.model else { return vec![] };
        let package = |path: &str| {
            m.project.files.iter().find(|f| f.path == path).and_then(|f| match &f.data {
                FileData::Source(_, s) => Some(s.package.clone()),
                _ => None,
            })
        };
        self.bps
            .iter()
            .filter_map(|b| {
                let file = b.path.rsplit('/').next()?.to_string();
                Some(Breakpoint { id: b.id, package: package(&b.path)?, file, line: b.jvm_line })
            })
            .collect()
    }

    /// 소스가 바뀌면 줄의 내용으로 중단점을 따라 옮긴다.
    pub(super) fn follow_breakpoints(&mut self, path: &str, text: &str) {
        let mut moved = false;
        for b in self.bps.iter_mut().filter(|b| b.path == path) {
            match relocate(text, b.line, &b.text) {
                Some(l) => {
                    moved |= l != b.line;
                    b.line = l;
                }
                None => {
                    // 그 줄 자체를 고쳤으면 자리를 지킨다.
                    let l = text.lines().nth(b.line as usize - 1).map(str::trim).unwrap_or("");
                    b.text = l.to_string();
                }
            }
        }
        if moved {
            // 두 중단점이 한 줄로 모이면 하나만 남긴다.
            let mut seen = HashSet::new();
            self.bps.retain(|b| seen.insert((b.path.clone(), b.line)));
        }
        self.mark_debug();
    }

    /// 디스크가 바뀐 뒤에 부른다. 고치는 중인 파일은 편집기의 내용을 따른다.
    pub(super) fn follow_all_breakpoints(&mut self, cx: &App) {
        let Some(root) = self.root.clone() else { return };
        let paths: BTreeSet<String> = self.bps.iter().map(|b| b.path.clone()).collect();
        for p in paths {
            let open = self.codes.iter().find(|c| c.path == p && !c.removed && c.dirty);
            let text = match open {
                Some(c) => Some(c.editor.read(cx).value().to_string()),
                None => match code::load(&root.join(&p), self.charset()) {
                    Loaded::Text(t, _) | Loaded::Lossy(t) => Some(t),
                    Loaded::Unreadable => None,
                },
            };
            match text {
                Some(t) => self.follow_breakpoints(&p, &t),
                None => self.bps.retain(|b| b.path != p),
            }
        }
    }

    /// 편집기에 중단점과 멈춘 줄을 표시한다.
    pub(super) fn mark_debug(&self) {
        let here = self.debug.as_ref().and_then(|d| d.here.as_ref().map(|h| (h, d.frame == 0)));
        for c in self.codes.iter().filter(|c| !c.removed) {
            *c.marks.breaks.borrow_mut() =
                self.bps.iter().filter(|b| b.path == c.path).map(|b| (b.line, b.places != Some(0))).collect();
            *c.marks.here.borrow_mut() = here.filter(|(h, _)| h.path == c.path).map(|(h, top)| (h.line, top));
        }
    }

    // ── 실행 구성 ───────────────────────────────────────────

    /// 위쪽 줄에서 고른 구성
    pub(super) fn config(&self) -> Option<&RunConfig> {
        let c = &self.model.as_ref()?.configs;
        let saved = self.root.as_ref().and_then(|r| self.settings.run.get(r));
        saved
            .and_then(|n| c.configs.iter().find(|c| c.name == *n))
            .or_else(|| c.configs.get(c.selected?))
            .or_else(|| c.configs.first())
    }

    pub(super) fn choose_config(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some(r) = self.root.clone() {
            self.settings.run.insert(r, name);
            self.settings.save();
        }
        self.find_java(cx);
        cx.notify();
    }

    /// 고른 구성으로 띄운, 아직 살아 있는 작업
    pub(super) fn config_job(&self) -> Option<JobId> {
        let name = &self.config()?.name;
        let id = *self.run_jobs.get(name)?;
        self.jobs.iter().any(|j| j.id == id && !j.is_done()).then_some(id)
    }

    pub(super) fn run_selected(&mut self, debug: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        let Some(c) = self.config().cloned() else {
            let why = self.t(
                "실행할 것을 찾지 못했습니다. @SpringBootApplication이 붙은 main 클래스나 IntelliJ·Eclipse 실행 구성이 있어야 합니다",
                "Nothing to run. A main class with @SpringBootApplication or an IntelliJ/Eclipse run configuration is needed",
            );
            return self.fail(why.into(), cx);
        };
        if let RunKind::Attach { host, port } = &c.kind {
            return self.attach(c.name.clone(), host.clone(), *port, window, cx);
        }
        if self.config_job().is_some() {
            return;
        }
        self.run_config(c, debug, window, cx);
    }

    pub(super) fn run_config(&mut self, mut c: RunConfig, debug: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.model.clone() else { return };
        self.autosave(cx);
        let asked = c.clone();
        let machine = jdk::Machine::read(self.root.as_deref());
        jdk::resolve_named(&mut c, &machine);
        if matches!(c.kind, RunKind::Server(_)) {
            let found = server::installed(&m.project.root);
            let saved = self.saved_server(&c.name);
            server::resolve(&mut c, &m.project, saved, &found);
            // 톰캣의 자리만 알면 되는 일이니, 안 된다고 하는 대신 고를 수 있는 창을 연다.
            if matches!(&c.kind, RunKind::Server(s) if s.home.is_none()) {
                let RunKind::Server(s) = &c.kind else { return };
                self.notice = Some(run::error(self.lang, &PlanError::NoServer(s.named.clone())));
                return self.open_server(c.name.clone(), Some(debug), window, cx);
            }
        }
        let choice = match jdk::pick(&c, &m.project, &machine, self.picked_jdk()) {
            Ok(j) => j,
            Err(e) => return self.fail(run::error(self.lang, &e), cx),
        };
        let mut port = None;
        let mut prepared = None;
        if debug {
            let (on, rx) = channel();
            match Debugger::listen(self.sources(), on) {
                Ok((d, p)) => (port, prepared) = (Some(p), Some((d, rx))),
                Err(e) => return self.fail(e.to_string(), cx),
            }
        }
        let work = Settings::file().and_then(|f| Some(f.parent()?.join("run"))).unwrap_or_else(std::env::temp_dir);
        let mut l = match run::plan(&c, &m.project, port, &work, self.lang) {
            Ok(l) => l,
            Err(e) => return self.fail(run::error(self.lang, &e), cx),
        };
        if let Some(o) = self.root.as_ref().and_then(|r| self.settings.ide.get(r)) {
            ide::apply(&mut l, o);
        }
        jdk::apply(&mut l, &choice, self.lang);
        let out = output::charset_of(&c, self.output(), self.charset());
        if let Err(e) = output::apply(&mut l, out, &m.project, &work) {
            return self.fail(run::error(self.lang, &e), cx);
        }
        let steps: Vec<Step> = l
            .steps
            .iter()
            .map(|s| Step {
                argv: s.argv.clone(),
                cwd: s.cwd.clone(),
                env: s.env.clone(),
                classpath: s.classpath.clone(),
                classpath_files: s.classpath_files.clone(),
                fill: s.fill.iter().map(fill_of).collect(),
            })
            .collect();
        let mut intro = String::new();
        for s in &l.steps {
            // 다른 JDK들의 자리는 길기만 하고 읽을 것이 없다.
            let shown: Vec<String> = s.argv.iter().filter(|a| !a.starts_with(jdk::INSTALLATIONS)).cloned().collect();
            intro.push_str(&format!("$ {}\n", run::command_line(&shown)));
        }
        l.about.iter().for_each(|a| intro.push_str(&format!("  {a}\n")));
        let cwd = l.steps.first().map(|s| s.cwd.clone()).unwrap_or_else(|| m.project.root.clone());
        let code_page = output::code_page(out);
        let spec = JobSpec { title: c.name.clone(), cwd, steps, code_page, ..Default::default() };
        let id = self.submit(spec, Some(&intro), window, cx);
        if let Some(url) = l.browse.clone() {
            self.open_when_up(id, url, cx);
        }
        self.run_jobs.insert(c.name.clone(), id);
        self.launched.insert(id, (asked, debug));
        let unsaved = self.unsaved();
        if !unsaved.is_empty() {
            let why = self.t("이번 실행에 빠진 저장 안 된 파일", "Unsaved files left out of this run");
            self.notice = Some(format!("{why}: {}", unsaved.join(", ")));
        }
        if let Some((d, rx)) = prepared {
            self.begin(d, rx, Some(id), c.name.clone(), window, cx);
        }
    }

    /// 서버가 답하면 브라우저를 연다. 띄우자마자 답하는 주소는 다른 서버의 것이라 열지 않는다.
    fn open_when_up(&mut self, id: JobId, url: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut first = true;
            loop {
                let asked = url.clone();
                let answered = cx.background_executor().spawn(async move { answers(&asked) }).await;
                if answered {
                    if !first {
                        let _ = this.update(cx, |_, cx| cx.open_url(&url));
                    }
                    return;
                }
                first = false;
                cx.background_executor().timer(Duration::from_millis(700)).await;
                let alive = this.update(cx, |t, _| t.jobs.iter().any(|j| j.id == id && !j.is_done()));
                if !alive.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// 이 프로젝트에 직접 고른 JDK
    pub(super) fn picked_jdk(&self) -> Option<&Path> {
        self.settings.jdk.get(self.root.as_ref()?).map(PathBuf::as_path)
    }

    /// `None`이면 저절로 고르게 한다.
    pub(super) fn choose_jdk(&mut self, home: Option<PathBuf>, cx: &mut Context<Self>) {
        if let Some(r) = self.root.clone() {
            match home {
                Some(h) => self.settings.jdk.insert(r, h),
                None => self.settings.jdk.remove(&r),
            };
            self.settings.save();
        }
        self.find_java(cx);
        cx.notify();
    }

    pub(super) fn browse_jdk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ask = self.t("JDK 폴더", "JDK folder").to_string();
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
                // macOS의 묶음은 안쪽에 진짜 폴더가 있다.
                let hit = [p.clone(), p.join("Contents/Home")].iter().find_map(|p| jdk::Jdk::at(p));
                match hit {
                    // 가져오기 창에서 골랐으면 아직 적용하지 않는다.
                    Some(j) if matches!(this.sheet, Some(Sheet::Import(_))) => {
                        if let Some(Sheet::Import(s)) = &mut this.sheet {
                            s.jdk = Some(j);
                            s.off.remove(&sheets::Part::Java);
                        }
                        cx.notify();
                    }
                    Some(j) => this.choose_jdk(Some(j.home), cx),
                    None => this.fail(
                        this.t(
                            "JDK 폴더가 아닙니다. bin 안에 java와 javac가 있는 폴더를 고르세요",
                            "Not a JDK. Pick the folder whose bin has java and javac",
                        )
                        .into(),
                        cx,
                    ),
                }
            });
        })
        .detach();
    }

    /// 같은 것을 다시 띄운다. 아직 떠 있으면 멈추고, 포트가 풀리도록 다 끝난 다음에 띄운다.
    pub(super) fn run_again(&mut self, id: JobId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(j) = self.jobs.iter().find(|j| j.id == id).cloned() else { return };
        if !j.is_done() {
            self.again.insert(id);
            if j.state == JobState::Running {
                self.close_job(id, window, cx);
            }
            return;
        }
        let launched = self.launched.get(&id).cloned();
        self.close_job(id, window, cx);
        match launched {
            Some((c, debug)) => self.run_config(c, debug, window, cx),
            None => self.start_job(j.command, window, cx),
        }
    }

    pub(super) fn stop_selected(&mut self, _: &StopConfigured, window: &mut Window, cx: &mut Context<Self>) {
        if self.debug.is_some() {
            self.stop_debug(window, cx);
        } else if let Some(id) = self.config_job() {
            self.close_job(id, window, cx);
        }
    }

    pub(super) fn attach(
        &mut self,
        title: String,
        host: String,
        port: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (on, rx) = channel();
        match Debugger::attach(&host, port, self.sources(), on) {
            Ok(d) => self.begin(d, rx, None, title, window, cx),
            Err(e) => self.fail(e.to_string(), cx),
        }
    }

    fn fail(&mut self, e: String, cx: &mut Context<Self>) {
        self.notice = Some(e);
        cx.notify();
    }

    fn sources(&self) -> Sources {
        let mut packages: Vec<String> = vec![];
        for f in self.model.iter().flat_map(|m| &m.project.files) {
            if let FileData::Source(_, s) = &f.data {
                packages.push(s.package.clone());
            }
        }
        packages.sort();
        packages.dedup();
        Sources { packages }
    }

    // ── 디버깅 ──────────────────────────────────────────────

    fn begin(
        &mut self,
        d: Debugger,
        rx: async_channel::Receiver<Event>,
        job: Option<JobId>,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for b in &mut self.bps {
            (b.jvm_line, b.places) = (b.line, None);
        }
        d.send(Command::Breakpoints(self.wire_breakpoints()));
        let events = cx.spawn_in(window, async move |this, cx| {
            while let Ok(e) = rx.recv().await {
                if this.update_in(cx, |this, window, cx| this.on_debug(e, window, cx)).is_err() {
                    break;
                }
            }
        });
        let (root, paths): (PathBuf, Vec<String>) = match &self.model {
            Some(m) => {
                let source = |f: &&Arc<beanlens_core::project::FileFacts>| matches!(f.data, FileData::Source(..));
                (m.project.root.clone(), m.project.files.iter().filter(source).map(|f| f.path.clone()).collect())
            }
            None => Default::default(),
        };
        let read = cx.background_executor().spawn(async move {
            let text = |p: String| Some((beanlens_core::project::read_lossy(&root.join(&p))?, p));
            paths.into_iter().filter_map(text).map(|(t, p)| (p, t)).collect::<HashMap<_, _>>()
        });
        let snapshot = cx.spawn(async move |this, cx| {
            let all = read.await;
            let _ = this.update(cx, |this, _| {
                if let Some(d) = &mut this.debug {
                    d.started_with = all;
                }
            });
        });
        self.debug = Some(Session {
            d,
            job,
            title,
            connected: false,
            started_with: HashMap::new(),
            here: None,
            stop: None,
            frame: 0,
            vars: None,
            children: HashMap::new(),
            open: HashSet::new(),
            all_frames: false,
            _tasks: [events, snapshot],
        });
        if self.settings.layout == Layout::Command && job.is_none() {
            self.set_layout(Layout::Split, window, cx);
        }
        cx.notify();
    }

    pub(super) fn on_debug(&mut self, e: Event, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &mut self.debug else { return };
        match e {
            Event::Connected(_) => {
                d.connected = true;
                self.bps.iter_mut().for_each(|b| b.places = Some(0));
            }
            Event::Bound { id, places } => {
                if let Some(b) = self.bps.iter_mut().find(|b| b.id == id) {
                    b.places = Some(places);
                }
            }
            Event::Stopped(s) => {
                d.children.clear();
                d.open.clear();
                d.all_frames = false;
                d.stop = Some(s);
                // 라이브러리 안에서 멈췄으면 그것을 부른 프로젝트 코드를 먼저 보여준다.
                let own = d.stop.as_ref().and_then(|s| s.frames.iter().position(|f| f.file.is_some()));
                if self.settings.layout == Layout::Command {
                    self.set_layout(Layout::Split, window, cx);
                }
                self.select_frame(own.unwrap_or(0), window, cx);
                window.activate_window();
            }
            Event::Resumed => {
                (d.stop, d.vars, d.here) = (None, None, None);
            }
            Event::Locals { stop, frame, vars } => {
                if d.stop.as_ref().is_some_and(|s| s.no == stop) && d.frame == frame {
                    d.vars = Some(vars);
                }
            }
            Event::Children { stop, object, vars } => {
                if d.stop.as_ref().is_some_and(|s| s.no == stop) {
                    d.children.insert(object, vars);
                }
            }
            Event::Disconnected => {
                (d.stop, d.vars, d.here, d.connected) = (None, None, None, false);
                self.bps.iter_mut().for_each(|b| b.places = None);
                if d.job.is_none() {
                    self.debug = None;
                }
            }
            Event::Failed(e) => {
                self.debug = None;
                self.notice =
                    Some(format!("{}: {e}", self.t("디버거를 연결하지 못했습니다", "Could not attach the debugger")));
            }
        }
        self.mark_debug();
        cx.notify();
    }

    pub(super) fn select_frame(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &mut self.debug else { return };
        if d.stop.as_ref().is_none_or(|s| i >= s.frames.len()) {
            return;
        }
        d.frame = i;
        d.vars = None;
        d.open.clear();
        d.d.send(Command::Locals { frame: i });
        self.locate_stop(cx);
        if let Some(Here { path, line, .. }) = self.debug.as_ref().and_then(|d| d.here.clone()) {
            self.title = None;
            // 이미 보고 있는 파일이면 화면을 덜 흔든다.
            let same = self.active.is_some_and(|a| self.codes[a].path == path && !self.codes[a].removed);
            if !same || !self.is_visible(line, cx) {
                self.open_file(&Goto { path, line, end_line: line, removed: false }, window, cx);
            }
            if let Some(c) = self.active.map(|a| &mut self.codes[a]) {
                c.show_diff = false;
            }
        }
        self.mark_debug();
        cx.notify();
    }

    fn is_visible(&self, line: u32, cx: &App) -> bool {
        let Some(c) = self.active.map(|a| &self.codes[a]) else { return false };
        let height = (cx.theme().mono_font_size * 1.5).round();
        let top = (-c.editor.read(cx).scroll_offset().y / height).max(0.) as u32;
        // 아래에 스택과 변수가 나오므로 여유를 둔다.
        (top + 1..top + 14).contains(&line)
    }

    pub(super) fn debug_step(&mut self, c: Command, cx: &mut Context<Self>) {
        if let Some(d) = self.debug.as_ref().filter(|d| d.stop.is_some()) {
            d.d.send(c);
            cx.notify();
        }
    }

    /// 우리가 띄운 프로그램이면 끝내고, 붙은 것이면 떼기만 한다.
    pub(super) fn stop_debug(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let job = self.debug.as_ref().and_then(|d| d.job);
        self.end_debug(cx);
        if let Some(j) = job {
            self.close_job(j, window, cx);
        }
    }

    pub(super) fn end_debug(&mut self, cx: &mut Context<Self>) {
        self.debug = None;
        self.bps.iter_mut().for_each(|b| b.places = None);
        self.mark_debug();
        cx.notify();
    }

    pub(super) fn toggle_variable(&mut self, at: String, object: u64, cx: &mut Context<Self>) {
        let Some(d) = &mut self.debug else { return };
        if !d.open.remove(&at) {
            d.open.insert(at);
            if !d.children.contains_key(&object) {
                d.d.send(Command::Children { object });
            }
        }
        cx.notify();
    }

    /// 프레임의 소스 파일. 같은 이름이 여럿이면 테스트가 아닌 것을 고른다.
    pub(super) fn path_of(&self, f: &Frame) -> Option<String> {
        let (m, file) = (self.model.as_ref()?, f.file.as_ref()?);
        let hit = |x: &&Arc<beanlens_core::project::FileFacts>| {
            x.path.rsplit('/').next() == Some(file)
                && matches!(&x.data, FileData::Source(_, s) if s.package == f.package)
        };
        let mut all: Vec<_> = m.project.files.iter().filter(hit).collect();
        all.sort_by_key(|x| x.is_test);
        all.first().map(|x| x.path.clone())
    }

    /// 지금 소스의 글. 고치는 중이면 편집기의 내용이다.
    fn current_text(&self, path: &str, cx: &App) -> Option<String> {
        if let Some(c) = self.codes.iter().find(|c| c.path == path && !c.removed) {
            return Some(c.editor.read(cx).value().to_string());
        }
        match code::load(&self.root.as_ref()?.join(path), self.charset()) {
            Loaded::Text(t, _) | Loaded::Lossy(t) => Some(t),
            Loaded::Unreadable => None,
        }
    }

    /// 멈춘 줄이 지금 소스의 몇 번째 줄인지 찾는다. 실행한 뒤에 위아래로 줄이 생겼어도 따라간다.
    pub(super) fn locate_stop(&mut self, cx: &App) {
        let Some(d) = &self.debug else { return };
        let at = d.stop.as_ref().and_then(|s| {
            let f = s.frames.get(d.frame)?;
            let (path, line) = (self.path_of(f)?, f.line?);
            let moved = d
                .started_with
                .get(&path)
                .zip(self.current_text(&path, cx))
                .map(|(old, now)| if same_text(old, &now) { Some(line) } else { map_line(old, &now, line) });
            Some(match moved {
                Some(Some(line)) => Here { path, line, sure: true },
                // 멈춘 줄 자체가 바뀌었거나 사라졌다.
                Some(None) => Here { path, line, sure: false },
                None => Here { path, line, sure: true },
            })
        });
        if let Some(d) = &mut self.debug {
            d.here = at;
        }
    }
}

fn same_text(a: &str, b: &str) -> bool {
    a == b || a.lines().eq(b.lines())
}

/// 예전 글의 줄이 새 글에서는 몇 번째인가
pub(super) fn map_line(old: &str, new: &str, line: u32) -> Option<u32> {
    let content = old.lines().nth(line as usize - 1)?.trim();
    relocate(new, line, content)
}

/// 디버거 스레드의 소식을 화면 쪽으로 옮긴다.
fn channel() -> (Sink, async_channel::Receiver<Event>) {
    let (tx, rx) = async_channel::unbounded();
    let on: Sink = Arc::new(move |e| {
        // 테스트용 실행기는 다른 스레드가 깨우는 것을 허용하지 않는다.
        if !cfg!(test) {
            let _ = tx.send_blocking(e);
        }
    });
    (on, rx)
}

pub(super) fn source_lang(path: &str) -> Option<Source> {
    match path.rsplit('.').next() {
        Some("java") => Some(Source::Java),
        Some("kt") => Some(Source::Kotlin),
        _ => None,
    }
}

/// 내용이 같은 가장 가까운 줄
fn relocate(text: &str, line: u32, content: &str) -> Option<u32> {
    if content.is_empty() {
        return None;
    }
    text.lines()
        .enumerate()
        .filter(|(_, l)| l.trim() == content)
        .map(|(i, _)| i as u32 + 1)
        .min_by_key(|l| l.abs_diff(line))
}

/// 처음 여는 프로젝트의 단축키. 쓰던 도구의 설정 파일을 보고 정한다.
pub(super) fn guess_keys(root: &Path) -> Keys {
    let eclipse = [".project", ".classpath", ".settings"].iter().any(|f| root.join(f).exists());
    if eclipse && !root.join(".idea").exists() { Keys::Eclipse } else { Keys::IntelliJ }
}

pub(super) const CONTINUE: Command = Command::Continue;
pub(super) const OVER: Command = Command::Step(Depth::Over);
pub(super) const INTO: Command = Command::Step(Depth::Into);
pub(super) const OUT: Command = Command::Step(Depth::Out);

#[cfg(test)]
mod tests {
    use super::{map_line, relocate, same_text};

    #[test]
    fn breakpoints_follow_their_line() {
        let s = "a\n  x();\nb\n  x();\n";
        assert_eq!(relocate(s, 2, "x();"), Some(2));
        assert_eq!(relocate(&format!("import q;\n{s}"), 2, "x();"), Some(3));
        assert_eq!(relocate(s, 4, "x();"), Some(4));
        assert_eq!(relocate(s, 1, "gone"), None);
        assert_eq!(relocate("\n\n", 1, ""), None);
        // 실행한 뒤에 위에 두 줄이 생기고, 다른 줄이 바뀌었다.
        let (old, new) = ("a();\nb();\nc();\n", "// 1\n// 2\na();\nB();\nc();\n");
        assert_eq!([1, 2, 3].map(|l| map_line(old, new, l)), [Some(3), None, Some(5)]);
        assert!(same_text("a\r\nb\r\n", "a\nb\n") && !same_text("a", "b"));
    }
}

#[cfg(test)]
mod browser_tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;

    #[test]
    fn the_browser_waits_for_an_http_answer_not_just_a_connection() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/shop/", server.local_addr().unwrap());
        let serve = std::thread::spawn(move || {
            // 처음 것은 답 없이 끊는다. 다 뜨기 전의 톰캣처럼.
            drop(server.accept().unwrap());
            let mut s = server.accept().unwrap().0;
            let mut asked = [0; 14];
            s.read_exact(&mut asked).unwrap();
            s.write_all(b"HTTP/1.1 404 Not Found\r\n\r\n").unwrap();
            asked
        });
        assert!(!super::answers(&url));
        assert!(super::answers(&url));
        assert_eq!(&serve.join().unwrap(), b"GET /shop/ HTT");
    }
}
