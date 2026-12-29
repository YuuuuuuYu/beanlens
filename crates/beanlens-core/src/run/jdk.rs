//! 실행에 쓸 JDK 고르기.
//!
//! IntelliJ가 받아 둔 JDK는 `JAVA_HOME`에도 `PATH`에도 없다. 그래서 IntelliJ에서는 되는 실행이
//! 밖에서는 "JAVA_HOME is not set"으로 끝난다. 여기서는 설치된 JDK를 찾아 프로젝트에 맞는 것을 고른다.
//! 폴더와 설정 파일만 읽고, 아무것도 실행하거나 바꾸지 않는다.

use super::java::{self, major};
use super::launch::{Build, Launch, PlanError, Tool};
use super::{RunConfig, RunKind, RunNote, TestSelect, locate, read_small, workspace, xml};
use crate::keymap;
use crate::project::Project;
use crate::text::Lang;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jdk {
    pub home: PathBuf,
    pub major: u32,
    /// `17.0.9`
    pub version: String,
}

impl Jdk {
    /// `javac`가 있는 폴더만 JDK로 본다. JRE로는 컴파일할 수 없다.
    pub fn at(home: &Path) -> Option<Self> {
        let bin = |n: &str| home.join("bin").join(if cfg!(windows) { format!("{n}.exe") } else { n.into() });
        if !bin("java").is_file() || !bin("javac").is_file() {
            return None;
        }
        let release = std::fs::read_to_string(home.join("release")).unwrap_or_default();
        let version = release
            .lines()
            .find_map(|l| l.strip_prefix("JAVA_VERSION="))
            .map(|v| v.trim().trim_matches('"').to_string())
            .or_else(|| {
                // `release`가 없으면 폴더 이름에서 짐작한다: jdk1.8.0_202, corretto-17.0.9
                let n = home.file_name()?.to_string_lossy().into_owned();
                let n = n.trim_start_matches(|c: char| !c.is_ascii_digit()).to_string();
                (!n.is_empty()).then_some(n)
            })?;
        // IntelliJ는 Windows에서도 `/`로 적는다. 그 컴퓨터의 모양으로 바꾼다.
        Some(Self { home: home.components().collect(), major: major(&version)?, version })
    }

    pub fn java(&self) -> PathBuf {
        self.home.join("bin").join(if cfg!(windows) { "java.exe" } else { "java" })
    }
}

/// 이 컴퓨터의 자바
#[derive(Debug, Clone, Default)]
pub struct Machine {
    /// 아무것도 하지 않으면 쓰이는 것
    pub current: Option<Jdk>,
    /// `JAVA_HOME`이 없는 폴더를 가리킨다. 래퍼는 이것만으로 멈춘다
    pub broken_home: Option<PathBuf>,
    /// 자바가 있기는 한데 버전을 알 수 없다
    pub unknown: bool,
    pub installed: Vec<Jdk>,
    /// IDE에 등록된 이름
    pub named: BTreeMap<String, Jdk>,
}

impl Machine {
    /// `root`는 열어 둔 프로젝트. 가까운 Eclipse 작업 공간까지 본다.
    pub fn read(root: Option<&Path>) -> Self {
        let mut m = Self::default();
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
        match var("JAVA_HOME").map(PathBuf::from) {
            Some(h) => match Jdk::at(&h) {
                Some(j) => m.current = Some(j),
                None => m.broken_home = Some(h),
            },
            None => {
                let exe = if cfg!(windows) { "java.exe" } else { "java" };
                let java =
                    var("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(exe)).find(|j| j.is_file()));
                if let Some(j) = java {
                    let real = crate::project::canonical(&j).unwrap_or(j);
                    m.current = real.parent().and_then(Path::parent).and_then(Jdk::at);
                    m.unknown = m.current.is_none();
                }
            }
        }
        // 판올림하면 설정 폴더가 새로 생긴다. 예전 폴더에만 남은 JDK도 있다.
        for d in keymap::intellij_dirs() {
            for (k, j) in table(&d.join("options/jdk.table.xml")) {
                m.named.entry(k).or_insert(j);
            }
        }
        for w in workspace::all(root.unwrap_or(Path::new(""))) {
            for r in workspace::jres(&w) {
                let Some(j) = local(&r.home).and_then(Jdk::at) else { continue };
                if r.default {
                    m.named.entry(java::DEFAULT_JRE.into()).or_insert_with(|| j.clone());
                }
                m.named.entry(r.name).or_insert(j);
            }
        }
        m.installed = installed();
        for j in m.named.values().chain(&m.current) {
            match m.installed.iter_mut().find(|x| real(&x.home) == real(&j.home)) {
                // 같은 곳이면 지금 쓰는 이름으로 적는다.
                Some(x) => x.home = j.home.clone(),
                None => m.installed.push(j.clone()),
            }
        }
        m.installed.sort_by(|a, b| (a.major, &a.version, &a.home).cmp(&(b.major, &b.version, &b.home)));
        m
    }
}

/// IntelliJ에 등록된 JDK
fn table(file: &Path) -> BTreeMap<String, Jdk> {
    let Some(x) = read_small(file).as_deref().and_then(xml::parse) else { return BTreeMap::new() };
    let mut v = vec![];
    x.find("jdk", &mut v);
    v.iter()
        .filter_map(|j| {
            let value = |n: &str| j.all(n).next().and_then(|e| e.attr("value")).map(str::to_string);
            let home = value("homePath")?.replace("$USER_HOME$", &super::intellij::home());
            Some((value("name")?, Jdk::at(local(Path::new(&home))?)?))
        })
        .collect()
}

/// WSL이나 공유 폴더의 JDK는 여기서 실행할 수 없고, 살펴보기만 해도 오래 걸린다.
fn local(p: &Path) -> Option<&Path> {
    let s = p.to_string_lossy();
    (!s.starts_with("\\\\") && !s.starts_with("//")).then_some(p)
}

/// `Program Files` 아래에서 JDK만 두는 폴더
const VENDORS: &[&str] = &[
    "Java",
    "Eclipse Adoptium",
    "Eclipse Foundation",
    "AdoptOpenJDK",
    "Amazon Corretto",
    "Microsoft",
    "Zulu",
    "BellSoft",
    "RedHat",
    "Semeru",
    "OpenJDK",
    "GraalVM",
];

/// JDK처럼 보이는 폴더 이름
fn like_jdk(n: &str) -> bool {
    ["jdk", "java", "jre", "corretto", "temurin", "zulu", "graalvm", "semeru", "liberica", "dragonwell"]
        .iter()
        .any(|k| n.contains(k))
}

/// Windows에서는 압축을 풀어 드라이브 바로 아래나 개발 도구 폴더에 두는 일이 많다.
#[cfg(windows)]
pub(super) fn drives() -> Vec<PathBuf> {
    let tools = [
        "dev",
        "devel",
        "develop",
        "development",
        "devtool",
        "devtools",
        "tool",
        "tools",
        "util",
        "utils",
        "app",
        "apps",
        "sdk",
        "sdks",
        "program",
        "programs",
        "env",
        "local",
        "opt",
        "bin",
        "server",
        "servers",
        "was",
        "apache",
        "java",
        "jdk",
        "eclipse",
        "workspace",
        "work",
        "study",
        "project",
        "projects",
    ];
    let mut out = vec![];
    for d in ["C:\\", "D:\\", "E:\\", "F:\\"].map(PathBuf::from).iter().filter(|d| d.is_dir()) {
        out.push(d.clone());
        out.extend(dirs(d).into_iter().filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            tools.contains(&n.as_str()) || like_jdk(&n)
        }));
    }
    out
}

/// 설치 프로그램이 레지스트리에 적어 둔 자리
#[cfg(windows)]
fn registered() -> Vec<PathBuf> {
    use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};
    fn walk(k: &Key, depth: usize, out: &mut Vec<PathBuf>) {
        for v in ["JavaHome", "Path", "InstallationPath", "InstallPath"] {
            out.extend(k.get_string(v).ok().map(PathBuf::from));
        }
        if depth > 0 {
            for n in k.keys().into_iter().flatten().take(64) {
                k.open(&n).into_iter().for_each(|c| walk(&c, depth - 1, out));
            }
        }
    }
    let mut out = vec![];
    for (hive, prefix) in
        [(LOCAL_MACHINE, "SOFTWARE"), (LOCAL_MACHINE, "SOFTWARE\\WOW6432Node"), (CURRENT_USER, "SOFTWARE")]
    {
        for v in [
            "JavaSoft",
            "Eclipse Adoptium",
            "Eclipse Foundation",
            "AdoptOpenJDK",
            "Semeru",
            "Microsoft\\JDK",
            "Amazon Corretto",
            "Azul Systems\\Zulu",
            "BellSoft\\Liberica",
        ] {
            hive.open(format!("{prefix}\\{v}")).into_iter().for_each(|k| walk(&k, 4, &mut out));
        }
    }
    out
}

#[cfg(not(windows))]
pub(super) fn drives() -> Vec<PathBuf> {
    vec![]
}

#[cfg(not(windows))]
fn registered() -> Vec<PathBuf> {
    vec![]
}

/// 환경 변수가 가리키는 것: `PATH`의 모든 자바, `JAVA17_HOME`, `JDK_HOME`…
fn from_env() -> Vec<PathBuf> {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let mut out: Vec<PathBuf> = std::env::vars_os()
        .filter(|(k, _)| {
            let k = k.to_string_lossy().to_uppercase();
            (k.contains("JAVA") || k.contains("JDK") || k.contains("JRE")) && !k.contains("OPTIONS")
        })
        .map(|(_, v)| PathBuf::from(v))
        .filter(|p| p.is_absolute())
        .collect();
    let path = std::env::var_os("PATH").unwrap_or_default();
    for j in std::env::split_paths(&path).map(|d| d.join(exe)).filter(|j| j.is_file()) {
        let real = crate::project::canonical(&j).unwrap_or(j);
        out.extend(real.parent().and_then(Path::parent).map(Path::to_path_buf));
    }
    out
}

/// JDK를 흔히 두는 자리들
fn installed() -> Vec<Jdk> {
    let home = PathBuf::from(super::intellij::home());
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut roots: Vec<PathBuf> = [
        ".jdks",
        ".sdkman/candidates/java",
        ".gradle/jdks",
        ".asdf/installs/java",
        ".jabba/jdk",
        ".local/share/mise/installs/java",
        "Library/Java/JavaVirtualMachines",
    ]
    .iter()
    .map(|d| home.join(d))
    .collect();
    if cfg!(windows) {
        let programs = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"].iter().filter_map(|k| var(k));
        let own = var("LOCALAPPDATA").map(|d| d.join("Programs"));
        roots.extend(programs.chain(own).flat_map(|p| VENDORS.iter().map(move |v| p.join(v)).collect::<Vec<_>>()));
        roots.extend(var("LOCALAPPDATA").map(|d| d.join("mise/installs/java")));
        // scoop은 프로그램마다 `current`를 둔다. 아래에서 한 단계 더 들어가 찾는다.
        roots.push(home.join("scoop/apps"));
        roots.extend(drives());
    } else {
        roots.extend(
            ["/Library/Java/JavaVirtualMachines", "/usr/lib/jvm", "/usr/java", "/opt/java", "/opt"].map(PathBuf::from),
        );
        roots.extend(["/opt/homebrew/opt", "/usr/local/opt", "/home/linuxbrew/.linuxbrew/opt"].map(PathBuf::from));
    }
    roots.push(home.clone());
    let mut out: Vec<Jdk> = vec![];
    let mut add = |j: Jdk| {
        // 같은 곳을 가리키는 바로 가기는 한 번만 센다.
        let here = real(&j.home);
        if !out.iter().any(|x| real(&x.home) == here) {
            out.push(j);
        }
    };
    let own: Vec<PathBuf> = roots.iter().take(7).cloned().collect();
    for d in roots.iter().flat_map(|r| dirs(r)) {
        let name = d.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        // 도구가 함께 쌓이는 폴더에서는 JDK처럼 보이는 것만 들어간다.
        let parent = d.parent().map(Path::to_path_buf).unwrap_or_default();
        let only_java =
            own.contains(&parent) || parent.file_name().is_some_and(|n| like_jdk(&n.to_string_lossy().to_lowercase()));
        if !only_java && !like_jdk(&name) && !VENDORS.iter().any(|v| parent.ends_with(v)) && !parent.ends_with("jvm") {
            continue;
        }
        let found =
            [d.clone(), d.join("Contents/Home"), d.join("libexec/openjdk.jdk/Contents/Home"), d.join("current")]
                .iter()
                .find_map(|h| Jdk::at(h))
                .or_else(|| dirs(&d).iter().find_map(|x| Jdk::at(x).or_else(|| Jdk::at(&x.join("Contents/Home")))));
        found.into_iter().for_each(&mut add);
    }
    registered().iter().chain(&from_env()).filter_map(|h| local(h)).filter_map(Jdk::at).for_each(add);
    out
}

fn real(h: &Path) -> PathBuf {
    std::fs::canonicalize(h).unwrap_or_else(|_| h.to_path_buf())
}

pub(super) fn dirs(d: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> =
        std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    v.sort();
    v
}

/// 이 프로젝트를 빌드하고 실행하는 데 필요한 자바
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Need {
    /// 어디엔가 적힌 버전
    pub want: Option<u32>,
    /// 그 버전이 적힌 파일
    pub from: String,
    pub min: u32,
    /// 이 Gradle이 실행될 수 있는 가장 높은 버전
    pub max: Option<u32>,
    /// IDE가 이 프로젝트에 쓰는 JDK의 이름
    pub named: Vec<String>,
    /// `gradle.properties`의 `org.gradle.java.home`
    pub home: Option<PathBuf>,
}

impl Need {
    fn of(p: &Project, module: &Path, b: Option<&Build>) -> Self {
        let text = |f: PathBuf| std::fs::read_to_string(f).unwrap_or_default();
        let mut n = Need { min: 8, ..Default::default() };
        if let Some(b) = b.filter(|b| b.gradle) {
            if let Some(v) = gradle_version(&text(b.root.join("gradle/wrapper/gradle-wrapper.properties"))) {
                let (min, max) = gradle_range(v);
                (n.min, n.max) = (min, Some(max));
            }
            n.home = gradle_home(b);
        }
        // Spring Boot 3부터는 플러그인도 애플리케이션도 17이 있어야 한다.
        let boot = p.boot_version().and_then(|v| v.split('.').next()?.parse::<u32>().ok());
        if boot.is_some_and(|b| b >= 3) {
            n.min = n.min.max(17);
        }
        let root = b.map(|b| b.root.as_path()).unwrap_or(&p.root);
        let dirs = [module, root, p.root.as_path()];
        let idea = java::in_intellij(b, module, &p.root);
        let eclipse = java::in_eclipse(&dirs[..if module == root { 1 } else { 2 }]);
        n.named = idea.names;
        n.named.extend(eclipse.names);
        let written =
            b.and_then(java::in_build).or_else(|| java::in_tool_files(&dirs)).or(idea.written).or(eclipse.written);
        if let Some(w) = written {
            (n.want, n.from) = (Some(w.major), w.from);
        }
        n
    }

    fn runs(&self, j: &Jdk) -> bool {
        j.major >= self.min.max(self.want.unwrap_or(0)) && self.max.is_none_or(|m| j.major <= m)
    }

    /// 사람에게 보여줄 최소 버전
    pub fn least(&self) -> u32 {
        self.want.unwrap_or(0).max(self.min)
    }
}

/// `org.gradle.java.home`은 `JAVA_HOME`보다 앞선다. 다른 컴퓨터의 자리가 커밋되어 있기도 하다.
fn gradle_home(b: &Build) -> Option<PathBuf> {
    let user = std::env::var_os("GRADLE_USER_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(super::intellij::home()).join(".gradle"));
    // 사용자 폴더의 것이 프로젝트의 것을 덮는다.
    [user, b.root.clone()].iter().find_map(|d| {
        let t = read_small(&d.join("gradle.properties"))?;
        let v =
            t.lines().find_map(|l| l.trim().strip_prefix("org.gradle.java.home")?.trim_start().strip_prefix('='))?;
        Some(PathBuf::from(keymap::unescape(v.trim())))
    })
}

/// `…/gradle-8.14.3-bin.zip`
fn gradle_version(props: &str) -> Option<(u32, u32)> {
    let url = props.lines().find_map(|l| l.trim().strip_prefix("distributionUrl"))?;
    let v = url.rsplit_once("gradle-")?.1;
    let mut n = v.split(|c: char| !c.is_ascii_digit()).map(|s| s.parse::<u32>().ok());
    Some((n.next()??, n.next().flatten().unwrap_or(0)))
}

/// Gradle을 실행할 수 있는 자바의 범위
/// (<https://docs.gradle.org/current/userguide/compatibility.html>)
fn gradle_range(v: (u32, u32)) -> (u32, u32) {
    const MAX: &[((u32, u32), u32)] = &[
        ((9, 8), 27),
        ((9, 4), 26),
        ((9, 1), 25),
        ((8, 14), 24),
        ((8, 10), 23),
        ((8, 8), 22),
        ((8, 5), 21),
        ((8, 3), 20),
        ((7, 6), 19),
        ((7, 5), 18),
        ((7, 3), 17),
        ((7, 0), 16),
        ((6, 7), 15),
        ((6, 3), 14),
        ((6, 0), 13),
        ((5, 4), 12),
        ((5, 0), 11),
    ];
    let max = MAX.iter().find(|(from, _)| v >= *from).map(|x| x.1).unwrap_or(10);
    // 표에 없는 새 Gradle은 막지 않는다.
    let max = if v.0 > 9 { 99 } else { max };
    (if v.0 >= 9 { 17 } else { 8 }, max)
}

/// 왜 이 JDK인가
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Reason {
    /// 사용자가 골랐거나 IDE에서 가져왔다
    Picked,
    /// IDE에 이 이름으로 등록된 것
    Named(String),
    /// `gradle.properties`에 적힌 폴더
    GradleHome,
    /// 이 파일에 적힌 버전
    Written(String),
    /// 지금 환경의 것으로 충분하다
    #[default]
    Current,
    /// 실행할 수 있는 것 가운데 가장 가까운 것
    Nearest,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub jdk: Option<Jdk>,
    pub why: Reason,
    /// 지금 환경과 달라 `JAVA_HOME`을 바꿔서 실행한다
    pub change: bool,
    /// 맞는 것이 없어 아쉬운 대로 고른 까닭
    pub warning: Option<Need>,
    /// `org.gradle.java.home`이 적혀 있어 명령에서 덮어야 한다
    pub over_gradle_home: bool,
    /// Gradle 툴체인이 고를 수 있게 알려 줄 다른 JDK들
    pub others: Vec<PathBuf>,
}

/// 먼저 볼 것부터: 사용자가 고른 것 → IDE가 이 프로젝트에 쓰는 것 → `gradle.properties` → 적힌 버전 → 지금 환경 → 가장 가까운 것
pub fn choose(n: &Need, m: &Machine, picked: Option<&Path>) -> Result<Choice, PlanError> {
    let is_current = |j: &Jdk| m.current.as_ref().is_some_and(|c| c.home == j.home);
    let take = |j: &Jdk, why: Reason| Choice {
        change: !is_current(j),
        over_gradle_home: n.home.as_ref().is_some_and(|h| *h != j.home),
        others: m.installed.iter().map(|j| j.home.clone()).collect(),
        jdk: Some(j.clone()),
        why,
        warning: None,
    };
    if let Some(j) = picked.and_then(Jdk::at) {
        return Ok(take(&j, Reason::Picked));
    }
    let named = n.named.iter().filter_map(|k| Some((k, m.named.get(k)?)));
    if let Some((k, j)) = named.into_iter().find(|(_, j)| n.runs(j)) {
        return Ok(take(j, Reason::Named(k.clone())));
    }
    if let Some(j) = n.home.as_deref().and_then(Jdk::at).filter(|j| n.runs(j)) {
        return Ok(take(&j, Reason::GradleHome));
    }
    let exact = |j: &&Jdk| Some(j.major) == n.want && n.runs(j);
    if let Some(j) = m.current.iter().find(exact).or_else(|| m.installed.iter().rev().find(exact)) {
        return Ok(take(j, Reason::Written(n.from.clone())));
    }
    if let Some(j) = m.current.as_ref().filter(|j| n.runs(j)) {
        return Ok(take(j, Reason::Current));
    }
    if let Some(j) = m.installed.iter().filter(|j| n.runs(j)).min_by_key(|j| j.major) {
        return Ok(take(j, Reason::Nearest));
    }
    // 여기부터는 맞는 것이 없다. 짐작이 틀렸을 수 있으니 있는 것으로 해 보되 알린다.
    if m.unknown {
        return Ok(Choice::default());
    }
    let near =
        m.current.as_ref().or_else(|| m.installed.iter().max_by_key(|j| (n.max.is_none_or(|x| j.major <= x), j.major)));
    match near {
        Some(j) => Ok(Choice { warning: Some(n.clone()), ..take(j, Reason::Nearest) }),
        None => Err(PlanError::NoJdk { least: n.least(), broken: m.broken_home.clone() }),
    }
}

/// 이 구성을 실행할 JDK. 구성이 `JAVA_HOME`을 직접 정했으면 건드리지 않는다.
pub fn pick(c: &RunConfig, p: &Project, m: &Machine, picked: Option<&Path>) -> Result<Choice, PlanError> {
    if c.env.iter().any(|(k, _)| k == "JAVA_HOME") {
        return Ok(Choice::default());
    }
    choose(&need(Some(c), p), m, picked)
}

/// 이 구성(없으면 프로젝트)이 쓰는 자바
pub fn need(c: Option<&RunConfig>, p: &Project) -> Need {
    let class = c.and_then(|c| match &c.kind {
        RunKind::Main(x) => Some(x.class.as_str()),
        RunKind::Test { select: TestSelect::Class(v), .. } => v.first().map(String::as_str),
        RunKind::Test { select: TestSelect::Method { class, .. }, .. } => Some(class.as_str()),
        _ => None,
    });
    let server = c.and_then(|c| if let RunKind::Server(s) = &c.kind { Some(s) } else { None });
    let web = server.and_then(|s| s.apps.iter().find_map(|a| a.module.as_ref()));
    let dir = match class.and_then(|k| locate(p, k)) {
        Some(f) => p.dir_of(f.module),
        None if web.is_some() => p.dir_of(web.map(String::as_str).unwrap_or("")),
        None => c.and_then(|c| c.cwd.clone()).filter(|d| d.is_dir()).unwrap_or_else(|| p.root.clone()),
    };
    let mut n = Need::of(p, &dir, Build::of(&dir).as_ref());
    if let Some(t) = server.and_then(|s| super::server::Tomcat::at(s.home.as_ref()?)) {
        n.min = n.min.max(t.least_java());
    }
    n
}

/// 고른 까닭을 한마디로
pub fn reason(l: Lang, c: &Choice) -> String {
    match &c.why {
        Reason::Picked => l.pick("이 프로젝트에 정해 둔 JDK", "set for this project").into(),
        Reason::Named(n) => format!("{}: {n}", l.pick("IDE의 프로젝트 설정", "from the IDE project")),
        Reason::GradleHome => "gradle.properties".into(),
        Reason::Written(f) => format!("{f}{}", l.pick("에 적힌 버전", " asks for it")),
        Reason::Current => l.pick("지금 환경의 JDK", "the current JDK").into(),
        Reason::Nearest => l.pick("설치된 것 가운데 가장 가까운 버전", "the closest one installed").into(),
    }
}

/// 이름만 적힌 JDK를 IDE에 등록된 목록에서 찾아 넣는다.
pub fn resolve_named(c: &mut RunConfig, m: &Machine) {
    let java_home = match &mut c.kind {
        RunKind::Main(x) => &mut x.java_home,
        RunKind::Server(x) => &mut x.java_home,
        _ => return,
    };
    let same = |v: u32| m.current.iter().chain(m.installed.iter().rev()).find(|j| j.major == v);
    let find = |n: &RunNote| match n {
        // 이 이름으로 등록된 것이 없으면 이름에 든 버전으로 찾는다: `JavaSE-17`, `corretto-17`
        RunNote::NamedJdk(j) => m.named.get(j).or_else(|| same(major(j)?)).map(|j| j.home.clone()),
        _ => None,
    };
    if let Some((i, home)) = c.notes.iter().enumerate().find_map(|(i, n)| Some((i, find(n)?))) {
        c.notes.remove(i);
        *java_home = Some(home);
    }
}

/// 고른 JDK를 모든 단계에 넣고, 무엇을 쓰는지 적는다.
pub fn apply(l: &mut Launch, c: &Choice, lang: Lang) {
    let Some(j) = &c.jdk else { return };
    let home = j.home.to_string_lossy().into_owned();
    // 톰캣은 `JRE_HOME`을 먼저 본다. 이 컴퓨터에 다른 것이 정해져 있어도 고른 것을 쓰게 한다.
    for s in l.steps.iter_mut().filter(|s| s.tool == Tool::Server && !s.fixed_java) {
        s.env.extend([("JAVA_HOME".into(), home.clone()), ("JRE_HOME".into(), home.clone())]);
    }
    if c.change {
        for s in &mut l.steps {
            // 실행 구성이 정한 JDK로 톰캣만 띄운다. 빌드는 프로젝트의 것으로 한다.
            if s.tool == Tool::Server && s.fixed_java {
                continue;
            }
            s.env.push(("JAVA_HOME".into(), home.clone()));
            // Maven 프로젝트는 마지막 단계에서 `java`를 직접 부른다.
            let name = s.argv.first().and_then(|a| Path::new(a).file_stem()).map(|n| n.to_string_lossy().into_owned());
            if name.as_deref() == Some("java") && !s.fixed_java {
                s.argv[0] = j.java().to_string_lossy().into_owned();
            }
        }
    }
    for s in l.steps.iter_mut().filter(|s| s.tool == Tool::Gradle) {
        if c.over_gradle_home {
            s.argv.push(format!("-Dorg.gradle.java.home={}", j.home.display()));
        }
        // Gradle은 IDE에만 등록된 JDK를 모른다. 툴체인이 다른 버전을 찾으면 여기서 고르게 한다.
        let all: Vec<String> =
            c.others.iter().map(|h| h.to_string_lossy().into_owned()).filter(|h| !h.contains(',')).collect();
        if !all.is_empty() && !mentions_installations(&s.cwd) {
            s.argv.push(format!("{INSTALLATIONS}{}", all.join(",")));
        }
    }
    l.about.push(format!("JDK: {}  {}  ({})", j.version, j.home.display(), reason(lang, c)));
    if let Some(n) = &c.warning {
        l.about.push(match lang {
            Lang::Ko => {
                format!("이 프로젝트에는 {} JDK가 필요해 보이는데 이 컴퓨터에서 찾지 못했습니다", range(n, lang))
            }
            Lang::En => format!("This project seems to need JDK {}, which was not found here", range(n, lang)),
        });
    }
}

/// 이 컴퓨터의 JDK들을 Gradle에 알려 주는 인자
pub const INSTALLATIONS: &str = "-Porg.gradle.java.installations.paths=";

/// 프로젝트가 직접 정했으면 덮지 않는다.
fn mentions_installations(dir: &Path) -> bool {
    let has =
        |d: &Path| read_small(&d.join("gradle.properties")).is_some_and(|t| t.contains("java.installations.paths"));
    has(dir) || has(&PathBuf::from(super::intellij::home()).join(".gradle"))
}

fn range(n: &Need, l: Lang) -> String {
    let least = n.least();
    match (n.max.filter(|m| *m < 99), l) {
        (Some(m), _) if m <= least => least.to_string(),
        (Some(m), _) => format!("{least}~{m}"),
        (None, Lang::Ko) => format!("{least} 이상의"),
        (None, Lang::En) => format!("{least} or later"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jdk(major: u32) -> Jdk {
        Jdk { home: format!("/jdk/{major}").into(), major, version: format!("{major}.0.1") }
    }

    fn need(want: Option<u32>, min: u32, max: u32) -> Need {
        Need { want, min, max: Some(max), named: vec!["corretto-17".into()], from: "build.gradle".into(), home: None }
    }

    #[test]
    fn knows_what_gradle_can_run_on() {
        let url = "distributionUrl=https\\://services.gradle.org/distributions/gradle-8.14.3-bin.zip";
        assert_eq!(gradle_version(url), Some((8, 14)));
        assert_eq!(gradle_range((8, 14)), (8, 24));
        assert_eq!(gradle_range((7, 6)), (8, 19));
        assert_eq!(gradle_range((9, 0)), (17, 24));
        assert_eq!(gradle_range((10, 1)).0, 17);
    }

    #[test]
    fn prefers_what_the_project_says() {
        let m = Machine {
            current: Some(jdk(25)),
            installed: vec![jdk(8), jdk(11), jdk(17), jdk(21), jdk(25)],
            ..Default::default()
        };
        let major = |n: &Need, m: &Machine| choose(n, m, None).unwrap().jdk.unwrap().major;
        // 적힌 버전이 있으면 그것
        assert_eq!(major(&need(Some(17), 8, 24), &m), 17);
        // 적힌 것이 없고 지금 자바로 Gradle이 뜨지 않으면 뜨는 것 가운데 하나
        assert_eq!(major(&need(None, 17, 24), &m), 17);
        // 지금 자바로 되면 그대로 두고 환경도 바꾸지 않는다
        let c = choose(&need(None, 17, 25), &m, None).unwrap();
        assert!(!c.change && c.jdk.unwrap().major == 25);
        // 정확한 버전이 없으면 더 높은 것 가운데 가장 가까운 것
        assert_eq!(major(&need(Some(18), 8, 24), &m), 21);
        // IntelliJ가 이 프로젝트에 쓰는 것이 먼저다
        let named = Machine { named: BTreeMap::from([("corretto-17".to_string(), jdk(17))]), ..m.clone() };
        assert_eq!(major(&need(Some(11), 8, 24), &named), 17);
    }

    #[test]
    fn missing_or_wrong_java_is_reported() {
        let none = Machine { broken_home: Some("/gone".into()), ..Default::default() };
        assert_eq!(
            choose(&need(Some(17), 8, 24), &none, None),
            Err(PlanError::NoJdk { least: 17, broken: Some("/gone".into()) })
        );
        let old = Machine { current: Some(jdk(8)), installed: vec![jdk(8)], ..Default::default() };
        let c = choose(&need(Some(17), 17, 24), &old, None).unwrap();
        assert!(c.warning.is_some() && !c.change);
        let odd = Machine { unknown: true, ..Default::default() };
        assert_eq!(choose(&need(Some(17), 17, 24), &odd, None), Ok(Choice::default()));
    }

    #[test]
    #[cfg(unix)]
    fn finds_jdks_and_names() {
        let d = tempfile::tempdir().unwrap();
        let make = |p: &str, v: &str| {
            let h = d.path().join(p);
            std::fs::create_dir_all(h.join("bin")).unwrap();
            for b in ["java", "javac"] {
                std::fs::write(h.join("bin").join(b), "").unwrap();
            }
            std::fs::write(h.join("release"), format!("IMPLEMENTOR=\"x\"\nJAVA_VERSION=\"{v}\"\n")).unwrap();
            h
        };
        let a = make("corretto-17.0.9", "17.0.9");
        assert_eq!(Jdk::at(&a).unwrap().major, 17);
        std::fs::remove_file(a.join("bin/javac")).unwrap();
        assert_eq!(Jdk::at(&a), None, "JRE로는 컴파일할 수 없다");
        let b = make("temurin-21", "21.0.1");
        let t = d.path().join("jdk.table.xml");
        let one = |n: &str, h: &Path| {
            format!("<jdk version=\"2\"><name value=\"{n}\"/><homePath value=\"{}\"/></jdk>", h.display())
        };
        let xml = format!(
            "<application><component name=\"ProjectJdkTable\">{}{}</component></application>",
            one("temurin-21", &b),
            one("gone", Path::new("/nonexistent"))
        );
        std::fs::write(&t, xml).unwrap();
        let named = table(&t);
        assert_eq!(named.keys().collect::<Vec<_>>(), ["temurin-21"]);
        assert_eq!(named["temurin-21"].major, 21);
    }
}
