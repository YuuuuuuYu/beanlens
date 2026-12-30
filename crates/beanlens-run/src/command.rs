//! 프로그램을 가짜 터미널에서 띄울 명령으로 바꾼다.

use crate::JobSpec;
use portable_pty::CommandBuilder;
use std::path::{Path, PathBuf};

/// Windows에서 셸에 명령을 넘기는 변수
const COMMAND: &str = "BEANLENS_COMMAND";

/// 시작하지 못한 까닭
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    NoProgram,
    NoFolder(PathBuf),
    /// 앞 단계가 웹 애플리케이션을 만들지 않았다
    NoWar(PathBuf),
    File(PathBuf, String),
    /// 이 프로그램을 띄우지 못했다
    Program(String, String),
    /// 운영체제가 알려 준 까닭
    System(String),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoProgram => write!(f, "no program to run"),
            Self::NoFolder(p) => write!(f, "{}: no such folder", p.display()),
            Self::NoWar(p) => write!(f, "{}: no war was built", p.display()),
            Self::File(p, e) => write!(f, "{}: {e}", p.display()),
            Self::Program(p, e) => write!(f, "{p}: {e}"),
            Self::System(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for StartError {}

impl StartError {
    pub(crate) fn system(e: impl std::fmt::Display) -> Self {
        Self::System(e.to_string())
    }

    fn file(p: &Path) -> impl Fn(std::io::Error) -> Self + '_ {
        move |e| Self::File(p.to_path_buf(), e.to_string())
    }
}

/// 셸을 거치지 않고 직접 실행하는 프로그램 하나
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    /// 값은 실행하는 프로세스에만 넘긴다
    pub env: Vec<(String, String)>,
    /// `CLASSPATH`에 넣을 폴더
    pub classpath: Vec<PathBuf>,
    /// 앞 단계가 적어 둔 클래스패스 파일. 읽은 뒤에 지운다
    pub classpath_files: Vec<PathBuf>,
    /// 앞 단계가 만든 웹 애플리케이션의 자리를 적어 넣을 파일들
    pub fill: Vec<Fill>,
}

/// `file`에 적힌 `token`을, `target` 안에 만들어진 웹 애플리케이션의 경로로 바꾼다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fill {
    pub file: PathBuf,
    pub token: String,
    pub target: PathBuf,
}

/// Windows에서 이름만 적힌 프로그램의 실제 파일. Gradle과 Maven의 `bin`에는 확장자 없는 유닉스용
/// 스크립트가 함께 있어서, 이름이 똑같은 파일부터 찾으면 실행할 수 없는 것을 집는다.
fn windows_program(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    if name.contains(['/', '\\', '.']) {
        return None;
    }
    std::env::split_paths(path)
        .flat_map(|d| ["exe", "cmd", "bat", "com"].map(|e| d.join(format!("{name}.{e}"))))
        .find(|f| f.is_file())
}

/// 배치 파일을 부르는 한 줄. cmd는 따옴표가 여럿이면 맨 앞과 맨 뒤의 것을 떼어 버려서, 프로그램과
/// 인자에 모두 빈칸이 있으면 경로가 중간에서 잘린다. 변수에 담아 넘기면 떼지 않는다.
fn batch_line(argv: &[String]) -> String {
    let quote = |a: &String| {
        let plain = |c: char| c.is_alphanumeric() || "-_./\\:@+~*#$".contains(c);
        if !a.is_empty() && a.chars().all(plain) { a.clone() } else { format!("\"{}\"", a.replace('"', "\\\"")) }
    };
    argv.iter().map(quote).collect::<Vec<_>>().join(" ")
}

/// 배치 파일이 아닌 프로그램을 cmd에서 부르는 한 줄. 인자는 프로그램이 풀 따옴표로 감싸고, cmd가 읽는 글자는
/// 모두 `^`로 막는다.
fn program_line(argv: &[String]) -> String {
    let mut out = format!("\"{}\"", argv[0]);
    for a in &argv[1..] {
        let mut q = String::new();
        let mut slashes = 0;
        for c in a.chars() {
            // 따옴표 앞의 `\`만 두 배로 적는다.
            match c {
                '\\' => slashes += 1,
                '"' => q.push_str(&"\\".repeat(slashes * 2 + 1)),
                _ => q.push_str(&"\\".repeat(slashes)),
            }
            if c != '\\' {
                slashes = 0;
                q.push(c);
            }
        }
        let plain = !a.is_empty() && !a.contains([' ', '\t', '"']);
        q.push_str(&"\\".repeat(if plain { slashes } else { slashes * 2 }));
        let q = if plain { q } else { format!("\"{q}\"") };
        out.push(' ');
        for c in q.chars() {
            if "()%!^\"<>&|".contains(c) {
                out.push('^');
            }
            out.push(c);
        }
    }
    out
}

fn is_batch(program: &str) -> bool {
    let p = program.to_ascii_lowercase();
    p.ends_with(".bat") || p.ends_with(".cmd")
}

fn step_command(s: &Step, code_page: Option<u32>) -> Result<CommandBuilder, StartError> {
    let mut argv = s.argv.clone();
    let program = argv.first_mut().ok_or(StartError::NoProgram)?;
    let mut c = CommandBuilder::new(&*program);
    for (k, v) in &s.env {
        c.env(k, v);
    }
    if cfg!(windows) {
        if let Some(p) = c.get_env("PATH").and_then(|path| windows_program(program, path)) {
            *program = p.to_string_lossy().into_owned();
        }
        let line = match (is_batch(program), code_page) {
            (true, _) => Some(batch_line(&argv)),
            // cmd의 한 줄은 8,191자까지다. 넘으면 코드 페이지를 포기하고 바로 부른다.
            (false, Some(_)) => Some(program_line(&argv)).filter(|l| l.len() < 8000),
            _ => None,
        };
        if let Some(l) = line {
            c.env(COMMAND, l);
            let first = code_page.map(|n| format!("chcp {n}>nul&")).unwrap_or_default();
            argv = ["cmd.exe", "/D", "/C", &format!("{first}%{COMMAND}%")].map(String::from).to_vec();
        }
        c.get_argv_mut()[0] = argv[0].clone().into();
    }
    c.args(&argv[1..]);
    for f in &s.fill {
        let app = built_web(&f.target).ok_or_else(|| StartError::NoWar(f.target.clone()))?;
        let app = app.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
        let write = |t: String| std::fs::write(&f.file, t.replace(&f.token, &app));
        std::fs::read_to_string(&f.file).and_then(write).map_err(StartError::file(&f.file))?;
    }
    let mut parts: Vec<String> = s.classpath.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    for f in &s.classpath_files {
        let read = std::fs::read_to_string(f).map_err(StartError::file(f))?;
        let _ = std::fs::remove_file(f);
        parts.extend(Some(read.trim().to_string()).filter(|t| !t.is_empty()));
    }
    if !parts.is_empty() {
        let mut all = parts.join(if cfg!(windows) { ";" } else { ":" });
        // Windows의 환경 변수 하나는 32,767자까지다.
        if let Some(f) = s.classpath_files.first().filter(|_| cfg!(windows) && all.len() > 30_000) {
            let jar = f.with_extension("jar");
            classpath_jar(&all.split(';').collect::<Vec<_>>(), &jar).map_err(StartError::file(&jar))?;
            all = jar.to_string_lossy().into_owned();
        }
        c.env("CLASSPATH", all);
    }
    Ok(c)
}

/// 방금 만든 웹 애플리케이션. Maven은 war 옆에 같은 이름의 폴더로도 펼쳐 둔다. 이름을 바꾸기 전에 만든 것이
/// 남아 있을 수 있어 가장 새것을 고른다.
fn built_web(target: &Path) -> Option<PathBuf> {
    let all = || std::fs::read_dir(target).into_iter().flatten().flatten().map(|e| e.path());
    let time = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let is_web = |p: &PathBuf| p.join("WEB-INF").is_dir();
    let war = all().filter(|p| p.extension().is_some_and(|e| e == "war")).max_by_key(time);
    let open = war.as_ref().map(|w| w.with_extension("")).filter(is_web);
    open.or(war).or_else(|| all().filter(is_web).max_by_key(|p| time(&p.join("WEB-INF"))))
}

/// 클래스패스의 목록만 든 jar. JVM은 이 파일 하나로 목록의 것을 모두 읽는다.
pub fn classpath_jar(parts: &[&str], to: &Path) -> std::io::Result<()> {
    let mut line = "Class-Path:".to_string();
    for p in parts.iter().filter(|p| !p.is_empty()) {
        // 폴더는 `/`로 끝나야 폴더로 읽는다.
        let dir = if Path::new(p).is_dir() && !p.ends_with(['/', '\\']) { "/" } else { "" };
        let p = p.replace('\\', "/");
        line.push_str(if p.starts_with('/') { " file:" } else { " file:/" });
        for b in p.bytes().chain(dir.bytes()) {
            if b.is_ascii_alphanumeric() || b"-_.~/:".contains(&b) {
                line.push(b as char);
            } else {
                line.push_str(&format!("%{b:02X}"));
            }
        }
    }
    // 매니페스트의 한 줄은 72바이트까지고, 이어지는 줄은 빈칸으로 시작한다.
    let mut text = b"Manifest-Version: 1.0\r\n".to_vec();
    for (i, part) in line.as_bytes().chunks(70).enumerate() {
        text.extend_from_slice(if i == 0 { b"" } else { b" " });
        text.extend_from_slice(part);
        text.extend_from_slice(b"\r\n");
    }
    text.extend_from_slice(b"\r\n");
    std::fs::write(to, stored_zip("META-INF/MANIFEST.MF", &text))
}

/// 파일 하나를 누르지 않고 담은 zip
fn stored_zip(name: &str, data: &[u8]) -> Vec<u8> {
    let crc = !data.iter().fold(!0u32, |mut c, b| {
        c ^= *b as u32;
        (0..8).for_each(|_| c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg()));
        c
    });
    let (n, len) = (name.len() as u16, data.len() as u32);
    // 버전 1.0, 표시 없음, 누르지 않음, 1980-01-01
    let mut common = vec![10, 0, 0, 0, 0, 0, 0, 0, 0x21, 0];
    common.extend([crc, len, len].iter().flat_map(|v| v.to_le_bytes()));
    common.extend([n, 0].iter().flat_map(|v| v.to_le_bytes()));
    let mut out = [b"PK\x03\x04", &common[..], name.as_bytes(), data].concat();
    let at = out.len() as u32;
    let entry = [b"PK\x01\x02\x0a\0", &common[..], &[0; 14], name.as_bytes()].concat();
    out.extend_from_slice(&entry);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    out.extend([entry.len() as u32, at].iter().flat_map(|v| v.to_le_bytes()));
    out.extend_from_slice(&[0, 0]);
    out
}

/// `step`번째 단계, 단계가 없으면 셸의 명령
pub(crate) fn build(spec: &JobSpec, step: usize) -> Result<CommandBuilder, StartError> {
    let direct = spec.steps.get(step);
    let cwd = direct.map_or(&spec.cwd, |s| &s.cwd);
    if !cwd.is_dir() {
        return Err(StartError::NoFolder(cwd.clone()));
    }
    let mut c = match direct {
        Some(s) => step_command(s, spec.code_page)?,
        None => shell_command(spec),
    };
    c.cwd(cwd);
    c.env("TERM", "xterm-256color");
    c.env("COLORTERM", "truecolor");
    // 로캘이 없으면 셸의 한글이 깨지고 JVM이 한글 인자를 읽지 못한다. 아이콘으로 실행하면 흔히 그렇다.
    if cfg!(unix) && ["LC_ALL", "LC_CTYPE", "LANG"].iter().all(|k| c.get_env(k).is_none_or(|v| v.is_empty())) {
        c.env("LC_CTYPE", if cfg!(target_os = "macos") { "UTF-8" } else { "C.UTF-8" });
    }
    Ok(c)
}

fn shell_command(spec: &JobSpec) -> CommandBuilder {
    if cfg!(windows) {
        let mut c = CommandBuilder::new("cmd.exe");
        if !spec.command.is_empty() {
            // 인자로 넘기면 따옴표가 `\"`로 바뀌어 cmd가 알아듣지 못한다. 변수로 넘기면 적은 그대로 읽는다.
            c.env(COMMAND, &spec.command);
            match spec.code_page {
                // cmd는 `type` 같은 자기 명령에 처음 뜰 때의 코드 페이지를 쓴다. 바꾼 다음에 새로 띄운 cmd에 맡긴다.
                // `^`는 바깥의 cmd가 변수를 풀지 못하게 막고 사라진다.
                Some(n) => c.args(["/C", &format!("chcp {n}>nul&cmd /C %^{COMMAND}%")]),
                None => c.args(["/C", &format!("%{COMMAND}%")]),
            }
        } else if let Some(n) = spec.code_page {
            c.args(["/K", &format!("chcp {n}>nul")]);
        }
        c
    } else {
        // 로그인 셸이어야 화면 프로그램에서 열어도 사용자의 PATH를 쓴다.
        let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
        let mut c = CommandBuilder::new(shell);
        c.arg("-l");
        if !spec.command.is_empty() {
            c.args(["-c", &spec.command]);
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::{batch_line, program_line, windows_program};

    #[test]
    fn batch_arguments_are_quoted_for_cmd() {
        let line = |a: &[&str]| batch_line(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            line(&[
                r"C:\my shop\gradlew.bat",
                "--console=plain",
                "--init-script",
                r"C:\Users\hong gil\run.gradle",
                "a:run"
            ]),
            r#""C:\my shop\gradlew.bat" "--console=plain" --init-script "C:\Users\hong gil\run.gradle" a:run"#
        );
        assert_eq!(line(&["x.cmd", "a&b", "", "내 가게", "C:\\가게"]), r#"x.cmd "a&b" "" "내 가게" C:\가게"#);
    }

    #[test]
    fn program_arguments_survive_cmd() {
        let line = |a: &[&str]| program_line(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            line(&[r"C:\Program Files\Java\bin\java.exe", "-Da=b", "-Dn=주문 확인", "com.shop.App"]),
            r#""C:\Program Files\Java\bin\java.exe" -Da=b ^"-Dn=주문 확인^" com.shop.App"#
        );
        assert_eq!(line(&["x", "a&b|c", "100%", ""]), r#""x" a^&b^|c 100^% ^"^""#);
        assert_eq!(line(&["x", r#"{"a":1}"#, r"C:\d\", r"C:\a b\"]), r#""x" ^"{\^"a\^":1}^" C:\d\ ^"C:\a b\\^""#);
    }

    #[test]
    fn windows_skips_the_unix_script() {
        let d = tempfile::tempdir().unwrap();
        for f in ["gradle", "gradle.bat", "mvn", "mvn.cmd", "tool.exe"] {
            std::fs::write(d.path().join(f), "").unwrap();
        }
        let path = std::env::join_paths([d.path().join("none"), d.path().to_path_buf()]).unwrap();
        let find = |n: &str| windows_program(n, &path).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(find("gradle").as_deref(), Some("gradle.bat"));
        assert_eq!(find("mvn").as_deref(), Some("mvn.cmd"));
        assert_eq!(find("tool").as_deref(), Some("tool.exe"));
        assert_eq!(find("nothing"), None);
        assert_eq!(find("C:\\x\\gradlew.bat"), None);
    }
}
