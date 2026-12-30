//! 아이콘으로 실행하면 터미널의 환경이 없어 에이전트 같은 명령을 찾지 못한다.
//! 그럴 때는 사용자의 셸에서 PATH와 JAVA_HOME 같은 값을 읽어 온다.

use std::fs::{File, remove_file};
use std::io::{IsTerminal, Read, Seek};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MARK: &str = "__BEANLENS_ENV__";

/// 프로그램 맨 앞, 다른 스레드가 없을 때만 부른다.
#[allow(unsafe_code)]
pub fn adopt_shell_env() {
    if std::io::stdin().is_terminal() {
        return;
    }
    let shell = std::env::var_os("SHELL").filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
    let vars = shell_env(Path::new(&shell), Duration::from_secs(3)).unwrap_or_default();
    // SAFETY: 아직 스레드가 하나라 환경을 동시에 읽는 곳이 없다.
    unsafe {
        for (k, v) in vars {
            // 이미 있는 값은 그대로 둔다. PATH만 사용자의 것이 더 온전하다.
            if k == "PATH" || std::env::var_os(&k).is_none() {
                std::env::set_var(k, v);
            }
        }
    }
}

/// `.zshrc`까지 읽도록 대화형 로그인 셸로 묻는다. 늦거나 실패하면 지금 값을 그대로 쓴다.
fn shell_env(shell: &Path, limit: Duration) -> Option<Vec<(String, String)>> {
    // 설정이 띄운 백그라운드 프로그램이 파이프를 잡고 있으면 끝나지 않으므로 파일로 받는다.
    let file = std::env::temp_dir().join(format!("beanlens-env-{}-{}", std::process::id(), limit.as_nanos()));
    let mut out = File::options().read(true).write(true).create_new(true).open(&file).ok()?;
    let result = run(shell, limit, &mut out);
    let _ = remove_file(&file);
    result
}

fn run(shell: &Path, limit: Duration, out: &mut File) -> Option<Vec<(String, String)>> {
    let mut child = Command::new(shell)
        .args(["-ilc", &format!("echo {MARK}; /usr/bin/env")])
        .stdin(Stdio::null())
        .stdout(out.try_clone().ok()?)
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut bytes = Vec::new();
    out.rewind().ok()?;
    out.read_to_end(&mut bytes).ok()?;
    parse(&String::from_utf8_lossy(&bytes))
}

/// 설정 파일이 찍는 말은 표시 앞에 있다.
fn parse(out: &str) -> Option<Vec<(String, String)>> {
    let env = &out[out.rfind(MARK)? + MARK.len()..];
    let name = |k: &str| {
        !k.is_empty()
            && !k.starts_with(|c: char| c.is_ascii_digit())
            && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let mut v: Vec<(String, String)> = vec![];
    let mut whole = false;
    for l in env.lines().skip(1) {
        match l.split_once('=').filter(|(k, _)| name(k)) {
            Some((k, x)) => {
                v.push((k.into(), x.into()));
                whole = true;
            }
            // 여러 줄로 된 값은 어디서 끝나는지 알 수 없어 쓰지 않는다. 그 앞의 변수는 그대로 둔다.
            None if std::mem::take(&mut whole) => drop(v.pop()),
            None => {}
        }
    }
    // 그 셸에서만 뜻이 있는 값
    v.retain(|(k, x)| !matches!(k.as_str(), "_" | "SHLVL" | "PWD" | "OLDPWD" | "TERM") && !x.is_empty());
    v.iter().any(|(k, _)| k == "PATH").then_some(v)
}

#[cfg(test)]
mod tests {
    use super::{MARK, parse, shell_env};
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn reads_values_after_noise() {
        let out = format!("PATH=/wrong\nwelcome\n{MARK}\nJAVA_HOME=/jdk 17\nF=() {{\n  x\n}}\nPWD=/x\nPATH=/a:/b\n");
        let want = [("JAVA_HOME", "/jdk 17"), ("PATH", "/a:/b")].map(|(k, v)| (k.to_string(), v.to_string()));
        assert_eq!(parse(&out).as_deref(), Some(&want[..]));
        assert_eq!(parse("PATH=/a\n"), None);
    }

    #[test]
    fn asks_a_real_shell() {
        let env = shell_env(Path::new("/bin/sh"), Duration::from_secs(5)).unwrap();
        assert!(env.iter().any(|(k, v)| k == "PATH" && v.contains("/bin")), "{env:?}");
        assert_eq!(shell_env(Path::new("/nonexistent"), Duration::from_secs(4)), None);
    }
}
