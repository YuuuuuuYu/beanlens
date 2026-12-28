//! 실행에 쓸 JDK 고르기.
//!
//! IntelliJ가 받아 둔 JDK는 `JAVA_HOME`에도 `PATH`에도 없다. 그래서 IntelliJ에서는 되는 실행이
//! 밖에서는 "JAVA_HOME is not set"으로 끝난다. 여기서는 설치된 JDK를 찾아 프로젝트에 맞는 것을 고른다.
//! 폴더와 설정 파일만 읽고, 아무것도 실행하거나 바꾸지 않는다.

use super::launch::{Build, Launch, PlanError};
use super::{RunConfig, RunKind, RunNote, TestSelect, locate, read_small, xml};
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
        Some(Self { home: home.to_path_buf(), major: major(&version)?, version })
    }

    pub fn java(&self) -> PathBuf {
        self.home.join("bin").join(if cfg!(windows) { "java.exe" } else { "java" })
    }
}

/// `1.8.0_202` → 8, `17.0.9` → 17, `VERSION_1_8` → 8, `VERSION_17` → 17
fn major(v: &str) -> Option<u32> {
    let mut n = v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse::<u32>().ok());
    match n.next()?? {
        1 => n.next()?,
        x => Some(x),
    }
    .filter(|m| (5..100).contains(m))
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
    /// IntelliJ에 등록된 이름
    pub named: BTreeMap<String, Jdk>,
}

impl Machine {
    pub fn read() -> Self {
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
        if let Some(d) = keymap::intellij_dir() {
            m.named = table(&d.join("options/jdk.table.xml"));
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
            Some((value("name")?, Jdk::at(Path::new(&home))?))
        })
        .collect()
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
        let vendors = [
            "Java",
            "Eclipse Adoptium",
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
        let programs = ["ProgramFiles", "ProgramW6432"].iter().filter_map(|k| var(k));
        let own = var("LOCALAPPDATA").map(|d| d.join("Programs"));
        roots.extend(programs.chain(own).flat_map(|p| vendors.iter().map(move |v| p.join(v)).collect::<Vec<_>>()));
        roots.extend(var("LOCALAPPDATA").map(|d| d.join("mise/installs/java")));
        // scoop은 프로그램마다 `current`를 둔다. 아래에서 한 단계 더 들어가 찾는다.
        roots.push(home.join("scoop/apps"));
    } else {
        roots
            .extend(["/Library/Java/JavaVirtualMachines", "/usr/lib/jvm", "/usr/java", "/opt/java"].map(PathBuf::from));
        roots.extend(["/opt/homebrew/opt", "/usr/local/opt", "/home/linuxbrew/.linuxbrew/opt"].map(PathBuf::from));
    }
    let mut out: Vec<Jdk> = vec![];
    for d in roots.iter().flat_map(|r| dirs(r)) {
        let name = d.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        // 도구가 함께 쌓이는 폴더에서는 JDK처럼 보이는 것만 들어간다.
        let shared = d.parent().is_some_and(|p| p.ends_with("opt") || p.ends_with("scoop/apps"));
        if shared && !["jdk", "java", "corretto", "temurin", "zulu", "graalvm"].iter().any(|k| name.contains(k)) {
            continue;
        }
        let found =
            [d.clone(), d.join("Contents/Home"), d.join("libexec/openjdk.jdk/Contents/Home"), d.join("current")]
                .iter()
                .find_map(|h| Jdk::at(h))
                .or_else(|| dirs(&d).iter().find_map(|x| Jdk::at(x).or_else(|| Jdk::at(&x.join("Contents/Home")))));
        if let Some(j) = found {
            // 같은 곳을 가리키는 바로 가기는 한 번만 센다.
            let here = real(&j.home);
            if !out.iter().any(|x| real(&x.home) == here) {
                out.push(j);
            }
        }
    }
    out
}

fn real(h: &Path) -> PathBuf {
    std::fs::canonicalize(h).unwrap_or_else(|_| h.to_path_buf())
}

fn dirs(d: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> =
        std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    v.sort();
    v
}

/// 이 프로젝트를 빌드하고 실행하는 데 필요한 자바
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Need {
    /// 빌드 파일에 적힌 버전
    pub want: Option<u32>,
    pub min: u32,
    /// 이 Gradle이 실행될 수 있는 가장 높은 버전
    pub max: Option<u32>,
    /// IntelliJ가 이 프로젝트에 쓰는 JDK의 이름
    pub named: Vec<String>,
}

impl Need {
    fn of(p: &Project, b: &Build) -> Self {
        let text = |d: &Path, n: &str| std::fs::read_to_string(d.join(n)).unwrap_or_default();
        let mut n = Need { min: 8, ..Default::default() };
        let names: &[&str] = if b.gradle { &["build.gradle", "build.gradle.kts"] } else { &["pom.xml"] };
        n.want = [&b.module, &b.root]
            .iter()
            .flat_map(|d| names.iter().map(|f| text(d, f)))
            .find_map(|t| if b.gradle { gradle_java(&t) } else { maven_java(&t) });
        if b.gradle
            && let Some(v) = gradle_version(&text(&b.root, "gradle/wrapper/gradle-wrapper.properties"))
        {
            let (min, max) = gradle_range(v);
            (n.min, n.max) = (min, Some(max));
        }
        // Spring Boot 3부터는 플러그인도 애플리케이션도 17이 있어야 한다.
        let boot = p.boot_version().and_then(|v| v.split('.').next()?.parse::<u32>().ok());
        if boot.is_some_and(|b| b >= 3) {
            n.min = n.min.max(17);
        }
        let idea = |f: &str| read_small(&p.root.join(".idea").join(f)).as_deref().and_then(xml::parse);
        if b.gradle
            && let Some(x) = idea("gradle.xml")
        {
            n.named.extend(gradle_jvm(&x));
        }
        if let Some(x) = idea("misc.xml") {
            n.named.extend(
                x.all("component")
                    .find_map(|c| c.attr("project-jdk-name"))
                    .filter(|n| !n.is_empty())
                    .map(str::to_string),
            );
        }
        n
    }

    fn runs(&self, j: &Jdk) -> bool {
        j.major >= self.min.max(self.want.unwrap_or(0)) && self.max.is_none_or(|m| j.major <= m)
    }

    /// 사람에게 보여줄 최소 버전
    fn least(&self) -> u32 {
        self.want.unwrap_or(0).max(self.min)
    }
}

/// `<option name="gradleJvm" value="corretto-17"/>`. `#JAVA_HOME` 같은 것은 이름이 아니다.
fn gradle_jvm(x: &xml::El) -> Option<String> {
    if let Some(v) = x.option("gradleJvm") {
        return Some(v.to_string()).filter(|v| !v.starts_with('#'));
    }
    x.children.iter().find_map(gradle_jvm)
}

fn gradle_java(t: &str) -> Option<u32> {
    let lines = || t.lines().map(str::trim).filter(|l| !l.starts_with("//") && !l.starts_with('*'));
    ["JavaLanguageVersion.of(", "jvmToolchain(", "options.release", "sourceCompatibility"]
        .iter()
        .find_map(|k| lines().find_map(|l| major(l.split_once(k)?.1)))
}

fn maven_java(t: &str) -> Option<u32> {
    ["java.version", "maven.compiler.release", "maven.compiler.source", "release"].iter().find_map(|k| {
        let rest = t.split_once(&format!("<{k}>"))?.1;
        major(rest.split('<').next()?.trim())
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub jdk: Option<Jdk>,
    /// 지금 환경과 달라 `JAVA_HOME`을 바꿔서 실행한다
    pub change: bool,
    /// 맞는 것이 없어 아쉬운 대로 고른 까닭
    pub warning: Option<Need>,
}

/// 먼저 볼 것부터: 사용자가 고른 것 → IntelliJ가 이 프로젝트에 쓰는 것 → 빌드 파일에 적힌 버전 → 지금 환경 → 가장 가까운 것
pub fn choose(n: &Need, m: &Machine, picked: Option<&Path>) -> Result<Choice, PlanError> {
    let is_current = |j: &Jdk| m.current.as_ref().is_some_and(|c| c.home == j.home);
    let take = |j: &Jdk| Choice { change: !is_current(j), jdk: Some(j.clone()), warning: None };
    if let Some(j) = picked.and_then(Jdk::at) {
        return Ok(take(&j));
    }
    if let Some(j) = n.named.iter().filter_map(|k| m.named.get(k)).find(|j| n.runs(j)) {
        return Ok(take(j));
    }
    let exact = |j: &&Jdk| Some(j.major) == n.want && n.runs(j);
    if let Some(j) = m.current.iter().find(exact).or_else(|| m.installed.iter().rev().find(exact)) {
        return Ok(take(j));
    }
    if let Some(j) = m.current.as_ref().filter(|j| n.runs(j)) {
        return Ok(take(j));
    }
    if let Some(j) = m.installed.iter().filter(|j| n.runs(j)).min_by_key(|j| j.major) {
        return Ok(take(j));
    }
    // 여기부터는 맞는 것이 없다. 짐작이 틀렸을 수 있으니 있는 것으로 해 보되 알린다.
    if m.unknown {
        return Ok(Choice::default());
    }
    let near =
        m.current.as_ref().or_else(|| m.installed.iter().max_by_key(|j| (n.max.is_none_or(|x| j.major <= x), j.major)));
    match near {
        Some(j) => Ok(Choice { warning: Some(n.clone()), ..take(j) }),
        None => Err(PlanError::NoJdk { least: n.least(), broken: m.broken_home.clone() }),
    }
}

/// 이 구성을 실행할 JDK. 구성이 `JAVA_HOME`을 직접 정했으면 건드리지 않는다.
pub fn pick(c: &RunConfig, p: &Project, m: &Machine, picked: Option<&Path>) -> Result<Choice, PlanError> {
    if c.env.iter().any(|(k, _)| k == "JAVA_HOME") {
        return Ok(Choice::default());
    }
    let class = match &c.kind {
        RunKind::Main(x) => Some(x.class.as_str()),
        RunKind::Test { select: TestSelect::Class(v), .. } => v.first().map(String::as_str),
        RunKind::Test { select: TestSelect::Method { class, .. }, .. } => Some(class.as_str()),
        _ => None,
    };
    let dir = match class.and_then(|k| locate(p, k)) {
        Some(f) => p.root.join(f.module),
        None => c.cwd.clone().filter(|d| d.is_dir()).unwrap_or_else(|| p.root.clone()),
    };
    let need = Build::of(&dir).map(|b| Need::of(p, &b)).unwrap_or(Need { min: 8, ..Default::default() });
    choose(&need, m, picked)
}

/// 이름만 적힌 JDK를 IntelliJ의 목록에서 찾아 넣는다.
pub fn resolve_named(c: &mut RunConfig, m: &Machine) {
    let RunKind::Main(x) = &mut c.kind else { return };
    let hit = c.notes.iter().position(|n| matches!(n, RunNote::NamedJdk(j) if m.named.contains_key(j)));
    if let Some(i) = hit
        && let RunNote::NamedJdk(j) = c.notes.remove(i)
    {
        x.java_home = Some(m.named[&j].home.clone());
    }
}

/// 고른 JDK를 모든 단계에 넣고, 무엇을 쓰는지 적는다.
pub fn apply(l: &mut Launch, c: &Choice, lang: Lang) {
    let Some(j) = &c.jdk else { return };
    if c.change {
        let home = j.home.to_string_lossy().into_owned();
        for s in &mut l.steps {
            s.env.push(("JAVA_HOME".into(), home.clone()));
            // Maven 프로젝트는 마지막 단계에서 `java`를 직접 부른다.
            let name = s.argv.first().and_then(|a| Path::new(a).file_stem()).map(|n| n.to_string_lossy().into_owned());
            if name.as_deref() == Some("java") && !s.fixed_java {
                s.argv[0] = j.java().to_string_lossy().into_owned();
            }
        }
    }
    l.about.push(format!("JDK: {}  {}", j.version, j.home.display()));
    if let Some(n) = &c.warning {
        l.about.push(match lang {
            Lang::Ko => {
                format!("이 프로젝트에는 {} JDK가 필요해 보이는데 이 컴퓨터에서 찾지 못했습니다", range(n, lang))
            }
            Lang::En => format!("This project seems to need JDK {}, which was not found here", range(n, lang)),
        });
    }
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
        Need { want, min, max: Some(max), named: vec!["corretto-17".into()] }
    }

    #[test]
    fn reads_versions() {
        assert_eq!(major("1.8.0_202"), Some(8));
        assert_eq!(major("21.0.13.1"), Some(21));
        assert_eq!(major("latest"), None);
        assert_eq!(gradle_java("java {\n  toolchain { languageVersion = JavaLanguageVersion.of(21) }\n}"), Some(21));
        assert_eq!(gradle_java("sourceCompatibility = JavaVersion.VERSION_1_8"), Some(8));
        assert_eq!(gradle_java("// sourceCompatibility = 8\nsourceCompatibility = '17'"), Some(17));
        assert_eq!(gradle_java("kotlin { jvmToolchain(17) }"), Some(17));
        assert_eq!(gradle_java("sourceCompatibility = libs.versions.java.get()"), None);
        assert_eq!(maven_java("<properties><java.version>17</java.version></properties>"), Some(17));
        assert_eq!(
            maven_java("<java.version>${v}</java.version><maven.compiler.source>1.8</maven.compiler.source>"),
            Some(8)
        );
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
