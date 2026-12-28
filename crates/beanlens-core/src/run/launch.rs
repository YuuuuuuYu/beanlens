//! 실행 구성을 실제로 실행할 명령으로 푼다.

use super::intellij::MODULE;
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
}

/// 앞에서부터 차례로 실행한다. 하나라도 실패하면 멈춘다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub steps: Vec<Step>,
    /// 사용자에게 보여줄 설명. 비밀 값은 가려져 있다
    pub about: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    MainNotFound(String),
    TestNotFound(String),
    NoBuildFile,
    Unsupported(String),
    /// 명령이 아니라 연결이다
    IsAttach,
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
        RunKind::Test { select, vm } => tests(c, select, vm, p, debug, work)?,
        RunKind::Attach { .. } => return Err(PlanError::IsAttach),
        RunKind::Unsupported(n) => return Err(PlanError::Unsupported(n.clone())),
    };
    if !c.env.is_empty() {
        let names: Vec<_> = c.env.iter().map(|(k, _)| k.as_str()).collect();
        about.push(format!("{}: {}", l.pick("환경 변수", "environment"), names.join(", ")));
    }
    about.extend(c.notes.iter().map(|n| note(l, n)));
    Ok(Launch { steps, about })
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

fn script(work: &Path) -> Result<String, PlanError> {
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
    let here = |s: &str| s.replace(MODULE, &b.module.to_string_lossy());
    let cwd = c.cwd.as_ref().map(|d| PathBuf::from(here(&d.to_string_lossy())));
    let mut vm: Vec<String> = m.vm.iter().map(|a| here(a)).collect();
    let args: Vec<String> = m.args.iter().map(|a| here(a)).collect();

    about.push(format!("{}: {}", l.pick("main 클래스", "main class"), m.class));
    let cwd = workdir(cwd, &b.module, l, about);
    for (name, v) in [(l.pick("VM 옵션", "VM options"), &vm), (l.pick("인자", "arguments"), &args)] {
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
        return Ok(vec![Step { argv, cwd: b.root.clone(), env, tool: Tool::Gradle, ..Default::default() }]);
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
    argv.extend(args);
    let target = b.module.join("target");
    let mut classpath = vec![target.join("classes")];
    if found.is_test {
        classpath.insert(0, target.join("test-classes"));
    }
    steps.push(Step { argv, cwd, env: c.env.clone(), classpath, classpath_files: files, fixed_java, tool: Tool::None });
    Ok(steps)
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
    Ok(vec![Step { argv, cwd: b.root.clone(), env, tool, ..Default::default() }])
}
