//! 실행이 실패했을 때 출력에서 까닭을 찾는다. 확실한 말이 있을 때만 답한다.

use crate::project::{FileData, Project};
use crate::text::Lang;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Why {
    pub text: String,
    /// 컴파일 오류가 난 곳(프로젝트 안의 경로와 줄)
    pub at: Option<(String, u32)>,
    /// 다른 JDK를 고르면 풀릴 문제
    pub jdk: bool,
}

/// `out`은 터미널에 나온 글. 좁은 터미널에서 줄이 잘려 있어도 찾는다.
pub fn why(l: Lang, p: &Project, out: &str) -> Option<Why> {
    if let Some((path, line, message)) = compile_error(p, out) {
        let file = path.rsplit('/').next().unwrap_or(&path).to_string();
        let text = format!("{}  {file}:{line}  {message}", l.pick("컴파일 오류", "Compile error"));
        return Some(Why { text: text.trim_end().into(), at: Some((path, line)), jdk: false });
    }
    // 줄이 어디서 잘렸는지 모르므로 빈칸을 모두 빼고 견준다.
    let flat: String = out.chars().filter(|c| !c.is_whitespace()).collect();
    let has = |s: &str| flat.contains(&s.replace(' ', ""));
    let after = |s: &str, ok: fn(char) -> bool| -> Option<String> {
        let rest = &flat[flat.rfind(&s.replace(' ', ""))? + s.replace(' ', "").len()..];
        let v: String = rest.chars().take_while(|c| ok(*c)).collect();
        (!v.is_empty()).then_some(v)
    };
    let digit = |c: char| c.is_ascii_digit();
    let say = |text: String, jdk: bool| Some(Why { text, at: None, jdk });
    let ko = l == Lang::Ko;

    if has("JAVA_HOME is not set") || has("Unable to locate a Java Runtime") {
        return say(l.pick("자바(JDK)를 찾지 못했습니다", "Java (JDK) was not found").into(), true);
    }
    if has("JAVA_HOME is set to an invalid directory") || has("JAVA_HOME environment variable is not defined correctly")
    {
        return say(
            l.pick("JAVA_HOME이 없는 폴더를 가리킵니다", "JAVA_HOME points to a folder that does not exist").into(),
            true,
        );
    }
    let least = after("Gradle requires JVM ", digit).or_else(|| after("requires at least JVM runtime version ", digit));
    if let Some(v) = least {
        return say(
            if ko {
                format!("JDK {v} 이상으로 실행해야 합니다")
            } else {
                format!("This build needs JDK {v} or later")
            },
            true,
        );
    }
    if let Some(v) = after("Unsupported class file major version ", digit).and_then(|v| v.parse::<u32>().ok()) {
        let v = v.saturating_sub(44);
        return say(
            if ko {
                format!("이 빌드 도구는 JDK {v}에서 실행할 수 없습니다. 더 낮은 JDK를 고르세요")
            } else {
                format!("This build tool cannot run on JDK {v}. Pick an older JDK")
            },
            true,
        );
    }
    let missing = after("invalid source release: ", digit)
        .or_else(|| after("invalid target release: ", digit))
        .or_else(|| after("잘못된 소스 릴리스: ", digit))
        .or_else(|| after("잘못된 대상 릴리스: ", digit))
        .or_else(|| {
            let i = has("Cannot find a Java installation") || has("No matching toolchains found");
            i.then(|| after("languageVersion=", digit)).flatten()
        })
        .or_else(|| {
            let v = after("release version ", digit)?;
            has(&format!("release version {v} not supported")).then_some(v)
        });
    if let Some(v) = missing {
        return say(
            if ko {
                format!("이 프로젝트에는 JDK {v} 이상이 필요합니다")
            } else {
                format!("This project needs JDK {v} or later")
            },
            true,
        );
    }
    // 새 Gradle은 스스로 말한다.
    let no_program = has("The configured executable does not exist").then_some(2);
    let no_program = no_program.or_else(|| (has("Working directory '") && has("' does not exist.")).then_some(267));
    if let Some(n) = no_program.or_else(|| after("beanlens: start error ", digit)?.parse::<u32>().ok())
        && let Some((text, jdk)) = start_error(l, n)
    {
        return say(text.into(), jdk);
    }
    if has("was already in use") || has("Address already in use") || has("BindException") {
        let port = flat
            .find("wasalreadyinuse")
            .map(|i| flat[..i].chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>())
            .map(|v| v.into_iter().rev().collect::<String>())
            .filter(|v| !v.is_empty());
        let which = port.map(|p| format!(" {p}")).unwrap_or_default();
        return say(
            if ko {
                format!("포트{which}을 이미 다른 프로그램이 쓰고 있습니다. 먼저 띄운 애플리케이션을 끄세요")
            } else {
                format!("Port{which} is already in use. Stop the other application first")
            },
            false,
        );
    }
    let rules: &[(&[&str], &str, &str)] = &[
        (
            &["Failed to configure a DataSource"],
            "DB 접속 설정(spring.datasource)이 없습니다. 프로필이 맞는지 확인하세요",
            "No database settings (spring.datasource). Check the active profile",
        ),
        (
            &[
                "Communications link failure",
                "Connection to localhost",
                "HikariPool-1 - Exception during pool initialization",
            ],
            "DB에 연결하지 못했습니다. DB가 떠 있는지, 접속 정보가 맞는지 확인하세요",
            "Could not connect to the database. Check that it is running and the settings are right",
        ),
        (
            &["Could not resolve placeholder"],
            "설정 값이 빠져 있습니다. 환경 변수나 프로필을 확인하세요",
            "A configuration value is missing. Check environment variables and profiles",
        ),
        (
            &["ClassNotFoundException", "Could not find or load main class"],
            "main 클래스를 찾지 못했습니다",
            "The main class was not found",
        ),
        (
            &[
                "was not found in any of the following sources",
                "Unable to tunnel through proxy",
                "UnknownHostException",
                "Could not GET",
                "Could not transfer artifact",
            ],
            "필요한 파일을 내려받지 못했습니다. 인터넷이나 사내 프록시 설정을 확인하세요",
            "A download failed. Check the network or proxy settings",
        ),
        (
            &["Unable to access jarfile"],
            "빌드 래퍼 파일(gradle-wrapper.jar)을 열지 못했습니다. 저장소에서 빠졌거나, 이 Windows가 폴더 이름의 글자를 읽지 못합니다",
            "gradle-wrapper.jar could not be opened. It is missing, or Windows cannot read a character in the folder name",
        ),
        (
            &["APPLICATION FAILED TO START"],
            "애플리케이션이 시작하다 멈췄습니다. 출력의 Description을 확인하세요",
            "The application failed to start. See Description in the output",
        ),
    ];
    match rules.iter().find(|(k, ..)| k.iter().any(|k| has(k))) {
        Some(hit) => say(l.pick(hit.1, hit.2).into(), false),
        None => say(tool_says(out)?, false),
    }
}

/// 운영체제가 자바를 띄우지 못한 까닭. 번호는 Windows의 것이고 `run.gradle`이 적는다.
fn start_error(l: Lang, code: u32) -> Option<(&'static str, bool)> {
    Some(match code {
        2 | 3 => (l.pick("고른 JDK에 java 실행 파일이 없습니다", "The chosen JDK has no java program"), true),
        5 | 1260 => (
            l.pick(
                "Windows나 보안 프로그램이 이 JDK의 실행을 막았습니다. 다른 JDK를 고르거나 보안 프로그램의 차단 목록을 확인하세요",
                "Windows or security software blocked this JDK. Pick another JDK or check what was blocked",
            ),
            true,
        ),
        193 | 216 => (
            l.pick("고른 JDK가 이 컴퓨터용이 아닙니다", "The chosen JDK is not built for this computer"),
            true,
        ),
        206 | 87 => (
            l.pick(
                "실행 명령이 Windows의 길이 제한을 넘었습니다. 실행 구성의 VM 옵션과 인자를 줄이세요",
                "The command is longer than Windows allows. Shorten the VM options or arguments",
            ),
            false,
        ),
        267 => (
            l.pick(
                "실행 구성의 작업 폴더가 없습니다. IDE의 실행 구성에서 작업 폴더(Working directory)를 확인하세요",
                "The working folder does not exist. Check the working directory of the run configuration in your IDE",
            ),
            false,
        ),
        740 => (l.pick("이 JDK는 관리자 권한이 있어야 실행됩니다", "This JDK needs administrator rights"), true),
        8 | 14 | 1455 => (
            l.pick(
                "메모리가 모자라 자바를 띄우지 못했습니다. 다른 프로그램을 끄고 다시 실행하세요",
                "Not enough memory to start Java. Close other programs and try again",
            ),
            false,
        ),
        _ => return None,
    })
}

/// 아는 까닭이 아니면 빌드 도구가 적은 말을 그대로 옮긴다.
fn tool_says(out: &str) -> Option<String> {
    let text = match out.rsplit_once("* What went wrong:") {
        Some((_, rest)) => {
            let lines = rest.lines().map(str::trim).skip_while(|l| l.is_empty()).take_while(|l| !l.is_empty());
            let said = lines.take(4).collect::<Vec<_>>().join(" ");
            // Gradle이 숨긴 까닭을 알면 함께 보여준다.
            let hidden = out.lines().find_map(|l| l.trim().strip_prefix("beanlens: start error ")?.split_once(". "));
            hidden.map(|(_, why)| format!("{said}  ({})", why.trim())).unwrap_or(said)
        }
        None => {
            // 첫 줄이 까닭이고, 뒤는 도움말이다.
            let l = out.lines().find_map(|l| l.trim().strip_prefix("[ERROR] ").filter(|l| !l.trim().is_empty()))?;
            l.trim().to_string()
        }
    };
    let short: String = text.chars().take(300).collect();
    (!short.is_empty()).then_some(if short.len() < text.len() { format!("{short}…") } else { short })
}

/// `program`을 띄우지도 못했을 때. 이름만 적힌 것은 프로젝트에 래퍼가 없어 컴퓨터에 설치된 것을 찾은 것이다.
pub fn not_started(l: Lang, program: &str) -> Option<String> {
    let tool = [("gradle", "Gradle", "gradlew"), ("mvn", "Maven", "mvnw")].into_iter().find(|t| program == t.0)?;
    Some(match l {
        Lang::Ko => format!("프로젝트에 {} 파일이 없고 이 컴퓨터에 {}도 설치되어 있지 않습니다", tool.2, tool.1),
        Lang::En => format!("The project has no {} and {} is not installed on this computer", tool.2, tool.1),
    })
}

/// 처음 나온 컴파일 오류: (프로젝트 안의 경로, 줄, 설명)
fn compile_error(p: &Project, out: &str) -> Option<(String, u32, String)> {
    for line in out.lines() {
        let l = line.trim();
        let kotlin = l.strip_prefix("e: ").map(|l| l.trim_start_matches("file://"));
        let maven = l.strip_prefix("[ERROR] ");
        let javac = l.contains(": error: ") || l.contains(": 오류: ");
        if kotlin.is_none() && maven.is_none() && !javac {
            continue;
        }
        let l = kotlin.or(maven).unwrap_or(l);
        for ext in [".java:", ".kt:"] {
            let Some((a, b)) = l.split_once(ext) else { continue };
            // `12: error: …`, `12:5 …`, `[12,5] …`
            let b = b.trim_start_matches('[');
            let n: String = b.chars().take_while(|c| c.is_ascii_digit()).collect();
            let Ok(no) = n.parse::<u32>() else { continue };
            let rest = b[n.len()..].trim_start_matches(|c: char| c.is_ascii_digit() || " :,]".contains(c));
            let rest = rest.trim_start_matches("error:").trim_start_matches("오류:").trim();
            let full = format!("{a}{}", ext.trim_end_matches(':')).replace('\\', "/");
            let hit = p
                .files
                .iter()
                .filter(|f| matches!(f.data, FileData::Source(..)))
                .find(|f| full == f.path || full.ends_with(&format!("/{}", f.path)))?;
            return Some((hit.path.clone(), no, rest.to_string()));
        }
    }
    None
}

/// 로그 한 줄이 가리키는 소스: `at com.shop.A.b(A.java:12)`, `/w/src/…/A.java:12: error`.
/// 같은 이름의 파일이 여럿이고 어느 것인지 알 수 없으면 답하지 않는다.
pub fn source_at(p: &Project, line: &str) -> Option<(String, u32)> {
    let word = |c: char| c.is_alphanumeric() || "_$-".contains(c);
    [".java:", ".kt:"].into_iter().find_map(|ext| {
        let (a, b) = line.split_once(ext)?;
        let b = b.trim_start_matches('[');
        let no = b[..b.find(|c: char| !c.is_ascii_digit()).unwrap_or(b.len())].parse().ok()?;
        let before = a.trim_end_matches(word);
        let file = format!("{}{}", &a[before.len()..], ext.trim_end_matches(':'));
        let full = format!("{before}{file}").replace('\\', "/");
        // 앞에 붙은 로더와 모듈의 이름(`app//`)은 뺀다.
        let owner = before.strip_suffix('(').and_then(|q| q.rsplit(|c: char| c.is_whitespace() || c == '/').next());
        let hits: Vec<&str> = p
            .files
            .iter()
            .filter(|f| match &f.data {
                FileData::Source(_, s) if f.path.rsplit('/').next() == Some(&file) => match owner {
                    Some(o) => o.strip_prefix(&s.package).is_some_and(|r| r.starts_with('.')),
                    None => !before.ends_with(['/', '\\']) || full.ends_with(&f.path),
                },
                _ => false,
            })
            .map(|f| f.path.as_str())
            .collect();
        match hits[..] {
            [one] => Some((one.to_string(), no)),
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn shop() -> Project {
        Project::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shop")).unwrap()
    }

    #[test]
    fn explains_common_failures() {
        let p = shop();
        let w = |s: &str| why(Lang::Ko, &p, s);
        // 좁은 터미널에서 잘린 글
        let t = w("ERROR: JAVA_HOME is not set and no 'java\n' command could be found in your PATH.").unwrap();
        assert!(t.jdk && t.text.contains("찾지 못했습니다"), "{t:?}");
        let t =
            w("Gradle requires JVM 17 or later to run. Your build is currently configured to us\ne JVM 8.").unwrap();
        assert!(t.jdk && t.text.contains("JDK 17"), "{t:?}");
        assert!(w("Unsupported class file major version 69").unwrap().text.contains("JDK 25"));
        assert!(w("error: release version 21 not supported").unwrap().text.contains("21"));
        assert!(w("Web server failed to start. Port 8080 was already in use.").unwrap().text.contains("포트 8080"));
        assert!(w("Description:\nFailed to configure a DataSource: 'url'").unwrap().text.contains("DB"));
        assert_eq!(w("Process finished with exit value 1"), None);
        let gradle = "* What went wrong:\nExecution failed for task ':beanlensRun'.\n> A problem occurred starting process 'command 'C:\\j\\java.exe''\n\n* Try:";
        let t = w(&format!(
            "beanlens: start error 267. CreateProcess error=267, 디렉터리 이름이 올\n바르지 않습니다\n{gradle}"
        ));
        assert!(t.unwrap().text.contains("작업 폴더가 없습니다"));
        let t = w(&format!("beanlens: start error 9999. CreateProcess error=9999, 모름\n{gradle}")).unwrap();
        assert!(t.text.contains("java.exe") && t.text.ends_with("(CreateProcess error=9999, 모름)"), "{t:?}");
        let t = w("FAILURE: Build failed\n\n* What went wrong:\nTask 'x' not found\nin root project.\n\n* Try:\n> Run")
            .unwrap();
        assert_eq!(t.text, "Task 'x' not found in root project.");
        assert_eq!(
            w("[INFO] a\n[ERROR] Unknown lifecycle phase \"x\".\n[ERROR] help").unwrap().text,
            "Unknown lifecycle phase \"x\"."
        );
    }

    #[test]
    fn a_log_line_leads_to_the_source() {
        let p = shop();
        let f = "src/main/java/com/shop/order/OrderServiceImpl.java";
        let at = |s: &str| source_at(&p, s);
        let hit = |n| Some((f.to_string(), n));
        assert_eq!(at("\tat com.shop.order.OrderServiceImpl.place(OrderServiceImpl.java:31) ~[main/:na]"), hit(31));
        assert_eq!(at("at app//com.shop.order.OrderServiceImpl$1.run(OrderServiceImpl.java:7)"), hit(7));
        assert_eq!(at(&format!("C:\\w\\{}:12: error: x", f.replace('/', "\\"))), hit(12));
        assert_eq!(at("주문 실패 OrderServiceImpl.java:9"), hit(9));
        // 라이브러리의 줄과, 이름만 같은 다른 패키지의 파일
        assert_eq!(at("at org.apache.catalina.core.StandardWrapper.invoke(StandardWrapper.java:12)"), None);
        assert_eq!(at("at com.other.OrderServiceImpl.place(OrderServiceImpl.java:31)"), None);
        assert_eq!(at("INFO 주문 확인"), None);
    }

    #[test]
    fn finds_the_first_compile_error() {
        let p = shop();
        let f = "src/main/java/com/shop/order/OrderServiceImpl.java";
        let at = |s: String| why(Lang::Ko, &p, &s).unwrap();
        let t = at(format!(
            "> Task :compileJava\nC:\\work\\shop\\{}:12: error: cannot find symbol\n",
            f.replace('/', "\\")
        ));
        assert_eq!(
            (t.at, t.text.as_str()),
            (Some((f.into(), 12)), "컴파일 오류  OrderServiceImpl.java:12  cannot find symbol")
        );
        assert_eq!(at(format!("[ERROR] /w/{f}:[7,20] ';' expected")).at, Some((f.into(), 7)));
        let k = "src/main/kotlin/com/shop/coupon/Coupon.kt";
        let t = at(format!("e: file:///w/{k}:9:5 Unresolved reference: x"));
        assert_eq!((t.at, t.text.ends_with("Unresolved reference: x")), (Some((k.into(), 9)), true));
    }
}
