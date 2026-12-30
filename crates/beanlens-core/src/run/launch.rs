//! 실행 구성을 실제로 실행할 명령으로 푼다.

use super::intellij::MODULE;
use super::server::{self, Server, Tomcat, Update};
use super::{MainClass, RunConfig, RunKind, RunNote, TestSelect, locate, mask};
use crate::project::{FileData, Project, module_of};
use crate::text::Lang;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const SCRIPT: &str = include_str!("run.gradle");
/// 인자 안에는 나올 수 없는 구분자. 스크립트와 약속한 값이다.
const SEP: &str = "\u{1}";

/// 이 단계를 맡는 빌드 도구
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    None,
    Gradle,
    Maven,
    /// 톰캣
    Server,
}

/// `from`의 글에서 빌드가 끝나야 알 수 있는 자리를 채워 `to`에 적는다. 그 단계를 실행하기 바로 전에 한다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fill {
    pub from: PathBuf,
    pub to: PathBuf,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// `token`을 `target`에 만들어진 war로 바꾼다. `folder`면 옆에 펼쳐 둔 폴더를 먼저 고른다
    Built { token: String, target: PathBuf, folder: bool },
    /// `token`을 `list`에서 `W`로 시작하는 줄의 자리로 바꾼다
    Named { token: String, list: PathBuf },
    /// `token`을 `list`의 폴더와 jar를 붙이는 요소들로 바꾼다. `own` 안의 jar는 `copies`에 복사해서 붙인다
    Mounted { token: String, list: PathBuf, classes: Vec<PathBuf>, own: PathBuf, copies: PathBuf },
}

/// 프로그램 하나를 실행하는 단계. 셸을 거치지 않으므로 인자에 특수 문자가 있어도 안전하다.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Step {
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    /// `CLASSPATH`로 넘길 폴더
    pub classpath: Vec<PathBuf>,
    /// 앞 단계가 클래스패스를 적어 둘 파일
    pub classpath_files: Vec<PathBuf>,
    /// 실행 구성이 자바를 직접 정했다. 다른 것으로 바꾸지 않는다
    pub fixed_java: bool,
    pub tool: Tool,
    pub fill: Vec<Fill>,
}

/// 앞에서부터 차례로 실행한다. 하나라도 실패하면 멈춘다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub steps: Vec<Step>,
    /// 사용자에게 보여줄 설명. 비밀 값은 가려져 있다
    pub about: Vec<String>,
    /// 서버가 뜨면 브라우저로 열 주소
    pub browse: Option<String>,
    /// 떠 있는 서버를 고친 것으로 바꿀 때 하는 일
    pub live: Option<Live>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    /// 업데이트를 누르면 할 것
    pub update: Update,
    /// 창을 벗어날 때 할 것
    pub leave: Update,
    /// 서버가 다 떴는지 물어볼 주소
    pub address: Option<String>,
    /// 화면과 설정 파일만 다시 만든다
    pub resources: Vec<Step>,
    /// 클래스까지 다시 만든다
    pub classes: Vec<Step>,
    /// 다시 올릴 것을 만든다. 끝나면 `fill`을 다시 적는다
    pub redeploy: Vec<Step>,
    /// 다시 적으면 톰캣이 애플리케이션을 다시 올린다
    pub fill: Vec<Fill>,
    /// 컴파일한 클래스가 놓이는 폴더. 참이면 톰캣이 그 폴더를 그대로 읽는다
    pub watch: Vec<(PathBuf, bool)>,
    /// war로 올린 것이 있어 다시 올려야만 바뀐다
    pub packed: bool,
}

impl Launch {
    /// 실행할 때의 단계에 한 것을 나중에 고칠 때의 단계에도 한다.
    pub fn each_list<E>(&mut self, mut f: impl FnMut(&mut Launch) -> Result<(), E>) -> Result<(), E> {
        f(self)?;
        let Some(live) = &mut self.live else { return Ok(()) };
        for steps in [&mut live.resources, &mut live.classes, &mut live.redeploy] {
            let mut one = Launch { steps: std::mem::take(steps), about: vec![], browse: None, live: None };
            f(&mut one)?;
            *steps = one.steps;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    MainNotFound(String),
    TestNotFound(String),
    NoBuildFile,
    Unsupported(String),
    /// 명령이 아니라 연결이다
    IsAttach,
    /// 톰캣을 찾지 못했다. IDE에 등록된 이름이 있으면 담는다
    NoServer(Option<String>),
    /// 이 폴더에 쓸 수 있는 `server.xml`이 없다
    BadServer(PathBuf),
    /// 이 이름의 웹 애플리케이션이 프로젝트에 없다
    AppNotFound(String),
    /// 이 Maven 명령에는 디버거를 붙일 곳이 없다
    CannotDebug,
    /// 이 컴퓨터에서 JDK를 하나도 찾지 못했다
    NoJdk {
        least: u32,
        /// `JAVA_HOME`이 가리키는, 없는 폴더
        broken: Option<PathBuf>,
    },
    Io(String),
}

pub(super) struct Build {
    pub gradle: bool,
    pub root: PathBuf,
    pub module: PathBuf,
}

impl Build {
    /// 모듈 폴더에서 위로 올라가며 빌드 파일을 찾는다.
    pub fn of(dir: &Path) -> Option<Self> {
        let has = |d: &Path, n: &[&str]| n.iter().any(|n| d.join(n).is_file());
        let gradle = ["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"];
        let module = dir.ancestors().find(|d| has(d, &gradle) || has(d, &["pom.xml"]))?.to_path_buf();
        // 둘 다 있으면 래퍼가 있는 쪽, 그것도 같으면 Gradle을 쓴다.
        let (g, m) = (has(&module, &gradle), has(&module, &["pom.xml"]));
        let use_gradle = g && !(m && has(&module, &["mvnw"]) && !has(&module, &["gradlew"]));
        let root = if use_gradle {
            let settings = module.ancestors().find(|d| has(d, &gradle[2..]));
            settings.unwrap_or(&module).to_path_buf()
        } else {
            module.ancestors().take_while(|d| has(d, &["pom.xml"])).last().unwrap_or(&module).to_path_buf()
        };
        Some(Self { gradle: use_gradle, root, module })
    }

    pub fn has_wrapper(&self) -> bool {
        let (unix, win) = if self.gradle { ("gradlew", "gradlew.bat") } else { ("mvnw", "mvnw.cmd") };
        self.root.join(if cfg!(windows) { win } else { unix }).is_file()
    }

    /// 래퍼가 있으면 래퍼, 없으면 설치된 프로그램
    fn program(&self) -> Vec<String> {
        let (unix, win, installed) =
            if self.gradle { ("gradlew", "gradlew.bat", "gradle") } else { ("mvnw", "mvnw.cmd", "mvn") };
        let w = self.root.join(if cfg!(windows) { win } else { unix });
        if !w.is_file() {
            return vec![installed.into()];
        }
        let w = w.to_string_lossy().into_owned();
        // 실행 권한이 빠진 채로 커밋된 래퍼가 많다.
        if cfg!(windows) || executable(Path::new(&w)) { vec![w] } else { vec!["sh".into(), w] }
    }
}

#[cfg(unix)]
fn executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata().is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(_: &Path) -> bool {
    true
}

/// JVM이 우리에게 접속해 온다. 디버그 포트를 열어 두지 않는다.
fn agent(port: u16) -> String {
    format!("-agentlib:jdwp=transport=dt_socket,server=n,suspend=y,address=127.0.0.1:{port}")
}

/// 작업 폴더. 없는 폴더에서는 아무것도 뜨지 않는데, Windows의 Gradle은 "java.exe를 시작하지 못했다"고만 한다.
/// 다른 컴퓨터의 자리나 지운 폴더가 적혀 있으면 `instead`에서 실행하고 그 사실을 알린다.
fn workdir(asked: Option<PathBuf>, instead: &Path, l: Lang, about: &mut Vec<String>) -> PathBuf {
    let name = l.pick("작업 폴더", "working folder");
    match asked {
        Some(d) if d.is_dir() => {
            if d != instead {
                about.push(format!("{name}: {}", d.display()));
            }
            d
        }
        Some(d) => {
            let why =
                l.pick("설정에 적힌 폴더가 없어 여기서 실행합니다", "running here, the configured one is missing");
            about.push(format!("{name}: {}  ({why}: {})", instead.display(), d.display()));
            instead.into()
        }
        None => instead.into(),
    }
}

/// `debug`가 있으면 그 포트로 접속해 오게 한다. `work`는 스크립트와 중간 파일을 둘 폴더.
pub fn plan(c: &RunConfig, p: &Project, debug: Option<u16>, work: &Path, l: Lang) -> Result<Launch, PlanError> {
    let mut about = vec![];
    let (mut browse, mut live) = (None, None);
    let c = &filled(c, p);
    let steps = match &c.kind {
        RunKind::Main(m) => main_class(c, m, p, debug, work, l, &mut about)?,
        RunKind::Gradle { tasks } => {
            let dir = workdir(c.cwd.clone(), &p.root, l, &mut about);
            let b = Build { gradle: true, root: gradle_root(&dir), module: dir.clone() };
            let mut argv = b.program();
            let mut env = c.env.clone();
            own_daemon(&mut argv, tasks);
            if let Some(port) = debug {
                argv.extend(["--init-script".into(), script(work)?]);
                env.push(("BEANLENS_DEBUG".into(), agent(port)));
            }
            argv.extend(tasks.iter().cloned());
            vec![Step { argv, cwd: dir, env, tool: Tool::Gradle, ..Default::default() }]
        }
        RunKind::Maven { goals } => {
            let dir = workdir(c.cwd.clone(), &p.root, l, &mut about);
            let b = Build { gradle: false, root: wrapper_dir(&dir, "mvnw"), module: dir.clone() };
            let mut argv = b.program();
            argv.extend(goals.iter().cloned());
            if let Some(port) = debug {
                argv.push(maven_debug(goals, port)?);
            }
            vec![Step { argv, cwd: dir, env: c.env.clone(), tool: Tool::Maven, ..Default::default() }]
        }
        RunKind::Server(s) => {
            let (steps, open, again) = web(c, s, p, debug, work, l, &mut about)?;
            (browse, live) = (open, Some(again));
            steps
        }
        RunKind::Test { select, vm } => tests(c, select, vm, p, debug, work)?,
        RunKind::Attach { .. } => return Err(PlanError::IsAttach),
        RunKind::Unsupported(n) => return Err(PlanError::Unsupported(n.clone())),
    };
    if !c.env.is_empty() {
        let names: Vec<_> = c.env.iter().map(|(k, _)| k.as_str()).collect();
        about.push(format!("{}: {}", l.pick("환경 변수", "environment"), names.join(", ")));
    }
    about.extend(c.notes.iter().map(|n| note(l, n)));
    Ok(Launch { steps, about, browse, live })
}

/// 모듈의 폴더로 적힌 자리를 채운다. 어느 칸에 적혀 있어도 풀리게 한다.
fn filled(c: &RunConfig, p: &Project) -> RunConfig {
    let class = match &c.kind {
        RunKind::Main(m) => Some(m.class.as_str()),
        RunKind::Test { select: TestSelect::Class(v), .. } => v.first().map(String::as_str),
        RunKind::Test { select: TestSelect::Method { class, .. }, .. } => Some(class.as_str()),
        _ => None,
    };
    let web = match &c.kind {
        RunKind::Server(s) => s.apps.iter().find_map(|a| a.module.clone()),
        _ => None,
    };
    let own = class.and_then(|k| locate(p, k)).map(|f| f.module.to_string()).or(web);
    let dir = match own {
        Some(m) => Build::of(&p.dir_of(&m)).map(|b| b.module).unwrap_or_else(|| p.dir_of(&m)),
        None => c.cwd.clone().filter(|d| d.is_dir()).unwrap_or_else(|| p.root.clone()),
    };
    let dir = dir.to_string_lossy();
    let put = |s: &mut String| {
        if s.contains(MODULE) {
            *s = s.replace(MODULE, &dir);
        }
    };
    let mut c = c.clone();
    c.env.iter_mut().for_each(|(_, v)| put(v));
    c.cwd = c.cwd.map(|d| PathBuf::from(d.to_string_lossy().replace(MODULE, &dir)));
    match &mut c.kind {
        RunKind::Main(m) => m.vm.iter_mut().chain(&mut m.args).for_each(put),
        RunKind::Gradle { tasks: v } | RunKind::Maven { goals: v } | RunKind::Test { vm: v, .. } => {
            v.iter_mut().for_each(put)
        }
        RunKind::Server(s) => s.vm.iter_mut().for_each(put),
        RunKind::Attach { .. } | RunKind::Unsupported(_) => {}
    }
    c
}

pub fn note(l: Lang, n: &RunNote) -> String {
    match n {
        RunNote::UnknownVariable(v) => {
            format!("{}: {v}", l.pick("값을 알 수 없는 변수가 있습니다", "Unknown variable"))
        }
        RunNote::NamedJdk(j) => {
            format!(
                "{}: {j}",
                l.pick(
                    "IDE에 등록된 JDK라 지금 환경의 JDK를 씁니다",
                    "IDE-registered JDK, using the current one instead"
                )
            )
        }
        RunNote::BuildToolVmOptions => l
            .pick(
                "빌드 도구 자신의 VM 옵션은 옮기지 않았습니다",
                "VM options of the build tool itself were not carried over",
            )
            .into(),
        RunNote::BeforeLaunch(what) => format!(
            "{}: {what}",
            l.pick("실행 전에 하도록 적힌 일은 하지 않았습니다", "This 'before launch' task was not run")
        ),
        RunNote::NotApplied(what) => {
            format!("{}: {what}", l.pick("읽지 못해 적용하지 않은 설정", "This setting could not be applied"))
        }
    }
}

pub fn error(l: Lang, e: &PlanError) -> String {
    match e {
        PlanError::MainNotFound(c) => {
            format!(
                "{}: {c}",
                l.pick("이 프로젝트의 소스에서 main 클래스를 찾지 못했습니다", "Main class not found in this project")
            )
        }
        PlanError::TestNotFound(c) => {
            format!("{}: {c}", l.pick("이 프로젝트에서 테스트를 찾지 못했습니다", "Test not found in this project"))
        }
        PlanError::NoBuildFile => {
            l.pick("Gradle이나 Maven 빌드 파일이 없습니다", "No Gradle or Maven build file").into()
        }
        PlanError::Unsupported(n) => format!(
            "{}: {n}",
            l.pick(
                "아직 옮길 수 없는 실행 구성입니다. 떠 있는 JVM에는 디버거를 연결할 수 있습니다",
                "This kind of configuration is not supported yet. You can still attach the debugger to a running JVM"
            )
        ),
        PlanError::IsAttach => {
            l.pick("실행하지 않고 연결만 하는 구성입니다", "This configuration only attaches").into()
        }
        PlanError::NoServer(name) => {
            let what = l.pick(
                "톰캣을 찾지 못했습니다. 톰캣 설정에서 설치한 폴더를 고르세요",
                "Tomcat was not found. Pick its folder in the Tomcat settings",
            );
            name.as_ref().map(|n| format!("{what} ({n})")).unwrap_or_else(|| what.into())
        }
        PlanError::BadServer(d) => {
            let what = l.pick(
                "톰캣의 설정(server.xml)을 쓸 수 없습니다",
                "The Tomcat configuration (server.xml) is not usable",
            );
            format!("{what}: {}", d.display())
        }
        PlanError::AppNotFound(n) => {
            let what = l.pick(
                "톰캣에 올릴 웹 애플리케이션을 이 프로젝트에서 찾지 못했습니다. war로 묶는 Gradle이나 Maven 모듈이어야 합니다",
                "The web application was not found in this project. It must be a Gradle or Maven module packaged as a war",
            );
            format!("{what}: {n}")
        }
        PlanError::CannotDebug => l
            .pick(
                "이 Maven 명령에는 디버거를 붙일 수 없습니다. spring-boot:run이나 test가 들어 있어야 합니다",
                "Cannot debug this Maven command. It needs spring-boot:run or test",
            )
            .into(),
        PlanError::NoJdk { least, broken } => {
            let mut s = match l {
                Lang::Ko => format!(
                    "이 컴퓨터에서 JDK를 찾지 못했습니다. JDK {least} 이상이 필요합니다. 설치했다면 실행 구성 메뉴의 JDK에서 폴더를 고르세요"
                ),
                Lang::En => format!(
                    "No JDK was found on this computer. JDK {least} or later is needed. If you have one, pick its folder under JDK in the run configuration menu"
                ),
            };
            if let Some(b) = broken {
                s.push_str(&match l {
                    Lang::Ko => format!(". JAVA_HOME은 없는 폴더를 가리킵니다: {}", b.display()),
                    Lang::En => format!(". JAVA_HOME points to a folder that has no JDK: {}", b.display()),
                });
            }
            s
        }
        PlanError::Io(e) => format!("{}: {e}", l.pick("실행을 준비하지 못했습니다", "Could not prepare the run")),
    }
}

fn gradle_root(dir: &Path) -> PathBuf {
    let has = |d: &Path| d.join("settings.gradle").is_file() || d.join("settings.gradle.kts").is_file();
    dir.ancestors().find(|d| has(d)).map(Path::to_path_buf).unwrap_or_else(|| wrapper_dir(dir, "gradlew"))
}

/// 다른 작업의 데몬을 물려받지 않게 한다. 에이전트가 남긴 데몬에서 애플리케이션이 뜨면, 에이전트가 끝나
/// 정리될 때 애플리케이션까지 꺼진다. 데몬은 어차피 작업이 끝날 때 정리하므로 느려지지 않는다.
fn own_daemon(argv: &mut Vec<String>, tasks: &[String]) {
    if !tasks.iter().any(|t| t == "--daemon" || t == "--no-daemon") {
        argv.push("--no-daemon".into());
    }
}

fn wrapper_dir(dir: &Path, name: &str) -> PathBuf {
    dir.ancestors().find(|d| d.join(name).is_file()).unwrap_or(dir).to_path_buf()
}

pub(super) fn script(work: &Path) -> Result<String, PlanError> {
    let io = |e: std::io::Error| PlanError::Io(e.to_string());
    std::fs::create_dir_all(work).map_err(io)?;
    let f = work.join("run.gradle");
    if std::fs::read_to_string(&f).ok().as_deref() != Some(SCRIPT) {
        std::fs::write(&f, SCRIPT).map_err(io)?;
    }
    Ok(f.to_string_lossy().into_owned())
}

/// 실행마다 다른 이름을 쓴다. 앞선 실행이 남긴 클래스패스를 쓰지 않게 한다. 길면 같은 이름의 `.jar`가 생긴다.
fn classpath_file(work: &Path) -> Result<PathBuf, PlanError> {
    static N: AtomicU32 = AtomicU32::new(0);
    std::fs::create_dir_all(work).map_err(|e| PlanError::Io(e.to_string()))?;
    let f = work.join(format!("classpath-{}-{}.txt", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_file(&f);
    // 빌드가 실패하면 읽지 않은 파일이 남는다. 하루가 지난 것은 치운다.
    for old in [".txt", ".jar"].iter().flat_map(|x| super::files_in(work, x)) {
        let name = old.file_name().map(|n| n.to_string_lossy().starts_with("classpath-"));
        let age = old.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if name == Some(true) && age.is_some_and(|a| a.as_secs() > 24 * 3600) {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(f)
}

fn main_class(
    c: &RunConfig,
    m: &MainClass,
    p: &Project,
    debug: Option<u16>,
    work: &Path,
    l: Lang,
    about: &mut Vec<String>,
) -> Result<Vec<Step>, PlanError> {
    let found = locate(p, &m.class).ok_or_else(|| PlanError::MainNotFound(m.class.clone()))?;
    let b = Build::of(&p.root.join(found.module)).ok_or(PlanError::NoBuildFile)?;
    let mut vm = m.vm.clone();
    let args = &m.args;

    about.push(format!("{}: {}", l.pick("main 클래스", "main class"), m.class));
    let cwd = workdir(c.cwd.clone(), &b.module, l, about);
    for (name, v) in [(l.pick("VM 옵션", "VM options"), &vm), (l.pick("인자", "arguments"), args)] {
        if !v.is_empty() {
            about.push(format!("{name}: {}", v.iter().map(|a| mask(a)).collect::<Vec<_>>().join(" ")));
        }
    }

    let java = m.java_home.as_ref().map(|j| j.join("bin").join(if cfg!(windows) { "java.exe" } else { "java" }));
    let java = java.filter(|j| {
        let there = j.is_file();
        if !there {
            let why = l.pick(
                "실행 구성에 적힌 JDK가 없어 프로젝트의 JDK로 실행합니다",
                "The JDK in the configuration is missing, using the project's",
            );
            about.push(format!("{why}: {}", j.display()));
        }
        there
    });
    if b.gradle {
        // Gradle을 거치면 출력이 터미널로 보이지 않아 색이 꺼진다.
        if m.boot && !vm.iter().any(|v| v.starts_with("-Dspring.output.ansi.enabled")) {
            vm.push("-Dspring.output.ansi.enabled=always".into());
        }
        let mut argv = b.program();
        own_daemon(&mut argv, &[]);
        argv.extend(["--console=plain".into(), "--init-script".into(), script(work)?, "beanlensRun".into()]);
        let mut env = c.env.clone();
        let path = |p: &Path| p.to_string_lossy().into_owned();
        env.extend([
            ("BEANLENS_MAIN".to_string(), m.class.clone()),
            ("BEANLENS_MODULE".to_string(), path(&b.module)),
            ("BEANLENS_CWD".to_string(), path(&cwd)),
            ("BEANLENS_JVM".to_string(), vm.join(SEP)),
            ("BEANLENS_ARGS".to_string(), args.join(SEP)),
            ("BEANLENS_SOURCES".to_string(), if found.is_test { "test" } else { "main" }.to_string()),
        ]);
        env.extend(java.map(|j| ("BEANLENS_JAVA".to_string(), path(&j))));
        env.extend(debug.map(|d| ("BEANLENS_DEBUG".to_string(), agent(d))));
        return Ok(vec![Step { argv, cwd: b.root, env, tool: Tool::Gradle, ..Default::default() }]);
    }

    // Maven: 컴파일하고 클래스패스를 받은 다음 java로 실행한다.
    let pom = std::fs::read_to_string(b.module.join("pom.xml")).unwrap_or_default();
    let mut scopes = vec![if found.is_test { "test" } else { "runtime" }];
    if !found.is_test && needs_provided(&pom) {
        scopes.push("provided");
    }
    let mut steps = vec![];
    let mut files = vec![];
    for scope in scopes {
        let out = classpath_file(work)?;
        let mut argv = b.program();
        argv.extend(select_module(&b));
        argv.push(if found.is_test { "test-compile" } else { "compile" }.into());
        argv.push("dependency:build-classpath".into());
        argv.push(format!("-Dmdep.includeScope={scope}"));
        argv.push(format!("-Dmdep.outputFile={}", out.display()));
        steps.push(Step { argv, cwd: b.root.clone(), env: c.env.clone(), tool: Tool::Maven, ..Default::default() });
        files.push(out);
    }
    let fixed_java = java.is_some();
    let java = java.map(|j| j.to_string_lossy().into_owned()).unwrap_or_else(system_java);
    let mut argv = vec![java];
    argv.extend(debug.map(agent));
    argv.extend(vm);
    argv.push(m.class.clone());
    argv.extend(args.iter().cloned());
    let target = b.module.join("target");
    let mut classpath = vec![target.join("classes")];
    if found.is_test {
        classpath.insert(0, target.join("test-classes"));
    }
    let env = c.env.clone();
    steps.push(Step { argv, cwd, env, classpath, classpath_files: files, fixed_java, ..Default::default() });
    Ok(steps)
}

/// 클래스패스를 적어 두는 파일. 모듈의 `target`에 둔다
const LIST: &str = "beanlens-classpath.txt";

/// 한 번에 빌드하는 Maven 모듈들
struct MavenBuild {
    build: Build,
    modules: Vec<PathBuf>,
    /// war를 만들어야 하는 것이 있다
    package: bool,
    /// 클래스패스를 받아야 하는 것이 있다
    list: bool,
    optional: Vec<String>,
}

impl MavenBuild {
    fn new(b: &Build) -> Self {
        let build = Build { gradle: false, root: b.root.clone(), module: b.module.clone() };
        Self { build, modules: vec![], package: false, list: false, optional: vec![] }
    }

    /// 다시 빌드하는 것 없이 `goal`까지만 한다.
    fn only(&self, goal: &str, env: &[(String, String)]) -> Step {
        let mut one = Self::new(&self.build);
        one.modules = self.modules.clone();
        let mut s = one.step(env);
        if let Some(last) = s.argv.last_mut() {
            *last = goal.into();
        }
        s
    }

    fn step(&self, env: &[(String, String)]) -> Step {
        let b = &self.build;
        let mut argv = b.program();
        let names: Vec<String> = self
            .modules
            .iter()
            .filter_map(|m| m.strip_prefix(&b.root).ok())
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .collect();
        if names.iter().all(|n| !n.is_empty()) {
            argv.extend(["-pl".into(), names.join(","), "-am".into()]);
        }
        argv.push(if self.package { "package" } else { "compile" }.into());
        if self.list {
            argv.push("dependency:build-classpath".into());
            argv.push("-DincludeScope=runtime".into());
            // 상대 경로는 모듈마다 그 모듈의 폴더에서 센다.
            argv.push(format!("-Dmdep.outputFile=target/{LIST}"));
            if !self.optional.is_empty() {
                argv.push(format!("-DexcludeArtifactIds={}", self.optional.join(",")));
            }
        }
        if self.package {
            argv.push("-DskipTests".into());
        }
        Step { argv, cwd: b.root.clone(), env: env.to_vec(), tool: Tool::Maven, ..Default::default() }
    }
}

/// 셸 스크립트가 다시 읽을 한 줄로 만든다. `catalina`는 `JAVA_OPTS`를 셸에 한 번 더 맡긴다.
fn options(vm: &[String]) -> String {
    let one = |a: &String| {
        let plain = |c: char| c.is_alphanumeric() || "-_./:=,@%+\\~#".contains(c);
        match () {
            _ if cfg!(windows) && !a.contains(|c: char| c.is_whitespace() || "&|<>^();".contains(c)) => a.clone(),
            _ if cfg!(windows) => format!("\"{}\"", a.replace('"', "\\\"")),
            _ if a.chars().all(|c| plain(c) && c != '\\') => a.clone(),
            _ => format!("'{}'", a.replace('\'', "'\\''")),
        }
    };
    vm.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// 웹 애플리케이션을 만들고, 복사한 설정에 넣어 톰캣을 띄운다.
fn web(
    c: &RunConfig,
    s: &Server,
    p: &Project,
    debug: Option<u16>,
    work: &Path,
    l: Lang,
    about: &mut Vec<String>,
) -> Result<(Vec<Step>, Option<String>, Live), PlanError> {
    let io = |e: std::io::Error| PlanError::Io(e.to_string());
    let tomcat = s.home.as_deref().and_then(Tomcat::at).ok_or_else(|| PlanError::NoServer(s.named.clone()))?;
    let path = |p: &Path| p.to_string_lossy().into_owned();
    // 프로젝트와 구성마다 폴더를 따로 써서, 여럿을 함께 띄워도 섞이지 않는다.
    let key = {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        (&p.root, &c.name).hash(&mut h);
        format!("{:016x}", h.finish())
    };
    let base = work.join("tomcat").join(key);
    let conf = base.join("conf");
    if conf.is_dir() {
        std::fs::remove_dir_all(&conf).map_err(io)?;
    }
    for d in ["conf", "logs", "temp", "work", "webapps", "apps"] {
        std::fs::create_dir_all(base.join(d)).map_err(io)?;
    }
    let own = server::conf_of(&tomcat.home).ok_or_else(|| PlanError::BadServer(tomcat.home.join("conf")))?;
    server::copy_conf(&own, &conf).map_err(|e| PlanError::Io(format!("{}: {e}", own.display())))?;
    if let Some(d) = &s.conf {
        // Eclipse는 이 가운데 몇 개만 따로 둔다. 나머지는 설치 폴더의 것을 쓴다.
        server::copy_conf(d, &conf).map_err(|e| PlanError::Io(format!("{}: {e}", d.display())))?;
    }

    let file = conf.join("server.xml");
    let bad = || PlanError::BadServer(s.conf.clone().unwrap_or_else(|| own.clone()));
    let text = crate::project::read_lossy(&file).ok_or_else(bad)?;
    let paths: Vec<String> = s.apps.iter().map(|a| a.path.clone()).collect();
    let done = server::patch(&text, s.port, &paths).ok_or_else(bad)?;
    std::fs::write(&file, &done.xml).map_err(io)?;

    // 앞에 띄웠던 것이 남긴 것을 치운다. 아직 누가 잡고 있으면 둔다.
    let copies = base.join("apps").join("jars");
    let _ = std::fs::remove_dir_all(&copies);
    let templates = base.join("templates");
    std::fs::create_dir_all(&templates).map_err(io)?;
    let descriptors = conf.join(&done.engine).join(&done.host);

    let mut steps: Vec<Step> = vec![];
    if !s.tasks.is_empty() {
        steps.push(before_launch(c, s, p)?);
    }
    let mut fill = vec![];
    let mut reused = false;
    // 뿌리 폴더마다 한 번에 빌드한다.
    let mut maven: Vec<MavenBuild> = vec![];
    // 나중에 고칠 때 할 것. `again`은 건너뛴 것까지 모두 담는다.
    let mut again: Vec<MavenBuild> = vec![];
    let (mut gradle_again, mut gradle_resources) = (vec![], vec![]);
    let mut served: Vec<PathBuf> = vec![];
    for (i, a) in s.apps.iter().enumerate() {
        let mut module = None;
        let mut mounts = String::new();
        let mut parts = vec![];
        let token = format!("@beanlens-app-{i}@");
        let doc = if let Some(r) = &a.ready {
            if !r.exists() {
                return Err(PlanError::AppNotFound(path(r)));
            }
            path(r)
        } else {
            let b = a.module.as_ref().and_then(|m| server::build_of(p, m));
            let b = b.ok_or_else(|| PlanError::AppNotFound(a.name.clone()))?;
            module = Some(b.module.clone());
            if !a.packed {
                served.push(b.module.clone());
            }
            // war로 묶거나 복사하지 않고, 컴파일한 폴더와 jar를 톰캣에 그대로 붙인다. 그럴 수 없으면 까닭을 알린다.
            let why = match () {
                _ if a.packed => None,
                _ if tomcat.number().0 != 0 && tomcat.number().0 < 8 => Some("Tomcat 7"),
                _ if b.gradle => server::gradle_needs_war(&b.module, &b.root),
                _ => server::maven_needs_war(&b.module, &b.root),
            };
            if let Some(why) = why {
                let said = l.pick(
                    "war 전용 설정이 있어 war를 만든 뒤에 올립니다",
                    "Building the war first because of war-only settings",
                );
                about.push(format!("{}: {said} ({why})", a.name));
            }
            let open = !a.packed && why.is_none();
            // 웹 파일이 있는 폴더. 없으면 빈 폴더를 쓴다.
            let webapp = || -> Result<String, PlanError> {
                let d = a.source.clone().unwrap_or_else(|| b.module.join("src/main/webapp"));
                if d.is_dir() {
                    return Ok(path(&d));
                }
                let none = base.join("apps").join(format!("empty-{i}"));
                std::fs::create_dir_all(&none).map_err(io)?;
                Ok(path(&none))
            };
            let mounted = |list: PathBuf, classes: Vec<PathBuf>| Part::Mounted {
                token: format!("@beanlens-res-{i}@"),
                list,
                classes,
                own: b.root.clone(),
                copies: copies.clone(),
            };
            // 앞서 만든 것이 모두 있을 때만 빌드를 건너뛴다.
            let keep = s.skip_build;
            if b.gradle {
                let kind = if a.packed { "-war" } else { "" };
                let name = a.module.as_deref().unwrap_or("").replace(['/', '\\'], ".");
                let list = base.join("apps").join(format!("app-{name}{kind}.txt"));
                let out = base.join("apps").join(i.to_string());
                let there = if open || a.packed { list.is_file() } else { out.join("WEB-INF").is_dir() };
                let mut env = c.env.clone();
                env.push(("BEANLENS_MODULE".into(), path(&b.module)));
                let doc = if open {
                    env.push(("BEANLENS_LAYOUT".into(), path(&list)));
                    mounts = format!("@beanlens-res-{i}@");
                    parts.push(mounted(list.clone(), vec![]));
                    webapp()?
                } else if a.packed {
                    env.push(("BEANLENS_LAYOUT".into(), path(&list)));
                    env.push(("BEANLENS_PACKED".into(), "1".into()));
                    parts.push(Part::Named { token: token.clone(), list: list.clone() });
                    token
                } else {
                    env.push(("BEANLENS_WAR".into(), path(&out)));
                    path(&out)
                };
                let gradle = |task: &str, env: Vec<(String, String)>| -> Result<Step, PlanError> {
                    let mut argv = b.program();
                    own_daemon(&mut argv, &[]);
                    argv.extend(["--console=plain".into(), "--init-script".into(), script(work)?, task.into()]);
                    Ok(Step { argv, cwd: b.root.clone(), env, tool: Tool::Gradle, ..Default::default() })
                };
                let mut resources = c.env.clone();
                resources.push(("BEANLENS_MODULE".into(), path(&b.module)));
                resources.push(("BEANLENS_RESOURCES".into(), "1".into()));
                gradle_resources.push(gradle("beanlensResources", resources)?);
                let step = gradle(if open || a.packed { "beanlensLayout" } else { "beanlensWar" }, env)?;
                gradle_again.push(step.clone());
                if keep && there {
                    reused = true;
                } else {
                    let _ = std::fs::remove_file(&list);
                    steps.push(step);
                }
                doc
            } else {
                let target = b.module.join("target");
                let classes = target.join("classes");
                let there = if open {
                    target.join(LIST).is_file() && classes.is_dir()
                } else {
                    !super::files_in(&target, ".war").is_empty()
                };
                let doc = if open {
                    mounts = format!("@beanlens-res-{i}@");
                    parts.push(mounted(target.join(LIST), vec![classes]));
                    webapp()?
                } else {
                    // 만들어지는 파일의 이름은 pom을 다 풀어야 알 수 있다. 빌드한 뒤에 찾는다.
                    parts.push(Part::Built { token: token.clone(), target, folder: !a.packed });
                    token
                };
                let pom = std::fs::read_to_string(b.module.join("pom.xml")).unwrap_or_default();
                let add = |to: &mut Vec<MavenBuild>| {
                    let at = to.iter().position(|m| m.build.root == b.root).unwrap_or_else(|| {
                        to.push(MavenBuild::new(&b));
                        to.len() - 1
                    });
                    to[at].modules.push(b.module.clone());
                    if open {
                        to[at].list = true;
                        to[at].optional.extend(server::maven_optional(&pom));
                    } else {
                        to[at].package = true;
                    }
                };
                add(&mut again);
                if keep && there {
                    reused = true;
                } else {
                    add(&mut maven);
                }
                doc
            }
        };
        let text = server::context_xml(server::own_context(a, module.as_deref()).as_deref(), &doc, &mounts);
        let from = templates.join(format!("{i}.xml"));
        std::fs::write(&from, text).map_err(io)?;
        fill.push(Fill { from, to: descriptors.join(server::descriptor(&a.path)), parts });
    }
    steps.extend(maven.iter().map(|m| m.step(&c.env)));
    if reused {
        about.push(
            l.pick("빌드하지 않고 앞서 만든 것을 올립니다", "Not building, deploying what was built before").into(),
        );
    }

    about.push(format!("{}  {}", tomcat.label(), tomcat.home.display()));
    if let Some(d) = &s.conf {
        about.push(format!("{}: {}", l.pick("톰캣 설정", "Tomcat configuration"), d.display()));
    }
    let mut first = None;
    if let Some(port) = done.port {
        let all: Vec<_> = s.apps.iter().map(|a| format!("http://localhost:{port}{}/", a.path)).collect();
        about.push(format!("{}: {}", l.pick("주소", "address"), all.join("  ")));
        first = all.first().cloned();
    }
    let browse = s.url.clone().or_else(|| first.clone()).filter(|_| s.browse);
    let mut live = Live {
        update: s.update.unwrap_or(Update::Restart),
        leave: s.leave.unwrap_or(Update::Nothing),
        address: s.url.clone().or_else(|| first.clone()),
        resources: gradle_resources,
        classes: gradle_again.clone(),
        redeploy: gradle_again,
        fill: vec![],
        watch: outputs(p, &served),
        packed: s.apps.iter().any(|a| a.ready.is_none() && a.packed),
    };
    for m in &again {
        live.resources.push(m.only("process-resources", &c.env));
        live.classes.push(m.only("compile", &c.env));
        live.redeploy.push(m.step(&c.env));
    }
    let mut vm = s.vm.clone();
    if let Some(port) = s.jmx {
        vm.extend(jmx(port));
        about.push(format!("JMX: localhost:{port}"));
    }
    if !s.vm.is_empty() {
        let shown: Vec<_> = s.vm.iter().map(|a| mask(a)).collect();
        about.push(format!("{}: {}", l.pick("VM 옵션", "VM options"), shown.join(" ")));
    }
    if let Some(jakarta) = server::mismatch(p, s, &tomcat) {
        about.push(match (l, jakarta) {
            (Lang::Ko, true) => "이 애플리케이션은 jakarta.servlet을 써서 톰캣 10 이상이 필요합니다. 지금 톰캣에서는 404만 나올 수 있습니다".into(),
            (Lang::Ko, false) => "이 애플리케이션은 javax.servlet을 써서 톰캣 9 이하가 필요합니다. 지금 톰캣에서는 404만 나올 수 있습니다".into(),
            (Lang::En, true) => "This application uses jakarta.servlet and needs Tomcat 10 or later. Expect 404s on this one".into(),
            (Lang::En, false) => "This application uses javax.servlet and needs Tomcat 9 or earlier. Expect 404s on this one".into(),
        });
    }

    let mut env = c.env.clone();
    let value = |env: &[(String, String)], k: &str| {
        env.iter().rfind(|(n, _)| n == k).map(|(_, v)| v.clone()).or_else(|| std::env::var(k).ok())
    };
    env.extend([
        ("CATALINA_HOME".to_string(), path(&tomcat.home)),
        ("CATALINA_BASE".to_string(), path(&base)),
        ("CATALINA_TMPDIR".to_string(), path(&base.join("temp"))),
    ]);
    // 실행 구성에 적힌 JDK가 이 컴퓨터에 있을 때만 쓴다.
    let java_home = s.java_home.clone().filter(|j| {
        let there = super::jdk::Jdk::at(j).is_some();
        if !there {
            let why = l.pick(
                "실행 구성에 적힌 JDK가 없어 프로젝트의 JDK로 실행합니다",
                "The JDK in the configuration is missing, using the project's",
            );
            about.push(format!("{why}: {}", j.display()));
        }
        there
    });
    let fixed = java_home
        .as_deref()
        .map(path)
        .or_else(|| c.env.iter().rfind(|(k, _)| k == "JRE_HOME" || k == "JAVA_HOME").map(|(_, v)| v.clone()));
    if let Some(j) = &fixed {
        env.extend([("JAVA_HOME".to_string(), j.clone()), ("JRE_HOME".to_string(), j.clone())]);
    }
    let script = tomcat.home.join("bin").join(if cfg!(windows) { "catalina.bat" } else { "catalina.sh" });
    let mut classpath = vec![];
    let argv = if script.is_file() {
        // 설치 폴더의 `setenv`까지 그대로 적용되도록 톰캣의 스크립트로 띄운다.
        let opts: Vec<String> = value(&c.env, "JAVA_OPTS").into_iter().chain([options(&vm)]).collect();
        env.push(("JAVA_OPTS".into(), opts.join(" ").trim().to_string()));
        let mut argv = if cfg!(windows) || executable(&script) { vec![] } else { vec!["sh".to_string()] };
        argv.push(path(&script));
        if let Some(port) = debug {
            env.push(("JPDA_OPTS".into(), agent(port)));
            argv.push("jpda".into());
        }
        argv.push("run".into());
        argv
    } else {
        // Windows 설치 프로그램으로 깐 톰캣에는 스크립트가 없다.
        let bin = tomcat.home.join("bin");
        classpath = vec![bin.join("bootstrap.jar"), bin.join("tomcat-juli.jar")];
        let exe = if cfg!(windows) { "java.exe" } else { "java" };
        let java = fixed.as_ref().map(|j| path(&Path::new(j).join("bin").join(exe))).unwrap_or_else(system_java);
        let mut argv = vec![java];
        argv.extend(debug.map(agent));
        let opens = ["java.lang", "java.io", "java.util", "java.util.concurrent"];
        let opens = opens.map(|o| format!("--add-opens=java.base/{o}=ALL-UNNAMED")).join(" ");
        // 9보다 낮은 자바는 이 변수를 읽지 않는다.
        env.push(("JDK_JAVA_OPTIONS".into(), format!("{opens} --add-opens=java.rmi/sun.rmi.transport=ALL-UNNAMED")));
        let logging = conf.join("logging.properties");
        if logging.is_file() {
            argv.push(format!("-Djava.util.logging.config.file={}", logging.display()));
            argv.push("-Djava.util.logging.manager=org.apache.juli.ClassLoaderLogManager".into());
        }
        argv.extend(vm);
        argv.push(format!("-Dcatalina.home={}", tomcat.home.display()));
        argv.push(format!("-Dcatalina.base={}", base.display()));
        argv.push(format!("-Djava.io.tmpdir={}", base.join("temp").display()));
        argv.extend(["org.apache.catalina.startup.Bootstrap".into(), "start".into()]);
        argv
    };
    let cwd = c.cwd.clone().filter(|d| d.is_dir()).unwrap_or_else(|| tomcat.home.join("bin"));
    live.fill = fill.clone();
    steps.push(Step {
        argv,
        cwd,
        env,
        classpath,
        fixed_java: fixed.is_some(),
        tool: Tool::Server,
        fill,
        ..Default::default()
    });
    Ok((steps, browse, live))
}

/// 모듈마다 컴파일한 클래스가 놓일 수 있는 폴더. `served`의 것은 톰캣이 그대로 읽는다.
fn outputs(p: &Project, served: &[PathBuf]) -> Vec<(PathBuf, bool)> {
    let modules: std::collections::BTreeSet<&str> = p
        .files
        .iter()
        .filter(|f| matches!(f.data, FileData::Source(..)))
        .filter_map(|f| f.path.find("src/").filter(|i| *i == 0 || f.path[..*i].ends_with('/')).map(|i| &f.path[..i]))
        .collect();
    let mut all = vec![];
    for m in modules {
        let dir = if m.is_empty() { p.root.clone() } else { p.root.join(m.trim_end_matches('/')) };
        let own = served.contains(&dir);
        for out in ["target/classes", "build/classes/java/main", "build/classes/kotlin/main"] {
            all.push((dir.join(out), own));
        }
    }
    all
}

/// JMX를 이 컴퓨터에서만 붙을 수 있게 연다. 비밀번호가 없으므로 밖에 열면 안 된다.
fn jmx(port: u16) -> [String; 7] {
    [
        "-Dcom.sun.management.jmxremote".to_string(),
        format!("-Dcom.sun.management.jmxremote.port={port}"),
        format!("-Dcom.sun.management.jmxremote.rmi.port={port}"),
        "-Dcom.sun.management.jmxremote.host=127.0.0.1".to_string(),
        "-Djava.rmi.server.hostname=127.0.0.1".to_string(),
        "-Dcom.sun.management.jmxremote.authenticate=false".to_string(),
        "-Dcom.sun.management.jmxremote.ssl=false".to_string(),
    ]
}

/// 빌드하기 전에 하라고 적은 작업
fn before_launch(c: &RunConfig, s: &Server, p: &Project) -> Result<Step, PlanError> {
    let module = s.apps.iter().find_map(|a| a.module.as_ref());
    let b = module.and_then(|m| server::build_of(p, m)).or_else(|| Build::of(&p.root)).ok_or(PlanError::NoBuildFile)?;
    let mut argv = b.program();
    if b.gradle {
        own_daemon(&mut argv, &s.tasks);
    }
    argv.extend(s.tasks.iter().cloned());
    let tool = if b.gradle { Tool::Gradle } else { Tool::Maven };
    Ok(Step { argv, cwd: b.root, env: c.env.clone(), tool, ..Default::default() })
}

fn system_java() -> String {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    std::env::var_os("JAVA_HOME")
        .map(|h| PathBuf::from(h).join("bin").join(exe))
        .filter(|j| j.is_file())
        .map(|j| j.to_string_lossy().into_owned())
        .unwrap_or_else(|| "java".into())
}

/// 멀티 모듈이면 그 모듈과, 그 모듈이 쓰는 모듈만 빌드한다.
fn select_module(b: &Build) -> Vec<String> {
    match b.module.strip_prefix(&b.root) {
        Ok(rel) if !rel.as_os_str().is_empty() => {
            vec!["-pl".into(), rel.to_string_lossy().replace('\\', "/"), "-am".into()]
        }
        _ => vec![],
    }
}

/// 내장 Tomcat을 `provided`로 둔 WAR 프로젝트가 많다. 실행할 때는 필요하다.
fn needs_provided(pom: &str) -> bool {
    pom.split("<dependency>").skip(1).any(|d| {
        let d = d.split("</dependency>").next().unwrap_or("");
        d.contains("<scope>provided</scope>") && !d.contains("lombok")
    })
}

fn maven_debug(goals: &[String], port: u16) -> Result<String, PlanError> {
    let has = |g: &str| goals.iter().any(|x| x == g || x.ends_with(&format!(":{g}")) || x.contains(&format!(":{g}@")));
    if goals.iter().any(|g| g.contains("spring-boot") && g.contains("run")) {
        Ok(format!("-Dspring-boot.run.jvmArguments={}", agent(port)))
    } else if ["test", "package", "verify", "install", "deploy"].iter().any(|g| has(g)) {
        Ok(format!("-Dmaven.surefire.debug={}", agent(port)))
    } else {
        Err(PlanError::CannotDebug)
    }
}

fn tests(
    c: &RunConfig,
    select: &TestSelect,
    vm: &[String],
    p: &Project,
    debug: Option<u16>,
    work: &Path,
) -> Result<Vec<Step>, PlanError> {
    let (module, wanted) = match select {
        TestSelect::Class(v) => (v.first().and_then(|c| locate(p, c)).map(|f| f.module.to_string()), v.join(", ")),
        TestSelect::Method { class, .. } => (locate(p, class).map(|f| f.module.to_string()), class.clone()),
        TestSelect::Package(k) => {
            let hit = p.files.iter().filter(|f| f.is_test).find(|f| match &f.data {
                FileData::Source(_, s) => {
                    k.is_empty()
                        || s.package == *k
                        || s.package.strip_prefix(k.as_str()).is_some_and(|r| r.starts_with('.'))
                }
                _ => false,
            });
            (hit.map(|f| module_of(&f.path).to_string()), k.clone())
        }
    };
    let module = module.ok_or(PlanError::TestNotFound(wanted))?;
    let b = Build::of(&p.root.join(module)).ok_or(PlanError::NoBuildFile)?;
    let mut argv = b.program();
    let mut env = c.env.clone();
    if b.gradle {
        own_daemon(&mut argv, &[]);
        // 모듈 폴더를 기준으로 부르면 Gradle 프로젝트 이름을 몰라도 된다.
        argv.extend(["-p".into(), b.module.to_string_lossy().into_owned(), "test".into()]);
        let filters = match select {
            TestSelect::Class(v) => v.clone(),
            TestSelect::Method { class, method } => vec![format!("{class}.{method}")],
            TestSelect::Package(k) if k.is_empty() => vec![],
            TestSelect::Package(k) => vec![format!("{k}.*")],
        };
        argv.extend(filters.into_iter().flat_map(|f| ["--tests".into(), f]));
        if debug.is_some() || !vm.is_empty() {
            argv.extend(["--init-script".into(), script(work)?]);
        }
        env.extend(debug.map(|d| ("BEANLENS_DEBUG".to_string(), agent(d))));
        if !vm.is_empty() {
            env.push(("BEANLENS_TEST_JVM".into(), vm.join(SEP)));
        }
    } else {
        argv.extend(select_module(&b));
        argv.push("test".into());
        let filter = match select {
            TestSelect::Class(v) => v.join(","),
            TestSelect::Method { class, method } => format!("{class}#{method}"),
            TestSelect::Package(k) if k.is_empty() => String::new(),
            TestSelect::Package(k) => format!("{}/**", k.replace('.', "/")),
        };
        if !filter.is_empty() {
            argv.push(format!("-Dtest={filter}"));
            // 함께 빌드하는 다른 모듈에는 이 테스트가 없다. 앞은 새 이름, 뒤는 예전 이름이다.
            argv.extend(["-Dsurefire.failIfNoSpecifiedTests=false".into(), "-DfailIfNoTests=false".into()]);
        }
        // `argLine`은 pom이 직접 정하면 무시된다. 디버그 옵션은 따로 준다.
        if !vm.is_empty() {
            argv.push(format!("-DargLine={}", vm.join(" ")));
        }
        argv.extend(debug.map(|d| format!("-Dmaven.surefire.debug={}", agent(d))));
    }
    let tool = if b.gradle { Tool::Gradle } else { Tool::Maven };
    Ok(vec![Step { argv, cwd: b.root, env, tool, ..Default::default() }])
}
