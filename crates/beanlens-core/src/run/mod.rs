//! 실행 구성. IntelliJ·Eclipse의 설정과 소스에서 찾아 하나의 모양으로 만든다.
//!
//! 읽기만 하고 아무것도 실행하지 않는다. 실행할 명령은 [`plan`]이 만든다.

mod eclipse;
pub mod ide;
mod intellij;
pub mod java;
pub mod jdk;
mod launch;
pub mod output;
pub mod server;
pub mod why;
pub(crate) mod workspace;
pub(crate) mod xml;

pub use launch::{Fill, Launch, Live, Part, PlanError, Step, Tool, error, note, plan};

use crate::facts::SourceFacts;
use crate::index::Index;
use crate::parse::config;
use crate::project::{FileData, Project, module_of};
use std::path::{Path, PathBuf};

/// 어디에서 온 구성인가
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    IntelliJ,
    Eclipse,
    /// 소스에서 찾은 main 클래스
    Source,
}

impl Origin {
    pub fn label(self) -> Option<&'static str> {
        match self {
            Origin::IntelliJ => Some("IntelliJ"),
            Origin::Eclipse => Some("Eclipse"),
            Origin::Source => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunConfig {
    pub name: String,
    pub origin: Origin,
    pub kind: RunKind,
    /// 값에는 비밀번호가 들어 있을 수 있다. 화면이나 파일에 적지 않는다
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
    pub notes: Vec<RunNote>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RunKind {
    Main(MainClass),
    Gradle {
        tasks: Vec<String>,
    },
    Maven {
        goals: Vec<String>,
    },
    Test {
        select: TestSelect,
        vm: Vec<String>,
    },
    /// 떠 있는 JVM에 디버거를 붙인다
    Attach {
        host: String,
        port: u16,
    },
    /// 웹 애플리케이션을 톰캣에 올려 실행한다
    Server(server::Server),
    /// 옮길 수 없는 종류. 원래 종류의 이름을 담는다
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MainClass {
    /// JVM이 쓰는 이름. 중첩 클래스는 `$`로 잇는다
    pub class: String,
    pub vm: Vec<String>,
    pub args: Vec<String>,
    /// 쓸 JDK의 폴더
    pub java_home: Option<PathBuf>,
    pub boot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestSelect {
    Class(Vec<String>),
    Method { class: String, method: String },
    Package(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunNote {
    /// 이 프로그램에서는 알 수 없는 변수
    UnknownVariable(String),
    /// 이름만 적힌 JDK라 찾을 수 없다. 지금 환경의 JDK를 쓴다
    NamedJdk(String),
    /// Gradle·Maven 자신에게 주는 VM 옵션
    BuildToolVmOptions,
    /// 실행하기 전에 하라고 적어 둔 일
    BeforeLaunch(String),
    /// 읽지 못했거나 옮길 수 없는 설정
    NotApplied(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunConfigs {
    pub configs: Vec<RunConfig>,
    /// IDE에서 마지막으로 골라 둔 구성
    pub selected: Option<usize>,
}

/// 구성을 모두 찾는다. 읽을 수 없는 파일은 건너뛴다. `chosen`이 있으면 그 IDE의 것만 쓴다.
pub fn find(p: &Project, ix: &Index, chosen: Option<&ide::Options>) -> RunConfigs {
    let wanted = |o: Origin| chosen.is_none_or(|c| c.configs && c.ide.origin() == o);
    let (mut configs, mut selected) = (vec![], None);
    if wanted(Origin::IntelliJ) {
        for d in intellij_roots(p) {
            let (c, s) = intellij::read(&d);
            configs.extend(
                c.into_iter().filter(|c| !configs.iter().any(|o: &RunConfig| o.name == c.name)).collect::<Vec<_>>(),
            );
            selected = selected.or(s);
        }
    }
    if wanted(Origin::Eclipse) {
        configs.extend(eclipse::read(p));
    }
    let selected = selected.and_then(|(kind, name)| {
        let hit = |c: &RunConfig| c.origin == Origin::IntelliJ && c.name == name;
        // `Spring Boot.shop`처럼 종류가 앞에 붙는다. 이름이 겹치면 종류까지 본다.
        let same_kind = |c: &RunConfig| match &c.kind {
            RunKind::Main(m) => (kind == "Spring Boot") == m.boot,
            RunKind::Gradle { .. } => kind == "Gradle",
            RunKind::Maven { .. } => kind == "Maven",
            RunKind::Test { .. } => kind == "JUnit",
            _ => false,
        };
        configs.iter().position(|c| hit(c) && same_kind(c)).or_else(|| configs.iter().position(hit))
    });
    let webs = server::web_modules(p);
    for c in &mut configs {
        if let RunKind::Server(s) = &mut c.kind {
            server::bind(p, &webs, s);
        }
    }
    let boots = boot_mains(ix);
    let boot_modules: Vec<String> = boots.iter().filter_map(|c| locate(p, c)).map(|f| f.module.to_string()).collect();
    // war는 톰캣에 올려야 실행된다. 스스로 뜨는 Spring Boot와, IDE에 이미 구성이 있는 것은 뺀다.
    for w in webs.iter().filter(|w| !boot_modules.contains(&w.module)) {
        let known = |c: &RunConfig| matches!(&c.kind, RunKind::Server(s) if s.apps.iter().any(|a| a.module.as_ref() == Some(&w.module)));
        if !configs.iter().any(known) {
            let app = server::App { name: w.name.clone(), module: Some(w.module.clone()), ..Default::default() };
            configs.push(RunConfig {
                name: format!("{} (Tomcat)", w.name),
                origin: Origin::Source,
                kind: RunKind::Server(server::Server { apps: vec![app], ..Default::default() }),
                env: vec![],
                cwd: None,
                notes: vec![],
            });
        }
    }
    for class in boots {
        let known = configs.iter().any(|c| matches!(&c.kind, RunKind::Main(m) if m.class == class));
        if !known {
            let simple = class.rsplit(['.', '$']).next().unwrap_or(&class);
            configs.push(RunConfig {
                name: simple.strip_suffix("Kt").unwrap_or(simple).to_string(),
                origin: Origin::Source,
                kind: RunKind::Main(MainClass { class, boot: true, ..Default::default() }),
                env: vec![],
                cwd: None,
                notes: vec![],
            });
        }
    }
    // 골라 둔 것이 여기서 실행할 수 없는 종류면 실행할 수 있는 것을 대신 고른다.
    // 톰캣에 올리게 해 둔 것이 Spring Boot면 스스로 뜨는 쪽을 고른다.
    let runnable = |i: &usize| match &configs[*i].kind {
        RunKind::Unsupported(_) => false,
        RunKind::Server(s) => !s.apps.iter().all(|a| a.module.as_ref().is_some_and(|m| boot_modules.contains(m))),
        _ => true,
    };
    let selected = selected
        .filter(runnable)
        .or_else(|| configs.iter().position(|c| matches!(&c.kind, RunKind::Main(m) if m.boot)))
        .or_else(|| configs.iter().position(|c| !matches!(c.kind, RunKind::Unsupported(_))))
        .or(selected);
    RunConfigs { configs, selected }
}

/// `.idea`가 있는 폴더들. 보통은 프로젝트 폴더 하나지만, 모듈이나 바깥 폴더를 열었을 수도 있다.
fn intellij_roots(p: &Project) -> Vec<PathBuf> {
    let mut out = vec![];
    for m in std::iter::once(String::new()).chain(p.modules()) {
        if let Some(d) = java::idea_dir(&p.dir_of(&m), &p.root)
            && !out.contains(&d)
        {
            out.push(d);
        }
    }
    // 공유한 구성만 있고 `.idea`는 없는 프로젝트
    if !out.contains(&p.root) {
        out.push(p.root.clone());
    }
    out
}

/// `@SpringBootApplication`이 붙은 타입의 main. Kotlin은 파일의 최상위 `main`일 수 있다.
fn boot_mains(ix: &Index) -> Vec<String> {
    let mut out = vec![];
    for (t, node) in ix.types.pairs() {
        if ix.annotated(t, "SpringBootApplication") || ix.annotated(t, "EnableAutoConfiguration") {
            let s = ix.src(node.file);
            let name = &ix.ty(t).name;
            let main = s.types.iter().find(|x| {
                let own = x.name == *name || x.name == format!("{name}.Companion");
                (own || x.name.ends_with("Kt")) && x.methods.iter().any(|m| m.name == "main" && m.has_body)
            });
            if let Some(m) = main {
                out.push(jvm_name(s, m.name.trim_end_matches(".Companion")));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// 이 소스 파일에서 바로 실행할 수 있는 것: main 클래스나 테스트 클래스
pub fn of_file(p: &Project, c: &RunConfigs, path: &str) -> Option<RunConfig> {
    let f = p.files.iter().find(|f| f.path == path)?;
    let FileData::Source(_, s) = &f.data else { return None };
    if !f.is_test {
        let own = |c: &&RunConfig| matches!(&c.kind, RunKind::Main(m) if s.types.iter().any(|t| jvm_name(s, &t.name) == m.class));
        return c.configs.iter().find(own).cloned();
    }
    let test = |a: &crate::facts::Annotation| {
        matches!(a.simple(), "Test" | "ParameterizedTest" | "RepeatedTest" | "TestFactory" | "ArchTest")
    };
    let t = s.types.iter().find(|t| {
        !t.is_abstract
            && !t.name.contains('.')
            && s.types.iter().any(|x| {
                // `@Nested`에만 테스트가 있어도 바깥 클래스를 실행한다.
                (x.name == t.name || x.name.starts_with(&format!("{}.", t.name)))
                    && x.methods.iter().any(|m| m.annotations.iter().any(test))
            })
    })?;
    Some(RunConfig {
        name: t.name.clone(),
        origin: Origin::Source,
        kind: RunKind::Test { select: TestSelect::Class(vec![jvm_name(s, &t.name)]), vm: vec![] },
        env: vec![],
        cwd: None,
        notes: vec![],
    })
}

fn jvm_name(s: &SourceFacts, ty: &str) -> String {
    let ty = ty.replace('.', "$");
    if s.package.is_empty() { ty } else { format!("{}.{ty}", s.package) }
}

/// main 클래스가 있는 파일
pub(crate) struct Found<'a> {
    pub module: &'a str,
    pub is_test: bool,
}

pub(crate) fn locate<'a>(p: &'a Project, class: &str) -> Option<Found<'a>> {
    // 테스트보다 본 소스를 먼저 본다.
    [false, true].into_iter().find_map(|test| {
        p.files.iter().filter(|f| f.is_test == test).find_map(|f| match &f.data {
            FileData::Source(_, s) => s
                .types
                .iter()
                .any(|t| jvm_name(s, &t.name) == class)
                .then(|| Found { module: module_of(&f.path), is_test: f.is_test }),
            _ => None,
        })
    })
}

/// 공백으로 나누고 따옴표 안은 하나로 본다. IDE의 입력 칸과 같은 규칙이다.
pub(crate) fn split_args(s: &str, single_quotes: bool) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let (mut quote, mut any) = (None, false);
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match (quote, c) {
            (_, '\\') if it.peek() == Some(&'"') => cur.push(it.next().unwrap_or('"')),
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"') => (quote, any) = (Some('"'), true),
            (None, '\'') if single_quotes => (quote, any) = (Some('\''), true),
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `-Ddb.password=1234` → `-Ddb.password=***`
pub fn mask(arg: &str) -> String {
    match arg.split_once('=') {
        Some((k, v)) if !v.is_empty() && config::is_secret(k.trim_start_matches("-D").trim_start_matches('-')) => {
            format!("{k}=***")
        }
        _ => arg.to_string(),
    }
}

/// 사람에게 보여줄 명령. 비밀 값은 가리고, 그대로 붙여 넣을 수 있게 따옴표를 붙인다.
pub fn command_line(argv: &[String]) -> String {
    argv.iter()
        .map(|a| {
            let a = mask(a);
            let plain = |c: char| c.is_alphanumeric() || "-_./:=,@%+\\".contains(c);
            if !a.is_empty() && a.chars().all(plain) { a } else { format!("'{}'", a.replace('\'', "'\\''")) }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 설정 파일은 크지 않다. 비정상으로 큰 파일은 읽지 않는다.
fn read_small(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    (m.is_file() && m.len() <= 8 * 1024 * 1024).then(|| crate::project::read_lossy(p)).flatten()
}

fn files_in(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(ext)))
        .collect();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_like_an_ide() {
        assert_eq!(split_args(r#"-Xmx1g  -Da="x y" "" --q=\"z\""#, false), ["-Xmx1g", "-Da=x y", "", "--q=\"z\""]);
        assert_eq!(split_args("-Dp=C:\\dir 'a b'", false), ["-Dp=C:\\dir", "'a", "b'"]);
        assert_eq!(split_args("'a b'\n-c", true), ["a b", "-c"]);
    }

    #[test]
    fn hides_secrets_in_options() {
        assert_eq!(mask("-Ddb.password=1234"), "-Ddb.password=***");
        assert_eq!(mask("--spring.datasource.password=a=b"), "--spring.datasource.password=***");
        assert_eq!(mask("-Xmx512m"), "-Xmx512m");
        let argv = ["mvn", "-Dtest=a b", "-Ddb.password=x", "it's"].map(String::from);
        assert_eq!(command_line(&argv), "mvn '-Dtest=a b' '-Ddb.password=***' 'it'\\''s'");
        assert_eq!(mask("--server.port=0"), "--server.port=0");
    }
}
