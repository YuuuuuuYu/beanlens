//! 주 화면: 목록, 소스, 명령을 배치하고 잇는다.

use crate::code::{self, Code, Loaded, Marks, Saved};
use crate::look::{self, Tone};
use crate::model::{self, Changed, Model};
use crate::nav::{self, Goto, Kind, Mark, Node};
use crate::panes::{self, Beside, Landing, Pane, Place, Side};
use crate::settings::{ChangesBy, Keys, Layout, Look, Settings, View};
use crate::terminal::{self, START, Terminal, TerminalEvent};
use beanlens_core::charset::{self, Charset};
use beanlens_core::git;
use beanlens_core::keymap::{self, Act, Preset};
use beanlens_core::review::Status;
use beanlens_core::run::why::{Why, not_started, why};
use beanlens_core::run::{RunConfig, RunKind, jdk, output, server};
use beanlens_core::style;
use beanlens_core::text::Lang;
use beanlens_core::tidy::{self, Failed};
use beanlens_run::{
    End, Event as JobEvent, JobId, JobInfo, JobSpec, JobState, Shell, ShellKind, StartError, Supervisor,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffFile, DiffLinePosition, DiffSide, DiffState};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState, TabSize};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tree::{TreeEvent, TreeItem, TreeState, tree};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _, StyledExt as _, Theme, ThemeMode,
    TitleBar, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// 마지막으로 고친 뒤 저장하기까지의 시간
const SAVE_AFTER: Duration = Duration::from_millis(1500);

actions!(
    beanlens,
    [
        ShowSource,
        ShowCommand,
        ShowSplit,
        Save,
        Refresh,
        FocusFilter,
        NewTerminal,
        ToggleDiff,
        OpenFolder,
        Quit,
        RunConfigured,
        DebugConfigured,
        ToggleBreakpoint,
        Continue,
        StepOver,
        StepInto,
        StepOut,
        StopConfigured,
        UpdateServer,
        TidyChanged,
        SendRequest
    ]
);

/// macOS에서는 cmd, 그 밖에서는 ctrl
macro_rules! key {
    ($k:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $k) } else { concat!("ctrl-", $k) }
    };
}

pub fn bind_keys(cx: &mut App) {
    terminal::bind_keys(cx);
    // 터미널에서는 셸이 쓰는 키(ctrl-r 등)를 빼앗지 않는다.
    let out = Some("Workspace && !Terminal");
    let any = Some("Workspace");
    cx.bind_keys([
        KeyBinding::new(key!("1"), ShowSource, any),
        KeyBinding::new(key!("2"), ShowCommand, any),
        KeyBinding::new(key!("3"), ShowSplit, any),
        KeyBinding::new(key!("shift-t"), NewTerminal, any),
        KeyBinding::new(key!("s"), Save, out),
        KeyBinding::new(key!("r"), Refresh, out),
        KeyBinding::new(key!("k"), FocusFilter, out),
        KeyBinding::new(key!("d"), ToggleDiff, out),
        KeyBinding::new(key!("o"), OpenFolder, out),
        KeyBinding::new(key!("q"), Quit, any),
        KeyBinding::new(key!("enter"), SendRequest, Some("Request > Input")),
    ]);
}

/// IDE에서 온 단축키를 건다. 한 번 건 키는 뺄 수 없어, 바꿀 때마다 새 이름을 붙이고 화면이 그 이름을 쓰게 한다.
fn bind_ide_keys(keys: &keymap::Keys, cx: &mut App) -> SharedString {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = format!("Keys{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let mut all = vec![];
    for (act, strokes) in keys {
        let action: Box<dyn Action> = match act {
            Act::Run => Box::new(RunConfigured),
            Act::Debug => Box::new(DebugConfigured),
            Act::Stop => Box::new(StopConfigured),
            Act::Breakpoint => Box::new(ToggleBreakpoint),
            Act::Continue => Box::new(Continue),
            Act::Over => Box::new(StepOver),
            Act::Into => Box::new(StepInto),
            Act::Out => Box::new(StepOut),
            Act::Save => Box::new(Save),
            Act::Tidy => Box::new(TidyChanged),
            Act::Find => Box::new(FocusFilter),
            Act::Refresh => Box::new(Refresh),
            Act::Update => Box::new(UpdateServer),
        };
        let at = match act {
            // 멈춰 있을 때만 빼앗는다. 그 밖에는 터미널의 프로그램이 기능 키를 쓴다.
            Act::Continue | Act::Over | Act::Into | Act::Out => format!("{name} && Stopped"),
            // Eclipse는 새로 고침과 안으로 들어가기가 같은 키다.
            Act::Refresh => format!("{name} && !Stopped && !Terminal"),
            _ => format!("{name} && !Terminal"),
        };
        // 편집기가 같은 키를 쓰면 더 안쪽에 있는 편집기가 이긴다. 같은 깊이에도 걸어 둔다.
        for context in [format!("({at}) > Input"), at] {
            let Ok(context) = KeyBindingContextPredicate::parse(&context) else { continue };
            let context = Some(Rc::new(context));
            all.extend(
                strokes
                    .iter()
                    .filter_map(|k| KeyBinding::load(k, action.boxed_clone(), context.clone(), false, None, cx).ok()),
            );
        }
    }
    cx.bind_keys(all);
    name.into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Changes,
    Structure,
    Files,
    History,
}

/// 목록 한 줄을 그리는 데 필요한 것
#[derive(Clone)]
struct Row {
    kind: Kind,
    mark: Mark,
    sql: Option<SharedString>,
    lead: SharedString,
    label: SharedString,
    note: SharedString,
    status: Option<Status>,
    refs: Vec<git::history::Ref>,
    unpushed: bool,
    unsure: bool,
    lazy: bool,
    level: usize,
    goto: Option<Goto>,
    details: Vec<String>,
}

/// 안내 옆에 붙는 되돌리기
#[derive(Clone)]
enum Undo {
    /// 정리하기 전의 글
    Tidy(String, SharedString),
    /// 되돌리기 전의 파일 내용
    Revert(String, Vec<u8>),
}

/// 이 프로젝트를 실행할 자바
struct Java {
    need: jdk::Need,
    choice: Result<jdk::Choice, beanlens_core::run::PlanError>,
}

type Rows = Rc<RefCell<HashMap<SharedString, Row>>>;

/// 작업을 돌보는 스레드들이 화면에 보내는 것
#[derive(Clone)]
struct News {
    output: async_channel::Sender<(JobId, Vec<u8>)>,
    changed: async_channel::Sender<()>,
}

pub struct Workspace {
    settings: Settings,
    lang: Lang,
    root: Option<PathBuf>,
    model: Option<Arc<Model>>,
    error: Option<String>,
    loading: bool,
    /// 읽는 동안 들어온 변화. 끝나면 이어서 처리한다
    pending: Pending,
    base: String,
    tab: NavTab,
    filter: Entity<InputState>,
    tree: Entity<TreeState>,
    rows: Rows,
    /// 사용자가 펼치거나 접은 줄
    toggled: HashMap<SharedString, bool>,
    selected: Option<SharedString>,
    title: Option<Row>,
    codes: Vec<Code>,
    active: Option<usize>,
    /// 편집기로 열 수 없는 파일. 열려 있으면 `active`는 비어 있다
    viewer: Option<preview::Viewer>,
    notice: Option<String>,
    /// 문제가 아닌 안내
    hint: Option<String>,
    undo: Option<Undo>,
    /// 고친 뒤 잠시 멈추면 저장한다
    save_timer: Option<Task<()>>,
    /// 지금 파일에서 프로젝트 서식과 다른, 바뀐 줄의 수
    untidy: usize,
    untidy_task: Option<Task<()>>,
    sup: Supervisor,
    jobs: Vec<JobInfo>,
    /// 셸만 연 터미널과, 아무것도 돌지 않을 때의 프로세스 수
    plain: HashMap<JobId, usize>,
    /// 닫은 터미널. 셸이 끝나면 버린다
    closing: HashSet<JobId>,
    terms: HashMap<JobId, Entity<Terminal>>,
    job: Option<JobId>,
    job_tabs: ScrollHandle,
    command: Entity<InputState>,
    /// 이 컴퓨터에서 찾은 셸과, 고르지 않았을 때 쓰는 셸
    shells: Vec<Shell>,
    usual: Option<Shell>,
    /// 작업의 소식이 오는 길
    news: News,
    bps: Vec<debug::Bp>,
    next_bp: u64,
    debug: Option<debug::Session>,
    request: Option<request::Request>,
    next_request: u64,
    /// 고친 요청. 이 프로그램이 떠 있는 동안만 기억한다
    drafts: HashMap<String, String>,
    /// 실행 구성마다 마지막으로 띄운 작업
    run_jobs: HashMap<String, JobId>,
    /// 띄운 서버마다, 끄지 않고 바꿀 때 하는 일
    served: HashMap<JobId, update::Served>,
    updating: Option<update::Updating>,
    /// 업데이트하다 실패해 남은 빌드 탭
    update_tab: Option<JobId>,
    /// 실행 구성으로 띄운 작업과 디버그 여부
    launched: HashMap<JobId, (RunConfig, bool)>,
    /// 끝나는 대로 다시 띄울 작업
    again: HashSet<JobId>,
    /// 실패한 까닭. 찾는 중이거나 모르면 `None`
    why: HashMap<JobId, Option<Why>>,
    history: vcs::History,
    /// 커밋하지 않은 파일의 수. 비교 기준이 마지막 커밋이 아닐 때만 따로 센다
    work_files: usize,
    /// 다른 커밋과 비교하려고 골라 둔 커밋
    marked: Option<git::history::Commit>,
    /// 소스 자리에 보여주는 커밋이나 비교
    patch: Option<vcs::Patch>,
    next_patch: usize,
    blame_task: Option<Task<()>>,
    /// 끝나면 알릴 말
    git_jobs: HashMap<JobId, String>,
    sheet: Option<Sheet>,
    /// 화면에 그려진 패널들의 자리
    spots: arrange::Spots,
    /// 끌고 있는 패널과, 지금 놓으면 갈 곳
    moving: Option<(Pane, Option<Landing>)>,
    grip_menu: Option<arrange::GripMenu>,
    grip_closed: Option<std::time::Instant>,
    /// 실행할 때 쓸 자바와, 고른 까닭
    java: Option<Java>,
    window: AnyWindowHandle,
    keys: Keys,
    /// 지금 걸려 있는 단축키와 그 이름
    bound: (keymap::Keys, SharedString),
    watcher: Option<notify::RecommendedWatcher>,
    watch_task: Option<Task<()>>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
    _tasks: [Task<()>; 2],
}

#[derive(Default)]
struct Pending {
    all: bool,
    git: bool,
    files: BTreeSet<String>,
}

impl Pending {
    fn is_empty(&self) -> bool {
        !self.all && !self.git && self.files.is_empty()
    }

    fn add(&mut self, c: Changed) {
        match c {
            Changed::All => self.all = true,
            Changed::Git => self.git = true,
            Changed::Files(f) => self.files.extend(f),
        }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        self.end_jobs();
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Workspace {
    pub fn new(root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = Settings::load();
        let lang = settings.language();
        apply_look(settings.look, window, cx);
        let filter = cx.new(|cx| InputState::new(window, cx));
        let command = cx.new(|cx| InputState::new(window, cx).default_value(settings.command.clone()));
        let tree = cx.new(|cx| TreeState::new(cx));

        // 출력이 화면보다 빨리 쏟아지면 읽기 쪽이 기다린다. 메모리가 한없이 늘지 않는다.
        let (output, outputs) = async_channel::bounded(64);
        // 상태는 마지막 것만 알면 된다. 출력이 밀려 있어도 작업을 돌보는 쪽은 기다리지 않는다.
        let (changed, changes) = async_channel::bounded(1);
        let news = News { output, changed };
        let to = news.clone();
        let sup = Supervisor::new(Arc::new(move |e| {
            // 테스트용 실행기는 다른 스레드가 깨우는 것을 허용하지 않는다.
            if cfg!(test) {
                return;
            }
            match e {
                JobEvent::Output(id, b) => drop(to.output.send_blocking((id, b.to_vec()))),
                JobEvent::Changed => drop(to.changed.try_send(())),
            }
        }));
        let show = cx.spawn(async move |this, cx| {
            while let Ok(first) = outputs.recv().await {
                let mut batch = vec![first];
                while batch.len() < 32
                    && let Ok(x) = outputs.try_recv()
                {
                    batch.push(x);
                }
                let ok = this.update(cx, |this, cx| {
                    for (id, b) in batch {
                        if let Some(t) = this.terms.get(&id) {
                            t.update(cx, |t, cx| t.output(&b, cx));
                        }
                    }
                });
                if ok.is_err() {
                    break;
                }
                // 쏟아지는 출력이 화면 갱신을 막지 않게 잠깐 양보한다.
                cx.background_executor().timer(Duration::from_millis(4)).await;
            }
        });
        let follow =
            cx.spawn(
                async move |this, cx| {
                    while changes.recv().await.is_ok() && this.update(cx, |this, cx| this.follow_jobs(cx)).is_ok() {}
                },
            );

        let subs = vec![
            cx.subscribe_in(&filter, window, |this, _, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::Change) {
                    this.rebuild(cx);
                }
            }),
            cx.subscribe_in(&command, window, |this, _, e: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    this.run_command(window, cx);
                }
            }),
            cx.subscribe(&tree, |this, _, e: &TreeEvent, cx| {
                let (id, open) = match e {
                    TreeEvent::Expanded(id) => (id, true),
                    TreeEvent::Collapsed(id) => (id, false),
                };
                this.toggled.insert(id.clone(), open);
                if let Some(c) = id.strip_prefix("commit:") {
                    let c = c.to_string();
                    let this = cx.weak_entity();
                    if open {
                        cx.defer(move |cx| drop(this.update(cx, |this, cx| this.load_commit_files(&c, cx))));
                    }
                    return;
                }
                let lazy = this.rows.borrow().get(id).is_some_and(|r| r.lazy);
                if open && lazy {
                    let id = id.clone();
                    // 목록이 자기 갱신을 끝낸 다음에 바꾼다.
                    let this = cx.weak_entity();
                    cx.defer(move |cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.selected = Some(id);
                            this.rebuild(cx);
                        });
                    });
                }
            }),
            cx.observe_in(&tree, window, |this, tree, window, cx| {
                if this.rows.borrow().is_empty() && tree.read(cx).focus_handle(cx).is_focused(window) {
                    this.focus_list(window, cx);
                }
                let id = tree.read(cx).selected_item().map(|i| i.id.clone());
                if id.is_some() && id != this.selected {
                    this.selected = id;
                    this.open_selected(window, cx);
                }
            }),
            // 프로그램이 끝날 때 띄운 프로세스를 남기지 않는다.
            cx.on_app_quit(|this, _| {
                // 멈춰 있는 프로그램은 종료 신호를 처리하지 못한다. 먼저 풀어 준다.
                this.debug = None;
                this.end_jobs();
                async {}
            }),
            // 다른 프로그램으로 넘어가면 저장한다. 터미널이나 IDE에서 바로 고친 내용이 보인다.
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.autosave(cx);
                    this.update_on_leave(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.settings.look == Look::System {
                    apply_look(Look::System, window, cx);
                }
            }),
        ];

        let mut this = Self {
            lang,
            root: None,
            model: None,
            error: None,
            loading: false,
            pending: Pending::default(),
            base: "HEAD".into(),
            tab: NavTab::Changes,
            filter,
            tree,
            rows: Rows::default(),
            toggled: HashMap::new(),
            selected: None,
            title: None,
            codes: vec![],
            active: None,
            viewer: None,
            notice: None,
            hint: None,
            undo: None,
            save_timer: None,
            untidy: 0,
            untidy_task: None,
            sup,
            jobs: vec![],
            plain: HashMap::new(),
            closing: HashSet::new(),
            terms: HashMap::new(),
            job: None,
            job_tabs: ScrollHandle::new(),
            command,
            shells: vec![],
            usual: None,
            news,
            bps: vec![],
            next_bp: 0,
            debug: None,
            request: None,
            next_request: 0,
            drafts: HashMap::new(),
            run_jobs: HashMap::new(),
            served: HashMap::new(),
            updating: None,
            update_tab: None,
            launched: HashMap::new(),
            again: HashSet::new(),
            why: HashMap::new(),
            history: Default::default(),
            work_files: 0,
            marked: None,
            patch: None,
            next_patch: 0,
            blame_task: None,
            git_jobs: HashMap::new(),
            sheet: None,
            spots: Default::default(),
            moving: None,
            grip_menu: None,
            grip_closed: None,
            java: None,
            window: window.window_handle(),
            keys: settings.keys.unwrap_or_default(),
            bound: Default::default(),
            watcher: None,
            watch_task: None,
            focus: cx.focus_handle(),
            settings,
            _subs: subs,
            _tasks: [show, follow],
        };
        this.placeholders(window, cx);
        this.apply_keys(cx);
        this.find_shells(cx);
        if let Some(r) = root {
            this.open_root(r, window, cx);
        }
        if let Some(f) = crate::crash::last() {
            let why = this.t("지난번에 오류로 꺼졌습니다. 기록", "beanlens crashed last time. Details");
            this.notice = Some(format!("{why}: {}", f.display()));
        }
        this.focus.focus(window, cx);
        this
    }

    fn t<'a>(&self, ko: &'a str, en: &'a str) -> &'a str {
        self.lang.pick(ko, en)
    }

    fn find_shells(&mut self, cx: &mut Context<Self>) {
        let job = cx.background_executor().spawn(async {
            let all = beanlens_run::shells();
            let usual = beanlens_run::usual_shell(&all);
            (all, usual)
        });
        cx.spawn(async move |this, cx| {
            let (all, usual) = job.await;
            let _ = this.update(cx, |this, cx| {
                (this.shells, this.usual) = (all, usual);
                cx.notify();
            });
        })
        .detach();
    }

    /// 지금 쓸 셸. 고른 것이 없어졌으면 시스템의 것을 쓴다.
    fn shell(&self) -> Option<Shell> {
        match self.settings.shell.as_ref().filter(|p| p.is_file()) {
            Some(p) => {
                let known = self.shells.iter().find(|s| s.program == *p).cloned();
                Some(known.unwrap_or_else(|| Shell::at(p)))
            }
            None => self.usual.clone(),
        }
    }

    /// `None`이면 시스템의 것을 쓴다. 이미 열린 터미널은 그대로다.
    fn choose_shell(&mut self, program: Option<PathBuf>, cx: &mut Context<Self>) {
        self.settings.shell = program;
        self.settings.save();
        cx.notify();
    }

    fn browse_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ask = self.t("셸 실행 파일", "Shell program").to_string();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(ask.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(p))) = rx.await else { return };
            let Some(p) = p.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| this.choose_shell(Some(p), cx));
        })
        .detach();
    }

    fn placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let f = match self.tab {
            NavTab::History => self.t("커밋 찾기", "Find a commit"),
            NavTab::Files => self.t("파일 찾기", "Find a file"),
            _ => self.t("API, 메서드, 테이블 찾기", "Find an API, method or table"),
        }
        .to_string();
        self.filter.update(cx, |s, cx| s.set_placeholder(f, window, cx));
        let c = self.t("명령이나 에이전트: ./gradlew test, claude", "A command or an agent: ./gradlew test, claude");
        let c = c.to_string();
        self.command.update(cx, |s, cx| s.set_placeholder(c, window, cx));
    }

    // ── 프로젝트 ────────────────────────────────────────────

    fn open_root(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.autosave(cx);
        if let Some(f) = self.unsaved().first() {
            self.notice = Some(format!(
                "{}: {f}",
                self.t("저장하지 않은 파일이 있습니다. 먼저 저장하세요", "Save this file first")
            ));
            cx.notify();
            return;
        }
        let root = beanlens_core::project::canonical(&root).unwrap_or(root);
        self.debug = None;
        self.bps.clear();
        self.run_jobs.clear();
        self.served.clear();
        (self.updating, self.update_tab) = (None, None);
        (self.undo, self.untidy) = (None, 0);
        self.history = Default::default();
        (self.patch, self.sheet, self.java, self.marked) = (None, None, None, None);
        self.request = None;
        self.drafts.clear();
        self.keys = self.settings.keys.unwrap_or_else(|| debug::guess_keys(&root));
        self.apply_keys(cx);
        self.settings.opened(root.clone());
        self.settings.save();
        window.set_window_title(&format!("{} - beanlens", name_of(&root)));
        self.root = Some(root);
        self.model = None;
        self.error = None;
        self.base = "HEAD".into();
        self.toggled.clear();
        self.selected = None;
        self.title = None;
        while !self.codes.is_empty() {
            self.close_code(0, cx);
        }
        self.active = None;
        self.close_viewer(cx);
        self.pending = Pending { all: true, ..Default::default() };
        self.start_watch(window, cx);
        self.load(window, cx);
        self.rebuild(cx);
    }

    fn start_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let (tx, rx) = async_channel::unbounded::<Changed>();
        self.watcher = None;
        self.watch_task = Some(cx.spawn_in(window, async move |this, cx| {
            // 폴더가 많으면 등록에 시간이 걸리므로 화면을 막지 않고 한다.
            let w =
                cx.background_executor().spawn(async move { model::watch(&root, move |c| drop(tx.try_send(c))) }).await;
            if this.update(cx, |this, _| this.watcher = w).is_err() {
                return;
            }
            while let Ok(first) = rx.recv().await {
                // 에이전트가 여러 파일을 연달아 고치므로 잠잠해질 때까지 모은다.
                let mut p = Pending::default();
                p.add(first);
                loop {
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                    let mut more = false;
                    while let Ok(c) = rx.try_recv() {
                        p.add(c);
                        more = true;
                    }
                    if !more {
                        break;
                    }
                }
                let r = this.update_in(cx, |this, window, cx| {
                    let restart = p.all && cfg!(target_os = "linux");
                    this.pending.all |= p.all;
                    this.pending.git |= p.git;
                    this.pending.files.extend(p.files);
                    this.load(window, cx);
                    if restart {
                        this.start_watch(window, cx);
                    }
                });
                if r.is_err() {
                    break;
                }
            }
        }));
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.pending.is_empty() {
            return;
        }
        let Some(root) = self.root.clone() else { return };
        let p = std::mem::take(&mut self.pending);
        let m = self.model.as_ref();
        let before = model::Before {
            project: m.filter(|_| !p.all).map(|m| (m.project.clone(), p.files.iter().cloned().collect::<Vec<_>>())),
            git: m.filter(|_| !p.all && !p.git).map(|m| m.git.clone()),
            model: self.model.clone(),
        };
        let ide = self.settings.ide.get(&root).cloned();
        let repo = p.all || p.git;
        let base = self.base.clone();
        self.loading = true;
        cx.notify();
        let asked = (root.clone(), base.clone());
        let job = cx.background_executor().spawn(async move { model::load(&root, &base, ide.as_ref(), before) });
        cx.spawn_in(window, async move |this, cx| {
            let r = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.loading = false;
                // 읽는 사이에 다른 프로젝트나 기준으로 바꿨으면 버린다.
                let same = this.root.as_ref() == Some(&asked.0) && this.base == asked.1;
                if same {
                    match r {
                        Ok(m) => {
                            let first = this.model.is_none();
                            this.model = Some(Arc::new(m));
                            this.error = None;
                            let has = this.model.as_ref().is_some_and(|m| {
                                m.review.as_ref().is_ok_and(|r| !r.changes.is_empty() || !r.others.is_empty())
                            });
                            if first && !has {
                                this.tab = NavTab::Structure;
                            }
                            this.sync_codes(window, cx);
                            this.find_java(cx);
                            this.follow_commit_files(cx);
                            this.follow_patch(cx);
                            if repo {
                                // 커밋이 바뀌면 줄마다의 마지막 커밋도 달라진다.
                                this.codes.iter_mut().for_each(|c| c.blame = None);
                                this.history_changed(cx);
                            }
                            this.load_blame(cx);
                            if first {
                                this.look_for_ide(true, window, cx);
                            }
                        }
                        Err(e) => this.error = Some(e),
                    }
                    this.rebuild(cx);
                }
                this.load(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn set_base(&mut self, base: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.base != base {
            self.base = base;
            self.tab = NavTab::Changes;
            self.patch = None;
            self.pending.git = true;
            self.load(window, cx);
        }
    }

    // ── 목록 ────────────────────────────────────────────────

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let l = self.lang;
        let nodes = match &self.model {
            None => vec![],
            Some(m) => {
                let r = m.review.as_ref().ok();
                match self.tab {
                    NavTab::Changes => {
                        let by = match self.settings.changes_by {
                            ChangesBy::Folder => nav::changed_files,
                            ChangesBy::Api => nav::changes,
                        };
                        r.map(|r| by(l, &m.index, r)).unwrap_or_default()
                    }
                    NavTab::Structure => {
                        let open: HashSet<String> =
                            self.toggled.iter().filter(|(_, o)| **o).map(|(k, _)| k.to_string()).collect();
                        nav::structure(l, &m.index, &open)
                    }
                    NavTab::Files => nav::files(&m.project, r),
                    NavTab::History => self.history_nodes(),
                }
            }
        };
        let q = self.filter.read(cx).value().to_string();
        let nodes = nav::filter(nodes, &q);
        let mut rows = HashMap::new();
        let items: Vec<TreeItem> = nodes.into_iter().map(|n| self.item(n, &mut rows)).collect();
        *self.rows.borrow_mut() = rows;
        let keep = self.selected.clone();
        self.tree.update(cx, |t, cx| {
            t.set_items(items, cx);
            // 다시 만들어도 보던 줄을 그대로 둔다.
            if let Some(ix) = keep.and_then(|id| t.index_of(&id)) {
                t.set_selected_index(Some(ix), cx);
            }
        });
        cx.notify();
    }

    fn item(&self, n: Node, rows: &mut HashMap<SharedString, Row>) -> TreeItem {
        let id: SharedString = n.id.into();
        let open = self.toggled.get(&id).copied().unwrap_or(n.open);
        let folder = n.lazy || !n.children.is_empty();
        let children: Vec<TreeItem> = n.children.into_iter().map(|c| self.item(c, rows)).collect();
        let label: SharedString = n.label.into();
        rows.insert(
            id.clone(),
            Row {
                kind: n.kind,
                mark: n.mark,
                sql: n.sql.map(Into::into),
                lead: n.lead.into(),
                label: label.clone(),
                note: n.note.into(),
                status: n.status,
                refs: n.refs,
                unpushed: n.unpushed,
                unsure: n.unsure,
                lazy: n.lazy,
                level: n.level,
                goto: n.goto,
                details: n.details,
            },
        );
        TreeItem::new(id, label).folder(folder).expanded(open).children(children)
    }

    fn open_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.selected.as_ref().and_then(|id| self.rows.borrow().get(id).cloned()) else { return };
        if let Some(g) = row.goto.clone() {
            self.open_file(&g, window, cx);
            self.title = Some(row);
        } else if let Some(id) = self.selected.clone() {
            self.open_history_row(&id, window, cx);
        }
        cx.notify();
    }

    fn set_tab(&mut self, tab: NavTab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        self.placeholders(window, cx);
        self.look_at_history(cx);
        self.rebuild(cx);
    }

    // ── 소스 ────────────────────────────────────────────────

    fn open_file(&mut self, g: &Goto, window: &mut Window, cx: &mut Context<Self>) {
        (self.notice, self.hint, self.undo) = (None, None, None);
        self.patch = None;
        let Some(m) = self.model.clone() else { return };
        if self.active.is_some_and(|a| self.codes[a].path != g.path) {
            self.autosave(cx);
        }
        // 저장하지 않은 파일은 남겨 두고, 나머지는 닫아 메모리를 아낀다.
        if self.active.is_some_and(|a| {
            !self.codes[a].dirty && (self.codes[a].path != g.path || self.codes[a].removed != g.removed)
        }) {
            let a = self.active.take().expect("열린 파일");
            self.close_code(a, cx);
        }
        if !g.removed && preview::shape(&g.path) == Some(preview::Shape::Picture) {
            return self.open_viewer(&g.path, cx);
        }
        let found = self.codes.iter().position(|c| c.path == g.path && c.removed == g.removed);
        let ix = match found {
            Some(i) => i,
            None => {
                let (text, encoding) = if g.removed {
                    let r = m.review.as_ref().ok();
                    match r.and_then(|r| r.base_src.get(&g.path).cloned()) {
                        Some(t) => (t, None),
                        None => {
                            self.active = None;
                            self.notice = Some(self.t("삭제된 파일입니다", "This file was deleted").into());
                            return;
                        }
                    }
                } else {
                    match code::load(&m.project.root.join(&g.path), self.charset()) {
                        Loaded::Text(t, c) => (t, Some(c)),
                        Loaded::Lossy(t) => (t, None),
                        Loaded::Unreadable => return self.open_viewer(&g.path, cx),
                    }
                };
                self.codes.push(self.new_code(&g.path, text, encoding, g.removed, window, cx));
                self.follow_preview(&g.path, false, cx);
                self.codes.len() - 1
            }
        };
        self.close_viewer(cx);
        self.active = Some(ix);
        // 어느 줄을 찾아왔으면 그 줄이 보이는 코드로 연다.
        let c = &mut self.codes[ix];
        c.view = if c.preview.is_none() || g.line > 1 || g.end_line > g.line { View::Code } else { self.settings.view };
        self.refresh_marks(ix, cx);
        self.mark_debug();
        let c = &mut self.codes[ix];
        *c.marks.unit.borrow_mut() = (g.end_line > g.line).then_some(g.line..g.end_line + 1);
        let line = g.line.saturating_sub(1);
        // 찾은 줄이 위에서 네 번째쯤 오게 한다.
        let height = (cx.theme().mono_font_size * 1.5).round();
        c.editor.update(cx, |e, cx| {
            e.set_cursor_position(pos(line), window, cx);
            e.set_scroll_offset(point(px(0.), -height * line.saturating_sub(3) as f32), cx);
        });
        self.update_diff(cx);
        self.look_for_untidy(cx);
        self.load_blame(cx);
        // 커서를 옮기며 가져온 포커스를 목록에 돌려주어 화살표로 계속 훑게 한다.
        let h = self.tree.read(cx).focus_handle(cx);
        h.focus(window, cx);
        cx.notify();
    }

    fn new_code(
        &self,
        path: &str,
        text: String,
        // 없으면 보기만 한다
        encoding: Option<Charset>,
        removed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Code {
        let marks = Rc::new(Marks::default());
        marks.source.set(!removed && debug::source_lang(path).is_some());
        let root = self.root.clone().unwrap_or_default();
        let indent = style::indent(&root, path, &text);
        let editor = cx.new(|cx| {
            let mut e = EditorState::new(window, cx)
                // 문서는 한 문단이 한 줄이다.
                .soft_wrap(preview::shape(path) == Some(preview::Shape::Markdown))
                .language(code::language(path))
                .tab_size(TabSize { tab_size: indent.size, hard_tabs: indent.tabs })
                .default_value(text.replace("\r\n", "\n"));
            e.create_line_decorations_collection(marks.clone(), cx);
            e
        });
        let p = path.to_string();
        let watch = cx.subscribe_in(&editor, window, move |this, e, ev: &InputEvent, _, cx| {
            if !matches!(ev, InputEvent::Change) {
                return;
            }
            let now = e.read(cx).value();
            if this.bps.iter().any(|b| b.path == p) {
                this.follow_breakpoints(&p, &now);
            }
            if this.debug.as_ref().is_some_and(|d| d.here.as_ref().is_some_and(|h| h.path == p)) {
                this.locate_stop(cx);
                this.mark_debug();
            }
            this.follow_preview(&p, true, cx);
            if let Some(c) = this.codes.iter_mut().find(|c| c.path == p && !c.removed) {
                let dirty = now.as_ref() != c.disk.replace("\r\n", "\n");
                if dirty != c.dirty {
                    c.dirty = dirty;
                    cx.notify();
                }
                if dirty {
                    this.autosave_soon(cx);
                }
            }
        });
        let preview = if removed { None } else { self.new_preview(path, &text, cx) };
        Code {
            path: path.into(),
            editor,
            preview,
            view: View::Code,
            disk: text,
            charset: encoding.unwrap_or(charset::UTF_8),
            dirty: false,
            conflict: false,
            readonly: encoding.is_none(),
            removed,
            marks,
            marking: None,
            diff: None,
            diffing: None,
            show_diff: false,
            blame: None,
            _watch: watch,
        }
    }

    /// 바뀐 줄을 찾아 표시한다. git을 띄우는 일이라 뒤에서 하고, 그동안 앞의 표시를 그대로 둔다.
    fn refresh_marks(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(m) = self.model.clone() else { return };
        let c = &mut self.codes[ix];
        if c.removed || m.review.is_err() {
            c.marking = None;
            return c.marks.lines.borrow_mut().clear();
        }
        let (path, marks) = (c.path.clone(), c.marks.clone());
        let job = cx.background_executor().spawn(async move {
            let base = &m.review.as_ref().ok()?.base;
            git::patch(&m.project.root, base, &path, 0).ok().map(|p| git::marks(&p))
        });
        c.marking = Some(cx.spawn(async move |this, cx| {
            *marks.lines.borrow_mut() = job.await.unwrap_or_default().into_iter().collect();
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
    }

    /// 비교 화면을 지금 파일에 맞춘다.
    fn update_diff(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.active.map(|a| &mut self.codes[a]) else { return };
        if !c.show_diff {
            (c.diff, c.diffing) = (None, None);
            return;
        }
        let Some(m) = self.model.clone() else { return };
        let path = c.path.clone();
        let job = cx.background_executor().spawn(async move {
            let base = &m.review.as_ref().ok()?.base;
            DiffFile::parse(&git::patch(&m.project.root, base, &path, 4).ok()?).ok()
        });
        let path = c.path.clone();
        c.diffing = Some(cx.spawn(async move |this, cx| {
            let files = job.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| this.show_diff_files(&path, files, cx));
        }));
    }

    fn show_diff_files(&mut self, path: &str, files: Vec<DiffFile>, cx: &mut Context<Self>) {
        let mode = self.diff_mode();
        let Some(c) = self.codes.iter_mut().find(|c| c.path == path && c.show_diff) else { return };
        match &c.diff {
            Some(d) => d.update(cx, |d, cx| d.set_files(files, cx)),
            None => c.diff = Some(cx.new(|cx| DiffState::new(files, cx).with_mode(mode))),
        }
        let at = c.marks.unit.borrow().as_ref().map(|u| u.start as usize);
        if let (Some(d), Some(line)) = (&c.diff, at) {
            let p = DiffLinePosition::new(c.path.clone(), DiffSide::Modified, line);
            d.update(cx, |d, cx| {
                if d.has_line(&p) {
                    d.scroll_to_line(p, cx);
                }
            });
        }
        cx.notify();
    }

    /// 디스크가 바뀌었을 때 열린 파일을 맞춘다. 고치던 내용은 절대 버리지 않는다.
    fn sync_codes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.model.clone() else { return };
        let declared = self.charset();
        for i in 0..self.codes.len() {
            self.refresh_marks(i, cx);
            let c = &mut self.codes[i];
            if c.removed {
                continue;
            }
            let text = match code::load(&m.project.root.join(&c.path), declared) {
                Loaded::Text(t, e) => {
                    if !c.dirty {
                        c.charset = e;
                    }
                    t
                }
                Loaded::Lossy(t) => t,
                Loaded::Unreadable => {
                    c.conflict = c.dirty;
                    continue;
                }
            };
            if text == c.disk {
                c.conflict = false;
                continue;
            }
            if c.dirty {
                c.conflict = true;
            } else {
                c.disk = text.clone();
                c.blame = None;
                replace_text(&c.editor, &text, window, cx);
            }
        }
        self.follow_viewer(cx);
        self.follow_images(cx);
        self.locate_stop(cx);
        self.follow_all_breakpoints(cx);
        self.update_diff(cx);
        self.look_for_untidy(cx);
    }

    /// 열어 둔 파일을 저장한다. 다른 곳에서 바뀐 파일은 덮어쓰지 않는다.
    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(a) = self.active {
            self.save_code(a, cx);
        }
    }

    fn save_code(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let c = &mut self.codes[i];
        if c.readonly || c.removed || !c.dirty {
            return;
        }
        let text = code::restore_newlines(&c.disk, &c.editor.read(cx).value());
        match code::save(&root.join(&c.path), &c.disk, &text, c.charset) {
            Saved::Ok => {
                c.disk = text;
                c.blame = None;
                c.dirty = false;
                c.conflict = false;
            }
            Saved::Conflict => c.conflict = true,
            Saved::Unwritable => {
                let name = c.charset.name();
                self.notice = Some(match self.lang {
                    Lang::Ko => format!("저장하지 못했습니다. 이 파일은 {name}인데 {name}에 없는 글자가 있습니다"),
                    Lang::En => format!("Not saved. This file is {name}, and some characters do not exist in {name}"),
                });
            }
            Saved::Failed(e) => self.notice = Some(format!("{}: {e}", self.t("저장하지 못했습니다", "Could not save"))),
        }
        cx.notify();
    }

    /// 고치던 파일을 모두 저장한다. 다른 파일이나 창으로 옮기거나 실행하기 직전에 부른다.
    fn autosave(&mut self, cx: &mut Context<Self>) {
        self.save_timer = None;
        if self.settings.auto_save {
            for i in 0..self.codes.len() {
                if !self.codes[i].conflict {
                    self.save_code(i, cx);
                }
            }
        }
    }

    /// 글자를 넣을 때마다 다시 세어, 손을 멈춘 뒤에 한 번만 저장한다.
    fn autosave_soon(&mut self, cx: &mut Context<Self>) {
        if !self.settings.auto_save {
            return;
        }
        self.save_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let _ = this.update(cx, |this, cx| this.autosave(cx));
        }));
    }

    /// 충돌 해결: 디스크 내용을 받아들이거나 내 내용으로 덮는다.
    fn resolve(&mut self, mine: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(a), Some(m)) = (self.active, self.model.clone()) else { return };
        let declared = self.charset();
        let c = &mut self.codes[a];
        let full = m.project.root.join(&c.path);
        c.conflict = false;
        if mine {
            // 지금 디스크에 있는 내용을 본 것으로 치고 다시 저장한다.
            match code::load(&full, declared) {
                Loaded::Text(t, e) => (c.disk, c.charset) = (t, e),
                _ => {
                    let text = c.editor.read(cx).value().to_string();
                    if std::fs::write(&full, &text).is_ok() {
                        c.disk = text;
                        c.dirty = false;
                    }
                    cx.notify();
                    return;
                }
            }
            self.save(&Save, window, cx);
        } else if let Loaded::Text(t, e) = code::load(&full, declared) {
            (c.disk, c.charset) = (t.clone(), e);
            c.dirty = false;
            replace_text(&c.editor, &t, window, cx);
        }
        cx.notify();
    }

    /// 바뀐 줄 가운데 프로젝트 서식과 다른 줄이 있는지 뒤에서 세어 둔다. 있을 때만 단추가 나온다.
    fn look_for_untidy(&mut self, cx: &mut Context<Self>) {
        let found = self.active.zip(self.model.clone()).map(|(a, m)| (&self.codes[a], m));
        let Some((c, m)) = found.filter(|(c, _)| !c.readonly && !c.removed && debug::source_lang(&c.path).is_some())
        else {
            (self.untidy, self.untidy_task) = (0, None);
            return;
        };
        let (path, disk, text) = (c.path.clone(), c.disk.clone(), c.editor.read(cx).value().to_string());
        let same = path.clone();
        let count = cx.background_executor().spawn(async move {
            let rows = rows_to_tidy(&m, &path, &disk, &text);
            match tidy::file(&m.project.root, &path, &text, Some(&rows)) {
                Ok(new) if new != text => tidy::changed_rows(&text, &new).iter().map(|r| r.end() - r.start() + 1).sum(),
                _ => 0u32,
            }
        });
        self.untidy_task = Some(cx.spawn(async move |this, cx| {
            let n = count.await as usize;
            let _ = this.update(cx, |this, cx| {
                if this.active.is_some_and(|a| this.codes[a].path == same) && this.untidy != n {
                    this.untidy = n;
                    cx.notify();
                }
            });
        }));
    }

    /// 편집기의 내용을 정리한다. 되돌리기로 돌아갈 수 있다.
    fn tidy(&mut self, whole: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(a), Some(m)) = (self.active, self.model.clone()) else { return };
        let c = &mut self.codes[a];
        if c.readonly || c.removed {
            return;
        }
        (self.notice, self.hint, self.undo) = (None, None, None);
        c.show_diff = false;
        let (path, disk, text) = (c.path.clone(), c.disk.clone(), c.editor.read(cx).value().to_string());
        let job = cx.background_executor().spawn(async move {
            let rows = (!whole).then(|| rows_to_tidy(&m, &path, &disk, &text));
            let new = tidy::file(&m.project.root, &path, &text, rows.as_deref());
            (path, text, rows.is_some_and(|r| r.is_empty()), new)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (path, text, nothing, new) = job.await;
            let _ = this.update_in(cx, |this, window, cx| this.put_tidied(path, text, nothing, new, window, cx));
        })
        .detach();
        cx.notify();
    }

    fn put_tidied(
        &mut self,
        path: String,
        text: String,
        // 바뀐 줄이 없었다
        nothing: bool,
        new: Result<String, Failed>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 그사이에 더 고쳤거나 다른 파일로 옮겼으면 버린다. 친 글을 지우지 않는다.
        let same = |c: &&Code| c.path == path && !c.removed && c.editor.read(cx).value().as_ref() == text;
        let Some(c) = self.active.map(|a| &self.codes[a]).filter(same) else { return };
        let l = self.lang;
        match new {
            Ok(new) if new == text => {
                self.hint = Some(if nothing {
                    l.pick("바뀐 줄 없음", "No changed lines").into()
                } else {
                    l.pick("맞출 서식 없음", "Nothing to format").into()
                });
            }
            Ok(new) => {
                let n: u32 = tidy::changed_rows(&text, &new).iter().map(|r| r.end() - r.start() + 1).sum();
                let back = window.focused(cx);
                c.editor.update(cx, |e, cx| {
                    let (at, scroll) = (e.cursor_position(), e.scroll_offset());
                    e.replace_all(new, window, cx);
                    e.set_cursor_position(at, window, cx);
                    e.set_scroll_offset(scroll, cx);
                });
                if let Some(b) = back {
                    b.focus(window, cx);
                }
                self.hint = Some(match l {
                    Lang::Ko => format!("{n}줄 서식 맞춤"),
                    Lang::En => format!("Formatted {n} lines"),
                });
                self.undo = Some(Undo::Tidy(path, text.into()));
                self.untidy = 0;
            }
            Err(Failed::Syntax) => {
                self.notice = Some(
                    l.pick("구문 오류가 있어 서식을 맞추지 않았습니다", "Not formatted: the code has syntax errors")
                        .into(),
                );
            }
            Err(Failed::Changed) => {
                self.notice = Some(l.pick("서식을 맞출 수 없는 파일입니다", "This file cannot be formatted").into());
            }
        }
        cx.notify();
    }

    /// 안내 옆의 되돌리기
    fn undo_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.undo.take() {
            Some(Undo::Tidy(path, before)) => {
                if let Some(c) = self.active.map(|a| &self.codes[a]).filter(|c| c.path == path) {
                    c.editor.update(cx, |e, cx| {
                        let (at, scroll) = (e.cursor_position(), e.scroll_offset());
                        e.replace_all(before, window, cx);
                        e.set_cursor_position(at, window, cx);
                        e.set_scroll_offset(scroll, cx);
                    });
                    self.look_for_untidy(cx);
                }
            }
            Some(Undo::Revert(path, before)) => {
                if let Some(root) = &self.root
                    && let Err(e) = std::fs::write(root.join(&path), &before)
                {
                    self.notice = Some(e.to_string());
                }
                self.pending.files.insert(path);
                self.load(window, cx);
            }
            None => {}
        }
        self.hint = None;
        cx.notify();
    }

    /// 파일 하나를 비교 기준의 내용으로 되돌린다. 먼저 묻고, 되돌린 뒤에도 한 번 물릴 수 있다.
    fn revert_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((root, base)) =
            self.model.as_ref().and_then(|m| Some((m.project.root.clone(), m.review.as_ref().ok()?.base.clone())))
        else {
            return;
        };
        let l = self.lang;
        let from =
            if self.base == "HEAD" { l.pick("마지막 커밋", "the last commit").into() } else { self.base.clone() };
        let answer = window.prompt(
            PromptLevel::Warning,
            &match l {
                Lang::Ko => format!("이 파일을 {from}의 내용으로 되돌릴까요?"),
                Lang::En => format!("Revert this file to {from}?"),
            },
            Some(&path),
            &[l.pick("되돌리기", "Revert"), l.pick("취소", "Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            // 고치던 것을 저장하려고 기다리고 있었다면 되돌린 다음에 덮어쓰지 않게 멈춘다.
            let _ = this.update(cx, |this, _| this.save_timer = None);
            let (at, file) = (root.clone(), path.clone());
            let job = cx.background_executor().spawn(async move {
                let before = std::fs::read(at.join(&file)).ok();
                git::restore(&at, &base, &file).map(|()| before)
            });
            let done = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let declared = this.charset();
                match done {
                    Ok(before) => {
                        // 고치던 내용도 함께 버린다. 디스크의 새 내용을 다시 읽는다.
                        if let Some(c) = this.codes.iter_mut().find(|c| c.path == path && !c.removed) {
                            (c.dirty, c.conflict) = (false, false);
                            if let Loaded::Text(t, e) = code::load(&root.join(&path), declared) {
                                (c.disk, c.charset, c.blame) = (t.clone(), e, None);
                                replace_text(&c.editor, &t, window, cx);
                            }
                        }
                        let name = path.rsplit('/').next().unwrap_or(&path);
                        this.hint = Some(format!("{}: {name}", l.pick("되돌렸습니다", "Reverted")));
                        this.undo = before.map(|b| Undo::Revert(path.clone(), b));
                        this.pending.files.insert(path);
                        this.load(window, cx);
                    }
                    Err(e) => this.notice = Some(e.text(this.lang)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_diff(&mut self, _: &ToggleDiff, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(a) = self.active {
            self.codes[a].show_diff = !self.codes[a].show_diff;
            self.update_diff(cx);
            cx.notify();
        }
    }

    // ── 명령 ────────────────────────────────────────────────

    /// 아래 칸에 적은 것을 실행한다. 정해 둔 메모리를 이미 넘었으면 한 번 묻는다.
    fn run_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.command.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        if self.settings.command != text {
            self.settings.command = text.clone();
            self.settings.save();
        }
        let (used, l) = (self.job_memory(), self.lang);
        let Some(budget) = self.settings.memory_budget_mb.map(|m| m * 1024 * 1024).filter(|b| used > *b) else {
            return self.start_job(text, window, cx);
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &match l {
                Lang::Ko => format!("작업이 이미 메모리를 {} 쓰고 있습니다. 그래도 시작할까요?", view::mb(used)),
                Lang::En => format!("Jobs already use {} of memory. Start anyway?", view::mb(used)),
            },
            Some(&match l {
                Lang::Ko => format!("{text}\n설정에서 정한 메모리 예산: {}", view::mb(budget)),
                Lang::En => format!("{text}\nMemory budget in Settings: {}", view::mb(budget)),
            }),
            &[l.pick("시작", "Start"), l.pick("취소", "Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| this.start_job(text, window, cx));
            }
        })
        .detach();
    }

    /// 돌고 있는 작업이 쓰는 메모리의 합
    fn job_memory(&self) -> u64 {
        self.jobs.iter().map(|j| j.memory).sum()
    }

    fn start_job(&mut self, command: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cwd) = self.root.clone() {
            self.start_job_in(cwd, command, window, cx);
        }
    }

    fn start_job_in(&mut self, cwd: PathBuf, command: String, window: &mut Window, cx: &mut Context<Self>) {
        self.autosave(cx);
        let title = match command.split_whitespace().next() {
            Some(_) => command.chars().take(40).collect(),
            None => self.shell().map(|s| s.name).unwrap_or_else(|| self.t("터미널", "Terminal").to_string()),
        };
        let open = command.is_empty();
        let spec = JobSpec {
            title,
            command,
            cwd,
            // 고르지 않았으면 사용자의 터미널과 똑같이 둔다.
            code_page: self.output().and_then(output::code_page),
            ..Default::default()
        };
        let id = self.submit(spec, None, window, cx);
        if open {
            // Git Bash와 WSL은 셸 하나를 띄워도 프로세스가 둘이다.
            let two = self.shell().is_some_and(|s| s.name == "Git Bash" || s.kind == ShellKind::Wsl);
            self.plain.insert(id, if two { 2 } else { 1 });
        }
    }

    /// 셸만 연 터미널은 멈출 작업이 없다. 탭을 바로 닫되, 안에서 무엇이 돌고 있으면 먼저 묻는다.
    fn close_terminal(&mut self, id: JobId, window: &mut Window, cx: &mut Context<Self>) {
        let usual = self.plain.get(&id).copied().unwrap_or(1);
        let busy = self.jobs.iter().any(|j| j.id == id && !j.is_done() && (j.agent || j.processes > usual));
        if !busy {
            return self.discard_terminal(id, window, cx);
        }
        let l = self.lang;
        let answer = window.prompt(
            PromptLevel::Warning,
            l.pick("터미널을 닫을까요?", "Close this terminal?"),
            Some(l.pick("안에서 실행 중인 프로그램도 함께 끝납니다", "The program running in it will stop too")),
            &[l.pick("닫기", "Close"), l.pick("취소", "Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| this.discard_terminal(id, window, cx));
            }
        })
        .detach();
    }

    fn discard_terminal(&mut self, id: JobId, window: &mut Window, cx: &mut Context<Self>) {
        if self.jobs.iter().any(|j| j.id == id && j.is_done()) {
            return self.close_job(id, window, cx);
        }
        self.closing.insert(id);
        self.sup.stop(id);
        self.terms.remove(&id);
        self.plain.remove(&id);
        self.follow_jobs(cx);
        if self.job == Some(id) {
            self.show_last_job(window, cx);
        }
    }

    fn show_last_job(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.jobs.last().map(|j| j.id) {
            Some(next) => self.show_job(next, window, cx),
            None => {
                self.job = None;
                self.focus.focus(window, cx);
            }
        }
    }

    fn read_jobs(&mut self) {
        let mut jobs = self.sup.jobs();
        let mut gone = vec![];
        jobs.retain(|j| {
            let closed = self.closing.contains(&j.id);
            if closed && j.is_done() {
                gone.push(j.id);
            }
            !closed
        });
        for id in gone {
            self.sup.remove(id);
            self.closing.remove(&id);
        }
        self.jobs = jobs;
    }

    /// 작업을 맡기고 그 화면을 연다. `intro`는 터미널 맨 위에 흐리게 적는다.
    fn submit(&mut self, spec: JobSpec, intro: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> JobId {
        let id = self.add_job(spec, intro, cx);
        if self.settings.layout == Layout::Source {
            self.set_layout(Layout::Split, window, cx);
        }
        self.show_job(id, window, cx);
        id
    }

    /// 화면을 옮기지 않고 작업만 맡긴다.
    fn add_job(&mut self, spec: JobSpec, intro: Option<&str>, cx: &mut Context<Self>) -> JobId {
        // 화면을 먼저 만들어야 첫 출력을 놓치지 않는다. 출력은 이 함수가 끝난 뒤에야 전달된다.
        let id = self.sup.submit(JobSpec { rows: START.0, cols: START.1, shell: self.shell(), ..spec });
        let term = cx.new(Terminal::new);
        let (chosen, project) = (self.output(), self.charset());
        term.update(cx, |t, _| {
            t.lang = self.lang;
            t.set_charset(chosen, project);
        });
        if let Some(t) = intro {
            // 설정 파일에서 온 글이라 터미널을 조종하는 문자를 뺀다.
            let clean: String = t.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
            let text = format!("\x1b[2m{}\x1b[0m\r\n", clean.replace('\n', "\r\n"));
            term.update(cx, |t, cx| t.output(text.as_bytes(), cx));
        }
        cx.subscribe(&term, move |this, _, e: &TerminalEvent, _| match e {
            TerminalEvent::Input(b) => this.sup.write(id, b),
            TerminalEvent::Resize { rows, cols } => this.sup.resize(id, *rows, *cols),
            TerminalEvent::Cleared => this.sup.clear(id),
        })
        .detach();
        self.terms.insert(id, term);
        id
    }

    fn show_job(&mut self, id: JobId, window: &mut Window, cx: &mut Context<Self>) {
        self.job = Some(id);
        if let Some(r) = &mut self.request {
            r.shown = false;
        }
        self.read_jobs();
        if let Some(i) = self.jobs.iter().position(|j| j.id == id) {
            self.job_tabs.scroll_to_item(i);
        }
        if let Some(t) = self.terms.get(&id) {
            t.read(cx).focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn close_job(&mut self, id: JobId, window: &mut Window, cx: &mut Context<Self>) {
        let done = self.jobs.iter().any(|j| j.id == id && j.is_done());
        if self.debug.as_ref().is_some_and(|d| d.job == Some(id)) {
            self.end_debug(cx);
        }
        if done {
            self.sup.remove(id);
            self.terms.remove(&id);
            self.plain.remove(&id);
            self.launched.remove(&id);
            self.again.remove(&id);
            self.why.remove(&id);
        } else {
            self.sup.stop(id);
        }
        self.follow_jobs(cx);
        if done && self.job == Some(id) {
            self.show_last_job(window, cx);
        }
    }

    /// 작업의 상태가 달라질 때마다 화면을 맞춘다. 도는 작업이 있으면 메모리와 시간 때문에 1초마다 온다.
    fn follow_jobs(&mut self, cx: &mut Context<Self>) {
        self.read_jobs();
        let job = self.debug.as_ref().and_then(|d| d.job);
        if job.is_some_and(|id| self.jobs.iter().any(|j| j.id == id && j.is_done())) {
            self.end_debug(cx);
        }
        self.explain_failures(cx);
        self.finish_git_jobs(cx);
        self.follow_update(cx);
        let ended = |id: &JobId| self.jobs.iter().any(|j| j.id == *id && j.is_done());
        if let Some(id) = self.again.iter().copied().find(ended) {
            self.again.remove(&id);
            let this = cx.weak_entity();
            let window = self.window;
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, w, cx| this.update(cx, |t, cx| t.run_again(id, w, cx)));
            });
        }
        cx.notify();
    }

    /// 사용자가 고른 출력 인코딩
    fn output(&self) -> Option<Charset> {
        charset::find(self.settings.output.get(self.root.as_ref()?)?)
    }

    /// `None`이면 저절로 정하게 한다.
    fn choose_output(&mut self, e: Option<Charset>, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        match e {
            Some(e) => self.settings.output.insert(root, e.name().into()),
            None => self.settings.output.remove(&root),
        };
        self.settings.save();
        let project = self.charset();
        for t in self.terms.values() {
            t.update(cx, |t, _| t.set_charset(e, project));
        }
        // 이미 떠 있는 자바와 콘솔의 인코딩은 바꿀 수 없다.
        self.hint = (self.running() > 0)
            .then(|| self.t("인코딩은 다음 실행부터 적용", "The encoding applies from the next run").into());
        cx.notify();
    }

    /// 이 프로젝트에서 UTF-8이 아닌 파일을 읽을 인코딩
    fn charset(&self) -> Option<Charset> {
        charset::find(self.settings.ide.get(self.root.as_ref()?)?.encoding.as_deref()?)
    }

    /// 실행할 때 쓸 자바를 미리 찾아 아래쪽 줄에 보인다.
    fn find_java(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.model.clone() else { return };
        let (c, picked) = (self.config().cloned(), self.picked_jdk().map(|p| p.to_path_buf()));
        let saved = c.as_ref().and_then(|c| self.saved_server(&c.name)).cloned();
        let same = m.project.root.clone();
        let job = cx.background_executor().spawn(async move {
            let machine = jdk::Machine::read(Some(&m.project.root));
            let c = c.map(|mut c| {
                if matches!(c.kind, RunKind::Server(_)) {
                    let found = server::installed(&m.project.root);
                    server::resolve(&mut c, &m.project, saved.as_ref(), &found);
                }
                c
            });
            let need = jdk::need(c.as_ref(), &m.project);
            Java { choice: jdk::choose(&need, &machine, picked.as_deref()), need }
        });
        cx.spawn(async move |this, cx| {
            let j = job.await;
            let _ = this.update(cx, |this, cx| {
                if this.root.as_ref() == Some(&same) {
                    this.java = Some(j);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 실행 구성이 실패로 끝났으면 출력에서 까닭을 찾는다.
    fn explain_failures(&mut self, cx: &mut Context<Self>) {
        for j in &self.jobs {
            if !self.launched.contains_key(&j.id) || self.why.contains_key(&j.id) {
                continue;
            }
            match &j.state {
                JobState::Done(End::CouldNotStart(e)) => {
                    let text = match e {
                        StartError::Program(p, _) => not_started(self.lang, p),
                        _ => None,
                    };
                    self.why.insert(j.id, text.map(|text| Why { text, at: None, jdk: false }));
                }
                JobState::Done(End::Failed(_)) => {
                    self.why.insert(j.id, None);
                    let id = j.id;
                    cx.spawn(async move |this, cx| {
                        // 끝난 뒤에도 마지막 출력이 조금 늦게 온다.
                        cx.background_executor().timer(Duration::from_millis(300)).await;
                        let _ = this.update(cx, |this, cx| {
                            let Some(text) = this.terms.get(&id).map(|t| t.read(cx).all_text()) else { return };
                            let found = this.model.as_ref().and_then(|m| why(this.lang, &m.project, &text));
                            this.why.insert(id, found);
                            cx.notify();
                        });
                    })
                    .detach();
                }
                _ => {}
            }
        }
    }

    /// 남은 작업을 모두 끝낸다. 화면이 더 읽지 않을 출력을 기다리느라 멈추지 않게 길을 먼저 닫는다.
    fn end_jobs(&mut self) {
        self.news.output.close();
        self.sup.shutdown();
    }

    // ── 배치와 설정 ─────────────────────────────────────────

    /// 목록이 비어 있으면 화면에 없으므로 전체 화면에 포커스를 둔다.
    fn focus_list(&self, window: &mut Window, cx: &mut Context<Self>) {
        let empty = self.rows.borrow().is_empty();
        let h = if empty { self.focus.clone() } else { self.tree.read(cx).focus_handle(cx) };
        h.focus(window, cx);
    }

    fn set_layout(&mut self, l: Layout, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.layout = l;
        self.settings.save();
        // 사라지는 쪽에 포커스가 남으면 단축키가 먹지 않는다. 보이는 쪽으로 옮긴다.
        match l {
            Layout::Source => self.focus_list(window, cx),
            Layout::Command => match self.job {
                Some(id) => self.show_job(id, window, cx),
                None => self.command.update(cx, |c, cx| c.focus(window, cx)),
            },
            Layout::Split => {}
        }
        cx.notify();
    }

    fn change_settings(&mut self, f: impl FnOnce(&mut Settings), window: &mut Window, cx: &mut Context<Self>) {
        f(&mut self.settings);
        self.settings.save();
        self.lang = self.settings.language();
        self.keys = self.settings.keys.unwrap_or(self.keys);
        self.apply_keys(cx);
        if !self.settings.api_call {
            self.request = None;
        }
        apply_look(self.settings.look, window, cx);
        self.placeholders(window, cx);
        self.rebuild(cx);
        self.open_selected(window, cx);
    }

    fn apply_keys(&mut self, cx: &mut Context<Self>) {
        let mac = cfg!(target_os = "macos");
        let keys = match (self.keys, &self.settings.imported) {
            (Keys::Imported, Some(i)) => i.keys.clone(),
            (Keys::Eclipse, _) => keymap::preset(Preset::Eclipse, mac),
            _ => keymap::preset(Preset::IntelliJ, mac),
        };
        if self.bound.1.is_empty() || self.bound.0 != keys {
            let name = bind_ide_keys(&keys, cx);
            self.bound = (keys, name);
        }
    }

    /// 단축키가 듣는 화면의 이름
    fn key_context(&self) -> String {
        let stopped = self.debug.as_ref().is_some_and(|d| d.stop.is_some());
        format!("Workspace {}{}", self.bound.1, if stopped { " Stopped" } else { "" })
    }

    /// 작업 공간을 바로 찾을 수 있을 때만 단축키를 가져온다. 아니면 Eclipse 기본 단축키를 쓴다.
    fn import_eclipse_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = keymap::eclipse_workspace(self.root.as_deref().unwrap_or(std::path::Path::new("")));
        match here.and_then(|w| keymap::from_eclipse(&w, cfg!(target_os = "macos"))) {
            Some(f) => self.use_keymap(f, window, cx),
            None => self.change_settings(|s| s.keys = Some(Keys::Eclipse), window, cx),
        }
    }

    /// 메뉴에서 골랐을 때만 IDE의 설정 폴더를 읽는다.
    fn import_intellij(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match keymap::intellij_dir() {
            Some(d) => self.use_keymap(keymap::from_intellij(&d, cfg!(target_os = "macos")), window, cx),
            None => {
                self.notice = Some(
                    self.t(
                        "이 컴퓨터에서 IntelliJ 설정을 찾지 못했습니다",
                        "No IntelliJ settings were found on this computer",
                    )
                    .into(),
                );
                cx.notify();
            }
        }
    }

    /// 작업 공간의 자리는 사용자마다 달라서, 못 찾으면 고르게 한다.
    fn import_eclipse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mac = cfg!(target_os = "macos");
        let here = keymap::eclipse_workspace(self.root.as_deref().unwrap_or(std::path::Path::new("")));
        if let Some(f) = here.and_then(|w| keymap::from_eclipse(&w, mac)) {
            return self.use_keymap(f, window, cx);
        }
        let ask = self.t("Eclipse 작업 공간 폴더", "Eclipse workspace folder").to_string();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(ask.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(p))) = rx.await else { return };
            let Some(p) = p.into_iter().next() else { return };
            let _ = this.update_in(cx, |this, window, cx| match keymap::from_eclipse(&p, mac) {
                Some(f) => this.use_keymap(f, window, cx),
                None => {
                    let why = this.t(
                        "Eclipse 작업 공간이 아닙니다. .metadata 폴더가 들어 있는 폴더를 고르세요",
                        "Not an Eclipse workspace. Pick the folder that contains .metadata",
                    );
                    this.notice = Some(why.into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn use_keymap(&mut self, f: keymap::Found, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.lang;
        let mut say = match l {
            Lang::Ko => format!("단축키를 {} 키맵으로 바꿨습니다. 기본값과 다른 것: {}", f.map.name, f.changed),
            Lang::En => format!("Shortcuts now follow {}. Different from the defaults: {}", f.map.name, f.changed),
        };
        if let Some(b) = &f.unknown_base {
            let why = l.pick(
                "바탕 키맵의 기본값을 몰라 IntelliJ 기본값으로 채웠습니다",
                "its base keymap is unknown here, so IntelliJ defaults fill the gaps",
            );
            say.push_str(&format!(". {b}: {why}"));
        }
        if !f.dropped.is_empty() {
            let why = l.pick("글자 입력을 막거나 읽을 수 없어 뺀 키", "Left out, unreadable or would block typing");
            say.push_str(&format!(". {why}: {}", f.dropped.join(", ")));
        }
        self.change_settings(
            |s| {
                s.imported = Some(f.map);
                s.keys = Some(Keys::Imported);
            },
            window,
            cx,
        );
        self.notice = None;
        self.hint = Some(say);
        cx.notify();
    }

    fn pick_folder(&mut self, _: &OpenFolder, window: &mut Window, cx: &mut Context<Self>) {
        let rx =
            cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await
                && let Some(p) = p.into_iter().next()
            {
                let _ = this.update_in(cx, |this, window, cx| this.open_root(p, window, cx));
            }
        })
        .detach();
    }

    /// 닫아도 되면 참. 저장하지 않은 파일이나 실행 중인 작업이 있으면 묻고, 닫기를 고르면 스스로 닫는다.
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.autosave(cx);
        let (unsaved, running, l) = (self.unsaved(), self.running(), self.lang);
        if unsaved.is_empty() && running == 0 {
            return true;
        }
        let mut detail = vec![];
        if !unsaved.is_empty() {
            detail.push(format!("{}: {}", l.pick("저장하지 않은 파일", "Unsaved files"), unsaved.join(", ")));
        }
        if running > 0 {
            detail.push(format!("{}: {running}", l.pick("닫으면 멈추는 작업", "Jobs that will stop")));
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            l.pick("beanlens를 닫을까요?", "Close beanlens?"),
            Some(&detail.join("\n")),
            &[l.pick("닫기", "Close"), l.pick("취소", "Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |_, cx| {
            if answer.await == Ok(0) {
                let _ = cx.update(|window, _| window.remove_window());
            }
        })
        .detach();
        false
    }

    fn quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close(window, cx) {
            window.remove_window();
        }
    }

    fn unsaved(&self) -> Vec<String> {
        self.codes.iter().filter(|c| c.dirty).map(|c| c.path.clone()).collect()
    }

    fn running(&self) -> usize {
        self.jobs.iter().filter(|j| matches!(j.state, JobState::Running)).count()
    }
}

/// 정리할 줄: 기준과 비교해 바뀐 줄
fn rows_to_tidy(m: &Model, path: &str, disk: &str, text: &str) -> Vec<std::ops::RangeInclusive<u32>> {
    let old = match &m.review {
        // 기준에 없던 파일은 모든 줄이 새것이다.
        Ok(r) => {
            let one = [path.to_string()];
            git::contents(&m.project.root, &r.base, &one).ok().map(|mut x| x.remove(path).unwrap_or_default())
        }
        Err(_) => None,
    };
    tidy::changed_rows(&old.unwrap_or_else(|| disk.to_string()).replace("\r\n", "\n"), text)
}

fn pos(line: u32) -> gpui_kit::component::input::Position {
    gpui_kit::component::input::Position::new(line, 0)
}

/// 내용만 바꾸고 커서, 스크롤, 포커스는 그대로 둔다.
fn replace_text(e: &Entity<EditorState>, text: &str, window: &mut Window, cx: &mut App) {
    let back = window.focused(cx);
    e.update(cx, |e, cx| {
        let (at, scroll) = (e.cursor_position(), e.scroll_offset());
        e.set_value(text.replace("\r\n", "\n"), window, cx);
        e.set_cursor_position(at, window, cx);
        e.set_scroll_offset(scroll, cx);
    });
    if let Some(b) = back {
        b.focus(window, cx);
    }
}

fn name_of(p: &std::path::Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

fn apply_look(look: Look, window: &mut Window, cx: &mut App) {
    let dark = match look {
        Look::Light => false,
        Look::Dark => true,
        Look::System => matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark),
    };
    Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
    Theme::update(cx, |t| {
        t.radius = px(4.);
        t.font_size = px(14.);
        let c = &mut t.colors;
        if dark {
            c.background = rgb(0x1b1e1d).into();
            c.foreground = rgb(0xdfe4e1).into();
            c.sidebar = rgb(0x171a19).into();
            // 메뉴와 문서의 표
            c.popover = rgb(0x202423).into();
            c.title_bar = rgb(0x171a19).into();
            c.border = rgb(0x2e3331).into();
            c.muted = rgb(0x262b29).into();
            c.muted_foreground = rgb(0x8f9994).into();
            c.primary = rgb(0x5fb795).into();
            c.button_primary = c.primary;
            c.button_primary_hover = rgb(0x73c5a5).into();
            c.button_primary_active = rgb(0x52a583).into();
            c.button_primary_foreground = rgb(0x0f1a15).into();
            c.primary_foreground = rgb(0x0f1a15).into();
            c.list_active = rgb(0x243a32).into();
            c.list_active_border = rgb(0x5fb795).into();
            c.list_hover = rgb(0x222725).into();
            c.tab_bar_segmented = rgb(0x202523).into();
            c.tab_active = rgb(0x39413d).into();
        } else {
            c.background = rgb(0xffffff).into();
            c.foreground = rgb(0x1d2421).into();
            c.sidebar = rgb(0xf5f7f6).into();
            c.title_bar = rgb(0xf5f7f6).into();
            c.border = rgb(0xdce1de).into();
            c.muted = rgb(0xeef1ef).into();
            c.muted_foreground = rgb(0x66716c).into();
            c.primary = rgb(0x1f6b50).into();
            c.button_primary = c.primary;
            c.button_primary_hover = rgb(0x287d5f).into();
            c.button_primary_active = rgb(0x185843).into();
            c.button_primary_foreground = rgb(0xffffff).into();
            c.primary_foreground = rgb(0xffffff).into();
            c.list_active = rgb(0xdcebe4).into();
            c.list_active_border = rgb(0x1f6b50).into();
            c.list_hover = rgb(0xebefed).into();
            c.tab_bar_segmented = rgb(0xe6ebe8).into();
            c.tab_active = rgb(0xffffff).into();
        }
        c.link = rgb(if dark { 0x7fb2f8 } else { 0x2563c9 }).into();
        c.table_head = c.sidebar;
        c.table_head_foreground = c.muted_foreground;
        c.link_hover = c.link;
        c.link_active = c.link;
        // 줄 번호 자리도 소스와 같은 바탕을 쓴다.
        let bg = t.colors.background;
        let h = &mut Arc::make_mut(&mut t.highlight_theme).style;
        h.editor_background = Some(bg);
        h.editor_gutter_background = Some(bg);
        // 커서가 있는 줄의 색이 바뀐 줄과 멈춘 줄의 색을 가리지 않게 한다.
        h.editor_active_line = Some(t.colors.foreground.opacity(0.035));
    });
}

#[path = "arrange.rs"]
mod arrange;
#[path = "debug.rs"]
mod debug;
#[path = "debug_view.rs"]
mod debug_view;
#[path = "env_grid.rs"]
mod env_grid;
#[path = "menu.rs"]
mod menu;
#[path = "preview.rs"]
pub mod preview;
#[path = "request.rs"]
mod request;
#[path = "sheets.rs"]
mod sheets;
#[path = "update.rs"]
mod update;
#[path = "vcs.rs"]
mod vcs;
#[path = "vcs_view.rs"]
mod vcs_view;
#[path = "view.rs"]
mod view;

use sheets::Sheet;

#[cfg(test)]
mod tests {
    use super::{Layout, NavTab, Workspace, bind_keys};
    use gpui_kit::{Entity, Focusable as _, TestAppContext, VisualTestContext};
    use std::path::Path;

    fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
        });
        let (w, cx) = cx.add_window_view(|window, cx| Workspace::new(None, window, cx));
        w.update(cx, |w, cx| {
            w.root = Some(Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf());
            cx.notify();
        });
        cx.run_until_parked();
        (w, cx)
    }

    #[gpui_kit::test]
    fn shortcuts_work_after_the_focused_side_is_hidden(cx: &mut TestAppContext) {
        let (w, cx) = open(cx);
        let layout = |cx: &mut VisualTestContext| w.read_with(cx, |w, _| w.settings.layout);
        cx.update(|window, cx| w.update(cx, |w, cx| w.start_job("sleep 20".into(), window, cx)));
        cx.run_until_parked();
        // 터미널에 포커스가 있는 채로 소스만 보기
        for (key, want) in [("1", Layout::Source), ("2", Layout::Command), ("3", Layout::Split), ("1", Layout::Source)]
        {
            let m = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
            cx.simulate_keystrokes(&format!("{m}-{key}"));
            cx.run_until_parked();
            assert_eq!(layout(cx), want);
        }
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-k" } else { "ctrl-k" });
        cx.run_until_parked();
        let focused = cx.update(|window, cx| w.read(cx).filter.read(cx).focus_handle(cx).is_focused(window));
        assert!(focused, "찾기 칸으로 가야 한다");
        cx.simulate_input("주문 order");
        assert_eq!(w.read_with(cx, |w, cx| w.filter.read(cx).value().to_string()), "주문 order");
        w.update(cx, |w, _| w.sup.shutdown());
    }

    #[gpui_kit::test]
    fn a_plain_terminal_is_closed_rather_than_stopped(cx: &mut TestAppContext) {
        let (w, cx) = open(cx);
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                w.root = Some(std::env::temp_dir());
                w.start_job(String::new(), window, cx);
                w.start_job("sleep 20".into(), window, cx);
            })
        });
        cx.run_until_parked();
        let ids = w.read_with(cx, |w, _| w.sup.jobs().iter().map(|j| j.id).collect::<Vec<_>>());
        assert!(w.read_with(cx, |w, _| w.plain.contains_key(&ids[0]) && !w.plain.contains_key(&ids[1])));
        cx.update(|window, cx| w.update(cx, |w, cx| w.close_terminal(ids[0], window, cx)));
        // 탭은 바로 없어지고, 작업은 셸이 끝난 다음에 버린다.
        assert_eq!(w.read_with(cx, |w, _| w.jobs.iter().map(|j| j.id).collect::<Vec<_>>()), [ids[1]]);
        let since = std::time::Instant::now();
        while w.read_with(cx, |w, _| w.sup.jobs().len()) > 1 {
            assert!(since.elapsed() < std::time::Duration::from_secs(20), "셸이 끝나지 않는다");
            std::thread::sleep(std::time::Duration::from_millis(20));
            w.update(cx, |w, cx| w.follow_jobs(cx));
        }
        assert!(w.read_with(cx, |w, _| w.closing.is_empty()));
        w.update(cx, |w, _| w.sup.shutdown());
    }

    #[gpui_kit::test]
    fn panels_go_where_they_are_put(cx: &mut TestAppContext) {
        use crate::panes::{Beside, Pane, Place, Side};
        let (w, cx) = open(cx);
        let at = |cx: &mut VisualTestContext, p: Pane| {
            cx.run_until_parked();
            w.read_with(cx, |w, _| w.spot(p)).unwrap_or_else(|| panic!("{p:?}가 보이지 않는다"))
        };
        let put = |cx: &mut VisualTestContext, p, beside, side| {
            w.update(cx, |w, cx| w.move_pane(p, beside, side, cx));
        };
        let (list, source, runs) = (at(cx, Pane::List), at(cx, Pane::Source), at(cx, Pane::Commands));
        assert!(list.right() <= source.left() && source.right() <= runs.left(), "{list:?} {source:?} {runs:?}");

        put(cx, Pane::Commands, Beside::Edge, Side::Bottom);
        let (list, source, runs) = (at(cx, Pane::List), at(cx, Pane::Source), at(cx, Pane::Commands));
        assert!(runs.top() >= list.bottom() && runs.left() == list.left() && runs.right() == source.right());

        put(cx, Pane::Commands, Beside::Pane(Pane::Source), Side::Bottom);
        let (list, source, runs) = (at(cx, Pane::List), at(cx, Pane::Source), at(cx, Pane::Commands));
        assert!(runs.top() >= source.bottom() && runs.left() == source.left() && list.bottom() == runs.bottom());

        put(cx, Pane::List, Beside::Edge, Side::Right);
        assert!(at(cx, Pane::List).left() >= at(cx, Pane::Source).right());
        put(cx, Pane::List, Beside::Edge, Side::Top);
        assert!(at(cx, Pane::List).bottom() <= at(cx, Pane::Source).top());

        // 한쪽만 보일 때도 배치는 남는다.
        let before = w.read_with(cx, |w, _| w.settings.panes.clone());
        cx.update(|window, cx| w.update(cx, |w, cx| w.set_layout(Layout::Command, window, cx)));
        at(cx, Pane::Commands);
        assert!(w.read_with(cx, |w, _| w.spot(Pane::List)).is_none());
        cx.update(|window, cx| w.update(cx, |w, cx| w.set_layout(Layout::Split, window, cx)));
        at(cx, Pane::List);
        w.read_with(cx, |w, _| {
            assert!(w.settings.panes.same_shape(&before) && !w.settings.panes.same_shape(&Place::default()))
        });
    }

    /// 명령과 에이전트는 한 칸에서 시작하고 서로 기다리지 않는다. 정해 둔 메모리를 넘었을 때만 한 번 묻는다.
    #[gpui_kit::test]
    fn agents_and_commands_start_from_one_place(cx: &mut TestAppContext) {
        let (w, cx) = open(cx);
        let start = |cx: &mut VisualTestContext, command: &str| {
            cx.update(|window, cx| {
                w.update(cx, |w, cx| {
                    w.command.update(cx, |c, cx| c.set_value(command.to_string(), window, cx));
                    w.run_command(window, cx);
                })
            });
            cx.run_until_parked();
        };
        let started = |cx: &mut VisualTestContext| w.read_with(cx, |w, _| w.jobs.len());
        for c in ["sleep 20", "claude --version", "sleep 21"] {
            start(cx, c);
        }
        assert_eq!(started(cx), 3);
        let agents = w.read_with(cx, |w, _| w.jobs.iter().map(|j| j.agent).collect::<Vec<_>>());
        assert_eq!(agents, [false, true, false]);
        assert_eq!(w.read_with(cx, |w, _| w.settings.command.clone()), "sleep 21");

        w.update(cx, |w, _| {
            w.settings.memory_budget_mb = Some(1);
            w.jobs[0].memory = 5 * 1024 * 1024;
        });
        start(cx, "sleep 22");
        assert!(cx.has_pending_prompt() && started(cx) == 3, "묻는 동안에는 시작하지 않는다");
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(started(cx), 3);
        start(cx, "sleep 22");
        cx.simulate_prompt_answer("Start");
        cx.run_until_parked();
        assert_eq!(started(cx), 4);
        w.update(cx, |w, _| w.sup.shutdown());
    }

    const SERVICE: &str = "src/main/java/com/shop/order/OrderServiceImpl.java";

    fn shop(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        shop_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../beanlens-core/tests/fixtures/shop"), false, cx)
    }

    /// 고쳐도 되는 사본. git 저장소로 만들어 둔다.
    struct Copy(std::path::PathBuf);

    impl Copy {
        fn new(name: &str) -> Self {
            let to = std::env::temp_dir().join(format!("beanlens-app-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&to);
            fn copy(a: &Path, b: &Path) {
                std::fs::create_dir_all(b).unwrap();
                for e in std::fs::read_dir(a).unwrap().flatten() {
                    let (p, to) = (e.path(), b.join(e.file_name()));
                    if p.is_dir() {
                        copy(&p, &to);
                    } else {
                        std::fs::copy(&p, &to).unwrap();
                    }
                }
            }
            copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../beanlens-core/tests/fixtures/shop"), &to);
            for a in [&["init", "-q"][..], &["add", "-A"], &["commit", "-qm", "init"]] {
                let mut c = std::process::Command::new("git");
                c.current_dir(&to).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]);
                assert!(c.args(a).status().unwrap().success());
            }
            Self(to)
        }

        fn read(&self) -> String {
            std::fs::read_to_string(self.0.join(SERVICE)).unwrap()
        }
    }

    impl Drop for Copy {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn shop_in<'a>(
        dir: &Path,
        auto_save: bool,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Workspace>, &'a mut VisualTestContext) {
        let (w, cx) = open(cx);
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                w.settings.auto_save = auto_save;
                let root = beanlens_core::project::canonical(dir).unwrap();
                w.model =
                    Some(std::sync::Arc::new(crate::model::load(&root, "HEAD", None, Default::default()).unwrap()));
                w.root = Some(root);
                let g = super::Goto { path: SERVICE.into(), line: 1, end_line: 1, removed: false };
                w.open_file(&g, window, cx);
            })
        });
        cx.run_until_parked();
        (w, cx)
    }

    fn put(w: &Entity<Workspace>, text: &str, cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                let a = w.active.unwrap();
                // `set_value`는 사용자가 고친 것으로 치지 않는다.
                w.codes[a].editor.update(cx, |e, cx| e.replace_all(text.to_string(), window, cx))
            })
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn edits_are_saved_after_a_pause_but_never_over_someone_elses(cx: &mut TestAppContext) {
        let dir = Copy::new("autosave");
        let (w, cx) = shop_in(&dir.0, true, cx);
        let first = dir.read();
        let mine = format!("// 1\n{first}");
        put(&w, &mine, cx);
        assert_eq!(dir.read(), first, "고치는 중에는 쓰지 않는다");
        cx.executor().advance_clock(super::SAVE_AFTER / 2);
        let mine = format!("// 2\n{mine}");
        put(&w, &mine, cx);
        cx.executor().advance_clock(super::SAVE_AFTER * 2 / 3);
        cx.run_until_parked();
        assert_eq!(dir.read(), first, "계속 고치면 시간을 다시 센다");
        cx.executor().advance_clock(super::SAVE_AFTER);
        cx.run_until_parked();
        assert_eq!(dir.read(), mine);
        assert!(w.read_with(cx, |w, _| w.unsaved().is_empty()));

        // 다른 파일로 옮기면 기다리지 않고 저장한다.
        let mine = format!("// 3\n{mine}");
        put(&w, &mine, cx);
        let other = super::Goto {
            path: "src/main/java/com/shop/order/Order.java".into(),
            line: 1,
            end_line: 1,
            removed: false,
        };
        cx.update(|window, cx| w.update(cx, |w, cx| w.open_file(&other, window, cx)));
        assert_eq!(dir.read(), mine);

        // 그 사이 에이전트가 고쳤으면 덮어쓰지 않고 알린다.
        let back = super::Goto { path: SERVICE.into(), ..other };
        cx.update(|window, cx| w.update(cx, |w, cx| w.open_file(&back, window, cx)));
        put(&w, &format!("// 4\n{mine}"), cx);
        std::fs::write(dir.0.join(SERVICE), "agent").unwrap();
        cx.executor().advance_clock(super::SAVE_AFTER * 2);
        cx.run_until_parked();
        assert_eq!(dir.read(), "agent");
        assert!(w.read_with(cx, |w, _| w.codes[w.active.unwrap()].conflict));
    }

    #[gpui_kit::test]
    fn turning_autosave_off_keeps_edits_in_the_editor(cx: &mut TestAppContext) {
        let dir = Copy::new("manual");
        let (w, cx) = shop_in(&dir.0, false, cx);
        let first = dir.read();
        put(&w, "x", cx);
        cx.executor().advance_clock(super::SAVE_AFTER * 3);
        cx.run_until_parked();
        assert_eq!(dir.read(), first);
        cx.update(|window, cx| w.update(cx, |w, cx| w.save(&super::Save, window, cx)));
        assert_eq!(dir.read(), "x");
    }

    #[gpui_kit::test]
    fn formatting_and_reverting_can_be_taken_back(cx: &mut TestAppContext) {
        let dir = Copy::new("revert");
        let (w, cx) = shop_in(&dir.0, true, cx);
        let first = dir.read();
        let line = first.lines().find(|l| l.contains("public Order create(")).unwrap();
        let bad = first.replacen(line, &format!("  {line}"), 1);
        put(&w, &bad, cx);
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                w.look_for_untidy(cx);
                w.save(&super::Save, window, cx);
            })
        });
        cx.run_until_parked();
        assert_eq!(w.read_with(cx, |w, _| w.untidy), 1, "서식이 다른 줄이 있을 때만 단추가 나온다");
        let value = |cx: &mut VisualTestContext| {
            w.read_with(cx, |w, cx| w.codes[w.active.unwrap()].editor.read(cx).value().to_string())
        };
        cx.update(|window, cx| w.update(cx, |w, cx| w.tidy(false, window, cx)));
        cx.run_until_parked();
        assert_eq!((value(cx), w.read_with(cx, |w, _| w.untidy)), (first.clone(), 0));
        cx.update(|window, cx| w.update(cx, |w, cx| w.undo_last(window, cx)));
        cx.run_until_parked();
        assert_eq!(value(cx), bad);

        // 파일을 기준으로 되돌리고, 그것을 다시 물린다.
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                w.autosave(cx);
                let root = w.root.clone().unwrap();
                w.model =
                    Some(std::sync::Arc::new(crate::model::load(&root, "HEAD", None, Default::default()).unwrap()));
                w.revert_file(SERVICE.into(), window, cx);
            })
        });
        assert_eq!(dir.read(), bad, "답하기 전에는 그대로다");
        let answer = w.read_with(cx, |w, _| w.t("되돌리기", "Revert").to_string());
        cx.simulate_prompt_answer(&answer);
        cx.run_until_parked();
        assert_eq!((dir.read(), value(cx)), (first.clone(), first.clone()));
        cx.update(|window, cx| w.update(cx, |w, cx| w.undo_last(window, cx)));
        cx.run_until_parked();
        assert_eq!(dir.read(), bad);
    }

    #[gpui_kit::test]
    fn stopping_at_a_method_keeps_an_existing_breakpoint(cx: &mut TestAppContext) {
        let (w, cx) = shop(cx);
        let text = w.read_with(cx, |w, cx| w.codes[0].editor.read(cx).value().to_string());
        let line = line_of(&text, "public Order create(");
        let g = super::Goto { path: SERVICE.into(), line: line - 1, end_line: line + 7, removed: false };
        let lines =
            |cx: &mut VisualTestContext| w.read_with(cx, |w, _| w.bps.iter().map(|b| b.line).collect::<Vec<_>>());
        for _ in 0..2 {
            cx.update(|window, cx| w.update(cx, |w, cx| w.stop_at(&g, window, cx)));
            assert_eq!(lines(cx), [line + 1]);
        }
    }

    fn line_of(text: &str, part: &str) -> u32 {
        text.lines().position(|l| l.contains(part)).expect(part) as u32 + 1
    }

    #[gpui_kit::test]
    fn breakpoints_snap_follow_and_toggle(cx: &mut TestAppContext) {
        let (w, cx) = shop(cx);
        let lines =
            |cx: &mut VisualTestContext| w.read_with(cx, |w, _| w.bps.iter().map(|b| b.line).collect::<Vec<_>>());
        let text = w.read_with(cx, |w, cx| w.codes[0].editor.read(cx).value().to_string());
        let method = line_of(&text, "public Order create(");
        w.update(cx, |w, cx| w.toggle_breakpoint(method, cx));
        let at = lines(cx);
        assert!(at.len() == 1 && at[0] > method, "선언을 누르면 본문의 첫 줄로 간다: {at:?}");
        // 같은 자리로 옮겨질 곳을 또 눌러도 지워지거나 겹치지 않는다.
        w.update(cx, |w, cx| w.toggle_breakpoint(method, cx));
        assert_eq!(lines(cx), at);
        // 위에 줄이 생기면 따라 내려간다.
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                let t = format!("// 1\n// 2\n{text}");
                w.codes[0].editor.update(cx, |e, cx| e.set_value(t, window, cx));
                w.follow_all_breakpoints(cx);
            })
        });
        cx.run_until_parked();
        w.update(cx, |w, cx| {
            let t = w.codes[0].editor.read(cx).value().to_string();
            w.follow_breakpoints(SERVICE, &t);
        });
        assert_eq!(lines(cx), [at[0] + 2]);
        w.update(cx, |w, cx| w.toggle_breakpoint(at[0] + 2, cx));
        assert!(lines(cx).is_empty());
        w.update(cx, |w, cx| {
            w.toggle_breakpoint(9999, cx);
            assert!(w.bps.is_empty() && w.notice.is_some(), "걸 수 없으면 이유를 알린다");
        });
    }

    #[gpui_kit::test]
    fn requests_start_from_the_code_and_keep_edits(cx: &mut TestAppContext) {
        use beanlens_core::http::{Response, SendError};
        let (w, cx) = shop(cx);
        let pick = |cx: &mut VisualTestContext, method: &str| {
            cx.update(|window, cx| {
                w.update(cx, |w, cx| {
                    let m = w.model.clone().unwrap();
                    let e = m.index.entries.iter().find(|e| e.label.starts_with(method)).unwrap();
                    let d = m.index.method(e.method);
                    let (lead, label) = e.label.split_once(' ').unwrap();
                    let g = super::Goto {
                        path: m.index.method_path(e.method).into(),
                        line: d.line,
                        end_line: d.end_line,
                        removed: false,
                    };
                    w.open_file(&g, window, cx);
                    w.title = Some(super::Row {
                        kind: super::Kind::Entry,
                        mark: super::Mark::None,
                        sql: None,
                        lead: lead.to_string().into(),
                        label: label.to_string().into(),
                        note: "".into(),
                        status: None,
                        refs: vec![],
                        unpushed: false,
                        unsure: false,
                        lazy: false,
                        level: 0,
                        goto: Some(g),
                        details: vec![],
                    });
                    w.open_request(window, cx);
                })
            });
            cx.run_until_parked();
        };
        let text = |cx: &mut VisualTestContext| w.read_with(cx, |w, cx| w.request.as_ref().unwrap().text(cx));
        pick(cx, "POST");
        assert!(w.read_with(cx, |w, _| w.request.is_none()), "켜지 않으면 나오지 않는다");
        cx.update(|window, cx| w.update(cx, |w, cx| w.change_settings(|s| s.api_call = true, window, cx)));
        pick(cx, "POST");
        assert!(text(cx).contains("\"memberId\": 0"), "{}", text(cx));

        // 고친 글은 다른 API를 보고 와도 남는다.
        cx.simulate_input("# mine");
        let mine = text(cx);
        assert!(mine.starts_with("# mine"), "바로 고칠 수 있게 포커스가 간다: {mine}");
        pick(cx, "DELETE");
        assert!(text(cx).starts_with("DELETE"));
        // 채우지 않은 값이 있으면 보내지 않는다.
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-enter" } else { "ctrl-enter" });
        cx.run_until_parked();
        assert!(w.read_with(cx, |w, _| w.request.as_ref().unwrap().problem().unwrap().contains("{id}")));
        pick(cx, "POST");
        assert_eq!(text(cx), mine);

        // 멈춘 요청의 늦은 응답은 버린다.
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                w.on_response(99, Ok(Response::default()), window, cx);
                assert!(!w.request.as_ref().unwrap().answered());
                w.on_response(99, Err(SendError::Refused), window, cx);
                let id = w.submit(
                    super::JobSpec { title: "t".into(), command: "true".into(), ..Default::default() },
                    None,
                    window,
                    cx,
                );
                assert!(!w.request.as_ref().unwrap().shown, "작업을 열면 그 화면이 나온다");
                w.sup.stop(id);
                w.close_request(window, cx);
                assert!(w.request.is_none());
                w.sup.shutdown();
            })
        });
    }

    #[gpui_kit::test]
    fn tidy_follows_the_chosen_shortcuts_and_can_be_undone(cx: &mut TestAppContext) {
        use beanlens_core::keymap::{Act, Found, Imported, Preset, preset};
        let (w, cx) = shop(cx);
        let value =
            |cx: &mut VisualTestContext| w.read_with(cx, |w, cx| w.codes[0].editor.read(cx).value().to_string());
        let good = value(cx);
        let line = good.lines().find(|l| l.contains("public Order create(")).unwrap();
        let bad = good.replacen(line, &format!("  {line}"), 1);
        let spoil = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                w.update(cx, |w, cx| {
                    w.codes[0].editor.update(cx, |e, cx| {
                        e.set_value(bad.clone(), window, cx);
                        e.focus(window, cx);
                    })
                })
            });
            cx.run_until_parked();
        };
        let mac = cfg!(target_os = "macos");
        let key = |p: Preset| preset(p, mac).into_iter().find(|(a, _)| *a == Act::Tidy).unwrap().1.remove(0);
        spoil(cx);
        cx.simulate_keystrokes(&key(Preset::IntelliJ));
        cx.run_until_parked();
        assert_eq!(value(cx), good);
        cx.simulate_keystrokes(if mac { "cmd-z" } else { "ctrl-z" });
        assert_eq!(value(cx), bad, "되돌릴 수 있어야 한다");

        // Eclipse로 바꾸면 예전 키는 듣지 않는다. 편집기가 쓰는 키도 우리 것이 먼저다.
        let choose = |k: super::Keys, cx: &mut VisualTestContext| {
            cx.update(|window, cx| w.update(cx, |w, cx| w.change_settings(|s| s.keys = Some(k), window, cx)));
            cx.run_until_parked();
        };
        choose(super::Keys::Eclipse, cx);
        spoil(cx);
        cx.simulate_keystrokes(&key(Preset::IntelliJ));
        assert_eq!(value(cx), bad);
        cx.simulate_keystrokes(&key(Preset::Eclipse));
        assert_eq!(value(cx), good);

        let map = Imported { name: "Mine".into(), keys: vec![(Act::Tidy, vec!["ctrl-k t".into(), "??-x".into()])] };
        let found = Found { map, changed: 1, dropped: vec!["R".into()], unknown_base: None };
        cx.update(|window, cx| w.update(cx, |w, cx| w.use_keymap(found, window, cx)));
        assert!(w.read_with(cx, |w, _| w.hint.clone().unwrap().contains('R')));
        spoil(cx);
        cx.simulate_keystrokes("ctrl-k t");
        assert_eq!(value(cx), good);
        choose(super::Keys::IntelliJ, cx);
        spoil(cx);
        cx.simulate_keystrokes(&key(Preset::IntelliJ));
        assert_eq!(value(cx), good, "다시 고르면 다시 듣는다");
    }

    #[gpui_kit::test]
    fn stopping_shows_the_line_and_frees_keys_afterwards(cx: &mut TestAppContext) {
        use beanlens_debug::{Event, Frame, Stop};
        let (w, cx) = shop(cx);
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                w.set_layout(Layout::Command, window, cx);
                w.attach("t".into(), "127.0.0.1".into(), port, window, cx);
                w.on_debug(Event::Connected("x".into()), window, cx);
                let frame = |class: &str, file: Option<&str>| Frame {
                    package: "com.shop.order".into(),
                    class: class.into(),
                    method: "create".into(),
                    file: file.map(Into::into),
                    line: file.map(|_| 20),
                };
                let frames = vec![frame("Library", None), frame("OrderServiceImpl", Some("OrderServiceImpl.java"))];
                let s = Stop { no: 1, breakpoints: vec![], thread: "main".into(), frames };
                w.on_debug(Event::Stopped(s), window, cx);
                let d = w.debug.as_ref().unwrap();
                assert_eq!(d.frame, 1, "라이브러리보다 프로젝트 코드를 먼저 보여준다");
                let h = d.here.as_ref().unwrap();
                assert_eq!((h.path.as_str(), h.line, h.sure), (SERVICE, 20, true));
                assert_eq!(w.settings.layout, Layout::Split, "멈춘 줄이 보여야 한다");
                // 지난 멈춤에 대한 늦은 답은 버린다.
                w.on_debug(Event::Locals { stop: 0, frame: 1, vars: vec![] }, window, cx);
                assert!(w.debug.as_ref().unwrap().vars.is_none());
                w.on_debug(Event::Resumed, window, cx);
                assert!(w.debug.as_ref().unwrap().here.is_none());
                w.on_debug(Event::Disconnected, window, cx);
                assert!(w.debug.is_none(), "붙은 JVM이 끝나면 디버깅도 끝난다");
            })
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn settings_of_an_ide_are_applied_only_when_chosen(cx: &mut TestAppContext) {
        let dir = Copy::new("ide");
        let idea = dir.0.join(".idea");
        std::fs::create_dir_all(&idea).unwrap();
        std::fs::write(
            idea.join("encodings.xml"),
            r#"<project><component name="Encoding"><file url="PROJECT" charset="MS949"/></component></project>"#,
        )
        .unwrap();
        std::fs::write(
            idea.join("gradle.xml"),
            r#"<project><component name="GradleSettings"><option name="offlineMode" value="true"/></component></project>"#,
        )
        .unwrap();
        let (w, cx) = shop_in(&dir.0, true, cx);
        let root = w.read_with(cx, |w, _| w.root.clone().unwrap());
        cx.update(|window, cx| w.update(cx, |w, cx| w.look_for_ide(true, window, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                let Some(super::Sheet::Import(s)) = &mut w.sheet else { panic!("물어봐야 한다") };
                assert_eq!(s.offers.len(), 1);
                assert!(w.settings.ide.is_empty(), "고르기 전에는 바뀌지 않는다");
                s.off.extend([super::sheets::Part::Keys, super::sheets::Part::Java]);
                w.apply_import(window, cx);
            })
        });
        cx.run_until_parked();
        w.read_with(cx, |w, _| {
            let o = &w.settings.ide[&root];
            assert!(o.gradle.as_ref().unwrap().offline && o.encoding.as_deref() == Some("EUC-KR"), "{o:?}");
            assert!(w.settings.jdk.is_empty() && w.settings.keys.is_none(), "끈 것은 적용하지 않는다");
            assert_eq!(w.charset().map(|c| c.name()), Some("EUC-KR"));
            assert!(w.sheet.is_none() && w.hint.is_some());
        });
        // 한 번 답했으면 다시 묻지 않지만, 메뉴에서는 열 수 있다.
        for ask in [true, false] {
            cx.update(|window, cx| w.update(cx, |w, cx| w.look_for_ide(ask, window, cx)));
            cx.run_until_parked();
            assert_eq!(w.read_with(cx, |w, _| w.sheet.is_some()), !ask);
        }
    }

    #[gpui_kit::test]
    fn history_shows_commits_and_what_changed(cx: &mut TestAppContext) {
        let dir = Copy::new("history");
        let file = dir.0.join(SERVICE);
        let before = dir.read();
        std::fs::write(&file, before.replacen("class OrderServiceImpl", "/* 둘째 */ class OrderServiceImpl", 1))
            .unwrap();
        let mut c = std::process::Command::new("git");
        c.current_dir(&dir.0).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]);
        assert!(c.args(["commit", "-qam", "둘째 커밋"]).status().unwrap().success());
        let (w, cx) = shop_in(&dir.0, true, cx);
        cx.update(|window, cx| w.update(cx, |w, cx| w.set_tab(NavTab::History, window, cx)));
        cx.run_until_parked();
        let id = w.read_with(cx, |w, _| {
            assert_eq!(w.history.commits.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), ["둘째 커밋", "init"]);
            w.history.commits[0].id.clone()
        });
        w.update(cx, |w, cx| w.load_commit_files(&id, cx));
        cx.update(|window, cx| w.update(cx, |w, cx| assert!(w.open_history_row(&format!("commit:{id}"), window, cx))));
        cx.run_until_parked();
        w.read_with(cx, |w, cx| {
            assert_eq!(w.history.files[&id].iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), [SERVICE]);
            let p = w.patch.as_ref().unwrap();
            assert_eq!((p.files, p.error.as_ref()), (1, None));
            assert_eq!(p.state.as_ref().unwrap().read(cx).files()[0].path().as_ref(), SERVICE);
        });
        // 지금 코드와의 비교는 아직 추적하지 않는 새 파일까지 보여준다.
        std::fs::write(dir.0.join("새 파일.txt"), "1\n").unwrap();
        cx.update(|window, cx| w.update(cx, |w, cx| w.compare("HEAD".into(), None, vec![], window, cx)));
        cx.run_until_parked();
        assert_eq!(w.read_with(cx, |w, _| w.patch.as_ref().unwrap().files), 1);
        // 파일을 열면 비교는 닫히고, 줄마다의 마지막 커밋이 나온다.
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                let g = super::Goto { path: SERVICE.into(), line: 1, end_line: 1, removed: false };
                w.open_file(&g, window, cx);
            })
        });
        cx.run_until_parked();
        w.read_with(cx, |w, _| {
            assert!(w.patch.is_none());
            let line = dir.read().lines().position(|l| l.contains("둘째")).unwrap() as u32;
            let b = w.codes[w.active.unwrap()].blame.clone().unwrap();
            assert_eq!(
                (b.at(line).unwrap().subject.as_str(), b.at(0).unwrap().subject.as_str()),
                ("둘째 커밋", "init")
            );
        });
    }

    #[gpui_kit::test]
    fn documents_and_pictures_open_as_previews(cx: &mut TestAppContext) {
        use super::preview::{Preview, Shown};
        use crate::settings::View;
        let dir = Copy::new("preview");
        let write = |name: &str, b: &[u8]| std::fs::write(dir.0.join(name), b).unwrap();
        let svg = |w: u32| format!("<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='10'/>");
        std::fs::create_dir(dir.0.join("docs")).unwrap();
        write("README.md", b"# Shop\n\n[more](docs/a.md#part) [code](src/main/resources/application.yml#L2)\n\n![](docs/a.svg) ![](https://a.b/c.png)\n");
        write("docs/a.md", b"# A\n\n## Part\n");
        write("docs/a.svg", svg(30).as_bytes());
        write("docs/data.bin", &[0, 159, 146, 150, 0, 0]);
        // 한 점짜리 BMP
        let mut bmp = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
        bmp.resize(58, 0);
        write("docs/dot.bmp", &bmp);

        let (w, cx) = shop_in(&dir.0, true, cx);
        let go = |cx: &mut VisualTestContext, path: &str, line: u32| {
            let g = super::Goto { path: path.into(), line, end_line: line, removed: false };
            cx.update(|window, cx| w.update(cx, |w, cx| w.open_file(&g, window, cx)));
            cx.run_until_parked();
        };
        let shown = |cx: &mut VisualTestContext| {
            w.read_with(cx, |w, _| {
                let code = w.active.map(|a| (w.codes[a].path.clone(), w.codes[a].view));
                (code, w.viewer.as_ref().map(|v| v.path.clone()))
            })
        };
        let readme = || Some("README.md".to_string());
        let listed = w.read_with(cx, |w, _| w.model.as_ref().unwrap().project.others.clone());
        assert_eq!(listed, ["README.md", "docs/a.md", "docs/a.svg", "docs/data.bin", "docs/dot.bmp"]);

        go(cx, "README.md", 1);
        assert_eq!(shown(cx), (readme().map(|p| (p, View::Preview)), None));
        // 문서 안의 그림은 프로젝트의 것만 읽는다.
        let inline = w.read_with(cx, |w, _| match &w.codes[w.active.unwrap()].preview {
            Some(Preview::Markdown { images, .. }) => {
                let all = images.lock().unwrap();
                ["docs/a.svg", "https://a.b/c.png"].map(|u| all[u].image.as_ref().map(|i| i.is_some()))
            }
            _ => panic!("미리보기가 있어야 한다"),
        });
        assert_eq!(inline, [Some(true), Some(false)]);
        // 줄을 찾아왔으면 코드로 연다. 고른 보기는 그대로 남는다.
        go(cx, "README.md", 3);
        assert_eq!(shown(cx).0, readme().map(|p| (p, View::Code)));
        assert_eq!(w.read_with(cx, |w, _| w.settings.view), View::Preview);

        let follow = |cx: &mut VisualTestContext, url: &str| {
            cx.update(|window, cx| w.update(cx, |w, cx| w.follow_link("README.md", url, window, cx)));
            cx.run_until_parked();
        };
        follow(cx, "docs/a.md#part");
        assert_eq!(shown(cx).0, Some(("docs/a.md".into(), View::Preview)));
        follow(cx, "src/main/resources/application.yml#L2");
        assert_eq!(shown(cx).0, Some(("src/main/resources/application.yml".into(), View::Code)));
        follow(cx, "../outside.md");
        assert_eq!(shown(cx).0, Some(("src/main/resources/application.yml".into(), View::Code)));

        // 글이 아닌 파일은 편집기 대신 뷰어로 연다.
        go(cx, "docs/data.bin", 1);
        assert_eq!(shown(cx), (None, Some("docs/data.bin".into())));
        assert!(w.read_with(cx, |w, _| w.viewer.as_ref().unwrap().picture.is_none() && w.notice.is_none()));
        go(cx, "docs/dot.bmp", 1);
        let size = |s: &Shown| match s {
            Shown::Ready(d) => Some(d.size),
            _ => None,
        };
        let seen = w.read_with(cx, |w, _| size(&w.viewer.as_ref().unwrap().picture.as_ref().unwrap().shown));
        assert_eq!(seen, Some((1, 1)));

        // SVG는 고치는 대로 다시 그리고, 깨진 동안에는 마지막 그림을 둔다.
        go(cx, "docs/a.svg", 1);
        assert_eq!(shown(cx), (Some(("docs/a.svg".into(), View::Preview)), None));
        let drawn = |cx: &mut VisualTestContext| {
            w.read_with(cx, |w, _| match &w.codes[w.active.unwrap()].preview {
                Some(Preview::Svg(p)) => size(&p.shown),
                _ => None,
            })
        };
        assert_eq!(drawn(cx), Some((30, 10)));
        for (text, want) in [(svg(50), (50, 10)), ("<svg".into(), (50, 10)), (svg(20), (20, 10))] {
            put(&w, &text, cx);
            cx.executor().advance_clock(std::time::Duration::from_millis(300));
            cx.run_until_parked();
            assert_eq!(drawn(cx), Some(want));
        }
    }

    #[gpui_kit::test]
    fn commit_panel_keeps_choices_while_files_change(cx: &mut TestAppContext) {
        let dir = Copy::new("commit");
        std::fs::write(dir.0.join("a.txt"), "1").unwrap();
        std::fs::write(dir.0.join("b.txt"), "1").unwrap();
        let (w, cx) = shop_in(&dir.0, true, cx);
        let files = |w: &Workspace| match &w.sheet {
            Some(super::Sheet::Commit(s)) => s.files.iter().map(|f| (f.0.clone(), f.2)).collect::<Vec<_>>(),
            _ => vec![],
        };
        cx.update(|window, cx| w.update(cx, |w, cx| w.open_commit_sheet(window, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                let Some(super::Sheet::Commit(s)) = &mut w.sheet else { panic!() };
                s.files[1].2 = false;
                // 설명이 없으면 커밋하지 않는다.
                w.commit(false, window, cx);
                assert!(w.sheet.is_some() && w.git_jobs.is_empty());
            })
        });
        std::fs::write(dir.0.join("c.txt"), "1").unwrap();
        w.update(cx, |w, cx| w.follow_commit_files(cx));
        cx.run_until_parked();
        let now = w.read_with(cx, |w, _| files(w));
        assert_eq!(now, [("a.txt".to_string(), true), ("b.txt".into(), false), ("c.txt".into(), true)]);
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                w.toggle_amend(window, cx);
                let Some(super::Sheet::Commit(s)) = &w.sheet else { panic!() };
                assert_eq!(s.message.read(cx).value().as_ref(), "init");
                w.toggle_amend(window, cx);
                let Some(super::Sheet::Commit(s)) = &w.sheet else { panic!() };
                assert_eq!(s.message.read(cx).value().as_ref(), "");
            })
        });
    }

    #[gpui_kit::test]
    fn server_settings_open_when_no_tomcat_is_known_and_keep_only_changes(cx: &mut TestAppContext) {
        use beanlens_core::run::server::{App as Web, Server};
        use beanlens_core::run::{Origin, RunConfig, RunConfigs, RunKind};
        let (w, cx) = shop(cx);
        let root = w.read_with(cx, |w, _| w.root.clone().unwrap());
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                let mut m = crate::model::load(&root, "HEAD", None, Default::default()).unwrap();
                let app =
                    Web { name: "web".into(), path: "/shop".into(), module: Some("".into()), ..Default::default() };
                let kind = RunKind::Server(Server {
                    port: Some(8080),
                    vm: vec!["-Da=b c".into()],
                    apps: vec![app],
                    ..Default::default()
                });
                let c = RunConfig {
                    name: "T".into(),
                    origin: Origin::IntelliJ,
                    kind,
                    env: vec![],
                    cwd: None,
                    notes: vec![],
                };
                m.configs = RunConfigs { configs: vec![c], selected: None };
                w.model = Some(std::sync::Arc::new(m));
                w.open_server("T".into(), None, window, cx);
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                let Some(super::Sheet::Server(s)) = &w.sheet else { panic!("창이 떠야 한다") };
                assert_eq!(s.vm.read(cx).value().as_ref(), "\"-Da=b c\"");
                let (port, path) = (s.port.clone(), s.apps[0].path.clone());
                assert_eq!(path.read(cx).value().as_ref(), "/shop");
                port.update(cx, |p, cx| p.set_value("80a", window, cx));
                w.save_server(false, window, cx);
                assert!(w.sheet.is_some() && w.settings.servers.is_empty(), "틀린 포트는 저장하지 않는다");
                port.update(cx, |p, cx| p.set_value("9090", window, cx));
                w.save_server(false, window, cx);
                assert!(w.sheet.is_none());
                let s = &w.settings.servers[&root]["T"];
                assert_eq!((s.port, s.paths.len(), s.vm.as_ref()), (Some(9090), 0, None), "바꾼 것만 남긴다");
            })
        });
    }

    #[gpui_kit::test]
    fn environment_variables_are_edited_in_a_grid(cx: &mut TestAppContext) {
        use beanlens_core::run::server::{Saved, Server};
        use beanlens_core::run::{Origin, RunConfig, RunConfigs, RunKind};
        let (w, cx) = shop(cx);
        let root = w.read_with(cx, |w, _| w.root.clone().unwrap());
        let pairs = |v: &[(&str, &str)]| v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                let mut m = crate::model::load(&root, "HEAD", None, Default::default()).unwrap();
                let c = RunConfig {
                    name: "T".into(),
                    origin: Origin::IntelliJ,
                    kind: RunKind::Server(Server::default()),
                    env: pairs(&[("DB_PASSWORD", "secret")]),
                    cwd: None,
                    notes: vec![],
                };
                m.configs = RunConfigs { configs: vec![c], selected: None };
                w.model = Some(std::sync::Arc::new(m));
                // 예전 버전이 한 줄로 저장한 것
                let old = Saved { env: Some("A=1".into()), ..Default::default() };
                w.settings.servers.entry(root.clone()).or_default().insert("T".into(), old);
                w.open_server("T".into(), None, window, cx);
            })
        });
        cx.run_until_parked();
        let rows = |w: &Workspace, cx: &gpui_kit::App| {
            let Some(super::Sheet::Server(s)) = &w.sheet else { panic!("창이 떠야 한다") };
            let g = s.grid.as_ref().expect("표가 떠야 한다");
            g.rows
                .iter()
                .map(|r| (r.name.read(cx).value().to_string(), r.value.read(cx).value().to_string()))
                .collect::<Vec<_>>()
        };
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                w.open_env_grid(window, cx);
                assert_eq!(rows(w, cx), pairs(&[("DB_PASSWORD", ""), ("A", "1")]), "IDE의 값은 가린다");
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("A=2\nB=x;y\\".into()));
                w.paste_env(window, cx);
                assert_eq!(rows(w, cx), pairs(&[("DB_PASSWORD", ""), ("A", "2"), ("B", "x;y\\")]));
                // 창을 닫으면 표만 닫히고 고친 것은 버린다.
                w.close_sheet(window, cx);
                w.open_env_grid(window, cx);
                assert_eq!(rows(w, cx), pairs(&[("DB_PASSWORD", ""), ("A", "1")]));

                w.add_env_row(window, cx);
                let Some(super::Sheet::Server(s)) = &w.sheet else { panic!() };
                let g = s.grid.as_ref().unwrap();
                let (name, value) = (g.rows[2].name.clone(), g.rows[2].value.clone());
                value.update(cx, |i, cx| i.set_value("x;y\\", window, cx));
                w.apply_env_grid(window, cx);
                assert!(rows(w, cx).len() == 3, "이름 없는 값은 담지 않고 표를 둔다");
                name.update(cx, |i, cx| i.set_value("A", window, cx));
                w.apply_env_grid(window, cx);
                assert!(rows(w, cx).len() == 3, "겹치는 이름");
                name.update(cx, |i, cx| i.set_value("B", window, cx));
                w.apply_env_grid(window, cx);
                w.save_server(false, window, cx);
                let s = &w.settings.servers[&root]["T"];
                assert_eq!((s.env.as_ref(), s.vars.clone()), (None, pairs(&[("A", "1"), ("B", "x;y\\")])));
            })
        });
    }

    #[gpui_kit::test]
    fn unsupported_configurations_say_why(cx: &mut TestAppContext) {
        use beanlens_core::run::{Origin, RunConfig, RunConfigs, RunKind};
        let (w, cx) = shop(cx);
        cx.update(|window, cx| {
            w.update(cx, |w, cx| {
                let mut m = crate::model::load(&w.root.clone().unwrap(), "HEAD", None, Default::default()).unwrap();
                let kind = RunKind::Unsupported("Tomcat".into());
                let c = RunConfig {
                    name: "T".into(),
                    origin: Origin::IntelliJ,
                    kind,
                    env: vec![],
                    cwd: None,
                    notes: vec![],
                };
                m.configs = RunConfigs { configs: vec![c], selected: None };
                w.model = Some(std::sync::Arc::new(m));
                w.run_selected(true, window, cx);
                assert!(w.notice.as_ref().is_some_and(|n| n.contains("Tomcat")), "{:?}", w.notice);
                assert!(w.debug.is_none() && w.jobs.is_empty());
            })
        });
    }
}
