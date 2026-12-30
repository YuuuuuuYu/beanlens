//! 이 컴퓨터의 셸을 찾고, 셸마다 다른 실행 방법을 맞춘다.
//!
//! 터미널 탭과 아래 칸에 적은 명령이 여기서 고른 셸에서 돈다.

use portable_pty::CommandBuilder;
use std::path::{Path, PathBuf};

/// Windows에서 셸에 명령을 넘기는 변수
const COMMAND: &str = "BEANLENS_COMMAND";

/// 명령을 넘기는 방법이 같은 것끼리의 묶음
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Cmd,
    PowerShell,
    /// `sh`처럼 `-c`를 받는 셸. Git Bash를 포함한다
    Posix,
    Wsl,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    pub name: String,
    pub program: PathBuf,
    pub kind: Kind,
}

/// 확장자를 뺀 파일 이름. 다른 운영체제의 경로도 읽는다.
fn stem(program: &Path) -> String {
    let p = program.to_string_lossy();
    let file = p.rsplit(['/', '\\']).next().unwrap_or("");
    let low = file.to_ascii_lowercase();
    low.strip_suffix(".exe").unwrap_or(&low).to_string()
}

impl Shell {
    /// 사용자가 고른 프로그램
    pub fn at(program: &Path) -> Self {
        let s = stem(program);
        let kind = match s.as_str() {
            "cmd" => Kind::Cmd,
            "powershell" | "pwsh" => Kind::PowerShell,
            "wsl" => Kind::Wsl,
            _ => Kind::Posix,
        };
        let name = match s.as_str() {
            "cmd" => "Command Prompt".into(),
            "powershell" => "Windows PowerShell".into(),
            "pwsh" => "PowerShell".into(),
            "wsl" => "WSL".into(),
            // Windows의 bash는 Git과 함께 깔린 것이다.
            "bash" if program.to_string_lossy().contains('\\') => "Git Bash".into(),
            _ => s,
        };
        Self { name, program: program.into(), kind }
    }
}

/// 이 컴퓨터에 있는 셸. 앞의 것일수록 흔히 쓴다. 느릴 수 있어 화면 스레드에서 부르지 않는다.
pub fn installed() -> Vec<Shell> {
    if cfg!(windows) { windows_shells(true) } else { unix_shells() }
}

/// 고르지 않았을 때 쓰는 것. `found`는 [`installed`]의 결과다.
///
/// Windows는 Windows Terminal의 기본 프로필을 따르고, 없으면 PowerShell, 그다음이 cmd다. 다른 곳은 `SHELL`이다.
pub fn usual(found: &[Shell]) -> Option<Shell> {
    if cfg!(windows) {
        let chosen = terminal_settings().and_then(|t| default_profile(&t));
        let chosen = chosen.and_then(|w| found.iter().find(|s| w.is(s)));
        chosen.or_else(|| found.first()).cloned()
    } else {
        let login = std::env::var_os("SHELL").filter(|s| !s.is_empty()).map(PathBuf::from);
        let login = login.filter(|p| p.is_file()).map(|p| Shell::at(&p));
        login.or_else(|| found.first().cloned())
    }
}

/// 아무것도 정해지지 않은 채로 실행할 때
pub(crate) fn system() -> Shell {
    static SYSTEM: std::sync::OnceLock<Shell> = std::sync::OnceLock::new();
    SYSTEM
        .get_or_init(|| {
            let found = if cfg!(windows) { windows_shells(false) } else { unix_shells() };
            usual(&found).unwrap_or_else(|| Shell::at(Path::new(if cfg!(windows) { "cmd.exe" } else { "/bin/sh" })))
        })
        .clone()
}

fn var(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn on_path(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(name)).find(|f| f.is_file()))
}

/// `wsl`: 리눅스 배포판이 있는지까지 묻는다. 프로그램을 하나 띄워야 한다.
fn windows_shells(wsl: bool) -> Vec<Shell> {
    let mut out: Vec<Shell> = vec![];
    let mut add = |name: &str, kind: Kind, at: Vec<Option<PathBuf>>| {
        if let Some(program) = at.into_iter().flatten().find(|p| p.is_file()) {
            out.push(Shell { name: name.into(), program, kind });
        }
    };
    let files = var("ProgramFiles");
    let local = var("LOCALAPPDATA");
    let system = var("SystemRoot").map(|r| r.join("System32"));
    let under = |base: &Option<PathBuf>, rest: &str| base.as_ref().map(|b| b.join(rest));
    let mut seven: Vec<PathBuf> = files
        .iter()
        .flat_map(|f| std::fs::read_dir(f.join("PowerShell")).into_iter().flatten().flatten())
        .map(|d| d.path().join("pwsh.exe"))
        .collect();
    seven.sort();
    let seven = seven.pop().filter(|p| p.is_file()).or_else(|| on_path("pwsh.exe"));
    add("PowerShell", Kind::PowerShell, vec![seven]);
    add("Windows PowerShell", Kind::PowerShell, vec![under(&system, r"WindowsPowerShell\v1.0\powershell.exe")]);
    add("Command Prompt", Kind::Cmd, vec![var("ComSpec"), under(&system, "cmd.exe")]);
    // `git`은 `Git\cmd`에 있고 bash는 `Git\bin`에 있다.
    let beside = on_path("git.exe").and_then(|g| Some(g.parent()?.parent()?.join(r"bin\bash.exe")));
    let bash = vec![
        under(&files, r"Git\bin\bash.exe"),
        under(&var("ProgramFiles(x86)"), r"Git\bin\bash.exe"),
        under(&local, r"Programs\Git\bin\bash.exe"),
        beside,
    ];
    add("Git Bash", Kind::Posix, bash);
    if wsl && has_distribution() {
        add("WSL", Kind::Wsl, vec![under(&system, "wsl.exe")]);
    }
    out
}

/// `wsl.exe`는 배포판이 없어도 있다.
#[cfg(windows)]
fn has_distribution() -> bool {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss";
    let query = std::process::Command::new("reg.exe")
        .args(["query", key, "/s", "/v", "DistributionName"])
        .creation_flags(NO_WINDOW)
        .output();
    query.is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains("DistributionName"))
}

#[cfg(not(windows))]
fn has_distribution() -> bool {
    false
}

fn terminal_settings() -> Option<String> {
    let local = var("LOCALAPPDATA")?;
    [
        r"Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState\settings.json",
        r"Packages\Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe\LocalState\settings.json",
        r"Microsoft\Windows Terminal\settings.json",
    ]
    .iter()
    .find_map(|p| std::fs::read_to_string(local.join(p)).ok())
}

/// Windows Terminal에서 기본으로 열리는 셸
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Profile {
    Seven,
    Five,
    Cmd,
    GitBash,
    Wsl,
}

impl Profile {
    fn is(self, s: &Shell) -> bool {
        match self {
            Profile::Seven => stem(&s.program) == "pwsh",
            Profile::Five => stem(&s.program) == "powershell",
            Profile::Cmd => s.kind == Kind::Cmd,
            Profile::GitBash => s.name == "Git Bash",
            Profile::Wsl => s.kind == Kind::Wsl,
        }
    }
}

/// 주석이 있는 JSON이라 필요한 곳만 읽는다.
fn default_profile(settings: &str) -> Option<Profile> {
    let text: String = settings.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    let after = |s: &str, key: &str| -> Option<String> {
        let rest = s.split_once(&format!("\"{key}\""))?.1.trim_start().strip_prefix(':')?.trim_start();
        Some(rest.strip_prefix('"')?.split_once('"')?.0.to_string())
    };
    let id = after(&text, "defaultProfile")?.to_ascii_lowercase();
    // 늘 같은 번호를 쓰는 것
    match id.as_str() {
        "{574e775e-4f2a-5b96-ac1e-a2962a402336}" => return Some(Profile::Seven),
        "{61c54bbd-c2c6-5271-96e7-009a87ff44bf}" => return Some(Profile::Five),
        "{0caa0dad-35be-5f56-a8ff-afceeeaa6101}" => return Some(Profile::Cmd),
        _ => {}
    }
    // 프로필 목록에서 그 번호를 가진 것을 읽는다. 이름이 곧 번호인 프로필도 있다.
    let low = text.to_ascii_lowercase();
    let mut from = 0;
    let at = loop {
        let at = from + low[from..].find("\"guid\"")?;
        let value = after(&low[at..], "guid");
        if value.as_deref() == Some(id.as_str()) {
            break at;
        }
        from = at + 6;
    };
    // `{번호}`의 괄호는 따옴표 바로 뒤에 온다. 객체의 괄호는 그렇지 않다.
    let open = low[..at].char_indices().rev().find(|&(i, c)| c == '{' && !low[..i].ends_with('"'))?.0;
    let close = low[at..].char_indices().find(|&(i, c)| c == '}' && !low[at + i + 1..].starts_with('"'))?.0;
    let one = &low[open..at + close];
    let has = |k: &str| one.contains(k);
    if has("windows.terminal.wsl") || has("wsl.exe") {
        Some(Profile::Wsl)
    } else if has("git bash") || has("git\\\\bin\\\\bash") {
        Some(Profile::GitBash)
    } else if has("pwsh") || has("powershellcore") {
        Some(Profile::Seven)
    } else if has("powershell") {
        Some(Profile::Five)
    } else if has("cmd.exe") {
        Some(Profile::Cmd)
    } else {
        None
    }
}

fn unix_shells() -> Vec<Shell> {
    let listed = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    let login = std::env::var("SHELL").unwrap_or_default();
    pick_unix(&login, &listed, |p| p.is_file())
}

/// `SHELL`과 `/etc/shells`에서, 같은 이름은 하나만
fn pick_unix(login: &str, listed: &str, there: impl Fn(&Path) -> bool) -> Vec<Shell> {
    const KNOWN: [&str; 9] = ["bash", "zsh", "fish", "sh", "dash", "ksh", "nu", "pwsh", "elvish"];
    let mut out: Vec<Shell> = vec![];
    let lines = listed.lines().map(str::trim).filter(|l| !l.starts_with('#'));
    for p in std::iter::once(login).chain(lines).filter(|p| p.starts_with('/')).map(Path::new) {
        let name = stem(p);
        let wanted = KNOWN.contains(&name.as_str()) && !out.iter().any(|s| stem(&s.program) == name);
        if wanted && there(p) {
            out.push(Shell::at(p));
        }
    }
    out
}

/// PowerShell의 `-EncodedCommand`가 받는 모양: UTF-16LE의 base64. 따옴표를 따질 일이 없다.
fn encoded(script: &str) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= c.len() { ABC[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

/// 이 셸에서 `command`를 실행한다. 비어 있으면 셸을 연다. `code_page`는 Windows 콘솔의 것이다.
pub(crate) fn command(shell: &Shell, command: &str, code_page: Option<u32>) -> CommandBuilder {
    let mut c = CommandBuilder::new(&shell.program);
    let page = code_page.filter(|_| cfg!(windows));
    match shell.kind {
        Kind::Cmd => {
            if !command.is_empty() {
                // 인자로 넘기면 따옴표가 `\"`로 바뀌어 cmd가 알아듣지 못한다. 변수로 넘기면 적은 그대로 읽는다.
                c.env(COMMAND, command);
                match page {
                    // cmd는 `type` 같은 자기 명령에 처음 뜰 때의 코드 페이지를 쓴다. 바꾼 다음에 새로 띄운 cmd에 맡긴다.
                    // `^`는 바깥의 cmd가 변수를 풀지 못하게 막고 사라진다.
                    Some(n) => c.args(["/C", &format!("chcp {n}>nul&cmd /C %^{COMMAND}%")]),
                    None => c.args(["/C", &format!("%{COMMAND}%")]),
                }
            } else if let Some(n) = page {
                c.args(["/K", &format!("chcp {n}>nul")]);
            }
        }
        Kind::PowerShell => {
            if !cfg!(windows) {
                // 유닉스에서는 맨 앞에 와야 한다.
                c.arg("-Login");
            }
            c.arg("-NoLogo");
            let encoding = page.map(|n| {
                format!("[Console]::OutputEncoding=[Console]::InputEncoding=[Text.Encoding]::GetEncoding({n})")
            });
            if command.is_empty() {
                if let Some(e) = encoding {
                    c.args(["-NoExit", "-Command", &e]);
                }
            } else {
                // 마지막으로 실패한 프로그램의 종료 코드를 그대로 돌려준다.
                let script = format!(
                    "{}\n{command}\n$ok=$?; if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; if (-not $ok) {{ exit 1 }}",
                    encoding.unwrap_or_default()
                );
                c.args(["-EncodedCommand", &encoded(&script)]);
            }
        }
        Kind::Posix => {
            // 로그인 셸이어야 화면 프로그램에서 열어도 사용자의 PATH를 쓴다.
            if cfg!(windows) {
                // Git Bash의 로그인 셸은 이것이 없으면 홈 폴더로 옮겨 간다.
                c.env("CHERE_INVOKING", "1");
                c.arg("-l");
                match command {
                    "" => c.arg("-i"),
                    _ => {
                        let page = page.map(|n| format!("chcp.com {n} >/dev/null; ")).unwrap_or_default();
                        c.args(["-c", &format!("{page}{command}")]);
                    }
                }
            } else {
                c.arg("-l");
                if !command.is_empty() {
                    c.args(["-c", command]);
                }
            }
        }
        Kind::Wsl => {
            if !command.is_empty() {
                c.args(["--exec", "bash", "-lc", command]);
            }
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_shells_by_their_files() {
        let kind = |p: &str| Shell::at(Path::new(p)).kind;
        assert_eq!(kind(r"C:\Windows\System32\CMD.EXE"), Kind::Cmd);
        assert_eq!(kind(r"C:\Program Files\PowerShell\7\pwsh.exe"), Kind::PowerShell);
        assert_eq!(kind("/usr/bin/fish"), Kind::Posix);
        assert_eq!(Shell::at(Path::new(r"C:\Program Files\Git\bin\bash.exe")).name, "Git Bash");
        assert_eq!(Shell::at(Path::new("/bin/bash")).name, "bash");
    }

    #[test]
    fn lists_each_unix_shell_once() {
        let listed =
            "# shells\n/bin/sh\n/bin/bash\n/usr/bin/bash\n/usr/sbin/nologin\n/bin/rbash\n/usr/bin/zsh\n/gone/fish\n";
        let found = pick_unix("/usr/bin/zsh", listed, |p| !p.starts_with("/gone"));
        let names: Vec<_> = found.iter().map(|s| s.program.to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["/usr/bin/zsh", "/bin/sh", "/bin/bash"]);
    }

    #[test]
    fn follows_the_default_profile_of_windows_terminal() {
        let own = |id: &str, body: &str| {
            format!(
                "// 주석\n{{ \"defaultProfile\": \"{id}\", \"profiles\": {{ \"list\": [\n{{ \"guid\": \"{{aaaa}}\", \"name\": \"cmd\", \"commandline\": \"cmd.exe\" }},\n{{ \"guid\": \"{{bbbb}}\", {body} }}\n] }} }}"
            )
        };
        assert_eq!(default_profile(&own("{574e775e-4f2a-5b96-ac1e-a2962a402336}", "")), Some(Profile::Seven));
        let git = r#""name": "Git Bash", "commandline": "C:\\Program Files\\Git\\bin\\bash.exe -i -l""#;
        assert_eq!(default_profile(&own("{bbbb}", git)), Some(Profile::GitBash));
        let wsl = r#""name": "Ubuntu", "source": "Windows.Terminal.Wsl""#;
        assert_eq!(default_profile(&own("{BBBB}", wsl)), Some(Profile::Wsl));
        assert_eq!(default_profile(&own("{aaaa}", git)), Some(Profile::Cmd));
        assert_eq!(default_profile(&own("{cccc}", git)), None);
        assert_eq!(default_profile("{}"), None);
    }

    #[test]
    fn encodes_scripts_for_powershell() {
        assert_eq!(encoded("dir"), "ZABpAHIA");
        assert_eq!(encoded("a"), "YQA=");
        assert_eq!(encoded("ab"), "YQBiAA==");
        assert_eq!(encoded(""), "");
    }
}
