//! 애플리케이션이 내보내는 글의 인코딩을 하나로 맞춘다.
//!
//! 글은 애플리케이션 → 빌드 도구 → 콘솔 → 화면을 지난다. 자바의 버전, 시스템의 언어, 빌드 설정에 따라 저마다
//! 다른 인코딩을 고르고, 한 곳만 어긋나도 한글이 깨진다. 그래서 띄울 때 모두에게 같은 것을 알려 준다.

use super::launch::{Launch, PlanError, Tool, script};
use super::{RunConfig, RunKind};
use crate::charset::{Charset, UTF_8, find};
use crate::project::Project;
use std::path::Path;

/// 고를 수 있는 인코딩: 이름, 덧붙이는 이름, Windows의 코드 페이지, 자바의 이름(Windows, 그 밖).
/// 웹에서 쓰이는 비율이 높은 것들이고, 한국어를 앞에 둔다. EUC-JP는 Windows의 콘솔이 다루지 못해 뺐다.
const ALL: [(&str, &str, u32, &str, &str); 7] = [
    ("UTF-8", "", 65001, "UTF-8", "UTF-8"),
    ("EUC-KR", "CP949", 949, "MS949", "EUC-KR"),
    ("Windows-1252", "ISO-8859-1", 1252, "windows-1252", "windows-1252"),
    ("Windows-1251", "CP1251", 1251, "windows-1251", "windows-1251"),
    ("Shift_JIS", "CP932", 932, "windows-31j", "Shift_JIS"),
    ("GBK", "CP936", 936, "GBK", "GBK"),
    ("Big5", "CP950", 950, "MS950", "Big5"),
];

/// 메뉴에 보일 이름과 그 인코딩
pub fn choices() -> impl Iterator<Item = (String, Charset)> {
    ALL.iter().filter_map(|(name, also, ..)| {
        let label = if also.is_empty() { name.to_string() } else { format!("{name} ({also})") };
        Some((label, find(name)?))
    })
}

fn known(e: Charset) -> Option<&'static (&'static str, &'static str, u32, &'static str, &'static str)> {
    ALL.iter().find(|a| find(a.0) == Some(e))
}

/// Windows 콘솔의 코드 페이지
pub fn code_page(e: Charset) -> Option<u32> {
    known(e).map(|a| a.2)
}

fn java_name(e: Charset) -> &'static str {
    known(e).map(|a| if cfg!(windows) { a.3 } else { a.4 }).unwrap_or(e.name())
}

/// 이 구성의 출력에 쓸 인코딩. 고른 것 → VM 옵션에 적힌 것 → 프로젝트의 인코딩 → UTF-8. IntelliJ와 같은 순서다.
pub fn charset_of(c: &RunConfig, chosen: Option<Charset>, project: Option<Charset>) -> Charset {
    let vm: &[String] = match &c.kind {
        RunKind::Main(m) => &m.vm,
        RunKind::Server(s) => &s.vm,
        RunKind::Test { vm, .. } => vm,
        _ => &[],
    };
    let written = || vm.iter().rev().find_map(|a| find(a.strip_prefix("-Dfile.encoding=")?));
    chosen.or_else(written).or(project).unwrap_or(UTF_8)
}

/// 모든 단계가 `e`로 쓰게 한다. IDE에서 가져온 설정을 넣은 다음에 부른다.
pub fn apply(l: &mut Launch, e: Charset, p: &Project, work: &Path) -> Result<(), PlanError> {
    let name = java_name(e);
    let option = |k: &str| format!("-D{k}.encoding={name}");
    // 앞의 둘은 자바 18까지, 뒤의 둘은 19부터 읽는다.
    let console = ["sun.stdout", "sun.stderr", "stdout", "stderr"].map(option);
    let all: Vec<String> = std::iter::once(option("file")).chain(console.clone()).collect();
    for s in &mut l.steps {
        match s.tool {
            Tool::Gradle => {
                // Gradle은 콘솔에 쓸 때도 자바의 기본 인코딩을 쓴다.
                add(&mut s.env, "GRADLE_OPTS", &all);
                s.env.push(("BEANLENS_OUT".into(), name.into()));
                // 그 탓에 인코딩을 적지 않은 빌드의 컴파일이 달라지면 안 된다.
                if !s.env.iter().any(|(k, _)| k == "BEANLENS_ENCODING") {
                    let source = if p.legacy { "EUC-KR" } else { "UTF-8" };
                    s.env.push(("BEANLENS_ENCODING".into(), source.into()));
                }
                if !s.argv.iter().any(|a| a == "--init-script") {
                    s.argv.extend(["--init-script".into(), script(work)?]);
                }
            }
            Tool::Maven => {
                add(&mut s.env, "MAVEN_OPTS", &console);
                // 따로 띄우는 자바에는 이 변수로만 확실히 닿는다. pom에 적힌 `jvmArguments`는 명령에서 바꿀 수 없다.
                if s.argv.iter().any(|a| !a.starts_with('-') && a.contains("spring-boot") && a.ends_with("run")) {
                    add(&mut s.env, "JAVA_TOOL_OPTIONS", &all);
                }
            }
            Tool::Server if s.env.iter().any(|(k, _)| k == "JAVA_OPTS") => {
                // 뒤에 적힌 것이 이긴다. 사용자의 옵션을 뒤에 둔다.
                for (_, v) in s.env.iter_mut().filter(|(k, _)| k == "JAVA_OPTS") {
                    *v = format!("{} {v}", all.join(" ")).trim_end().into();
                }
            }
            Tool::Server | Tool::None => drop(s.argv.splice(1..1, all.iter().cloned())),
        }
    }
    Ok(())
}

/// 이미 있는 값 뒤에 붙인다.
fn add(env: &mut Vec<(String, String)>, key: &str, options: &[String]) {
    let old = env.iter().rfind(|(k, _)| k == key).map(|(_, v)| v.clone()).or_else(|| std::env::var(key).ok());
    let all: Vec<String> = old.into_iter().chain(options.iter().cloned()).collect();
    env.push((key.into(), all.join(" ").trim().into()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::Step;

    #[test]
    fn every_choice_is_known_to_java_and_the_console() {
        let all: Vec<_> = choices().collect();
        assert_eq!(all.len(), ALL.len());
        assert_eq!(all[1].0, "EUC-KR (CP949)");
        for (label, e) in all {
            assert!(code_page(e).is_some(), "{label}");
            // 자바에 넘기는 이름도 같은 인코딩이어야 한다.
            for java in [known(e).unwrap().3, known(e).unwrap().4] {
                assert_eq!(find(java), Some(e), "{label} {java}");
            }
        }
    }

    #[test]
    fn follows_the_choice_then_the_vm_option_then_the_project() {
        let kr = find("EUC-KR");
        let mut c = RunConfig {
            name: "x".into(),
            origin: super::super::Origin::Source,
            kind: RunKind::Test { select: super::super::TestSelect::Package(String::new()), vm: vec![] },
            env: vec![],
            cwd: None,
            notes: vec![],
        };
        assert_eq!(charset_of(&c, None, None), UTF_8);
        assert_eq!(Some(charset_of(&c, None, kr)), kr);
        if let RunKind::Test { vm, .. } = &mut c.kind {
            vm.extend(["-Dfile.encoding=UTF-8".into(), "-Dfile.encoding=x-windows-949".into()]);
        }
        assert_eq!(Some(charset_of(&c, None, Some(UTF_8))), kr);
        assert_eq!(charset_of(&c, Some(UTF_8), None), UTF_8);
    }

    #[test]
    fn tells_every_program_on_the_way() {
        let d = tempfile::tempdir().unwrap();
        let step = |tool, argv: &[&str]| Step {
            tool,
            argv: argv.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        let mut server = step(Tool::Server, &["catalina.sh", "run"]);
        server.env.push(("JAVA_OPTS".into(), "-Dfile.encoding=MS949".into()));
        let mut l = Launch {
            steps: vec![
                step(Tool::Gradle, &["gradlew", "bootRun"]),
                step(Tool::Maven, &["mvn", "compile"]),
                step(Tool::Maven, &["mvn", "spring-boot:run"]),
                server,
                step(Tool::None, &["java", "-Dfile.encoding=MS949", "com.shop.App"]),
            ],
            about: vec![],
            browse: None,
            live: None,
        };
        apply(&mut l, UTF_8, &Project::default(), d.path()).unwrap();
        let env = |i: usize, k: &str| {
            let s: &Step = &l.steps[i];
            s.env.iter().rfind(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default()
        };
        assert!(env(0, "GRADLE_OPTS").ends_with("-Dstderr.encoding=UTF-8"));
        assert!(env(0, "GRADLE_OPTS").contains("-Dfile.encoding=UTF-8"));
        assert_eq!((env(0, "BEANLENS_OUT"), env(0, "BEANLENS_ENCODING")), ("UTF-8".into(), "UTF-8".into()));
        assert!(l.steps[0].argv.iter().any(|a| a == "--init-script"));
        // 컴파일의 기본 인코딩은 그대로 둔다.
        assert!(!env(1, "MAVEN_OPTS").contains("-Dfile.encoding") && !env(1, "MAVEN_OPTS").is_empty());
        assert!(!env(1, "JAVA_TOOL_OPTIONS").contains("-Dfile.encoding"));
        assert!(env(2, "JAVA_TOOL_OPTIONS").contains("-Dfile.encoding=UTF-8"));
        // 사용자의 옵션이 뒤에 있어야 이긴다.
        assert!(env(3, "JAVA_OPTS").starts_with("-Dfile.encoding=UTF-8"));
        assert!(env(3, "JAVA_OPTS").ends_with("-Dfile.encoding=MS949"));
        assert_eq!(l.steps[4].argv[1], "-Dfile.encoding=UTF-8");
        assert_eq!(l.steps[4].argv[6..], ["-Dfile.encoding=MS949", "com.shop.App"]);
    }
}
