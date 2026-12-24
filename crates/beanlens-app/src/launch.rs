//! 아이콘으로 실행하면 터미널의 환경이 없어 에이전트 같은 명령을 찾지 못한다.
//! 그럴 때는 사용자의 셸에서 PATH를 읽어 온다.

use std::fs::{File, remove_file};
use std::io::{IsTerminal, Read, Seek};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MARK: &str = "__BEANLENS_ENV__";

/// 프로그램 맨 앞, 다른 스레드가 없을 때만 부른다.
pub fn adopt_shell_env() {
    if std::io::stdin().is_terminal() {
        return;
    }
    let shell = std::env::var_os("SHELL").filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
    let path = shell_path(Path::new(&shell), Duration::from_secs(3));
    let no_ctype = ["LC_ALL", "LC_CTYPE", "LANG"].iter().all(|k| std::env::var_os(k).is_none());
    // SAFETY: 아직 스레드가 하나라 환경을 동시에 읽는 곳이 없다.
    unsafe {
        if let Some(path) = path {
            std::env::set_var("PATH", path);
        }
        // 없으면 터미널에서 한글이 깨진다.
        if no_ctype {
            std::env::set_var("LC_CTYPE", if cfg!(target_os = "macos") { "UTF-8" } else { "C.UTF-8" });
        }
    }
}

/// `.zshrc`까지 읽도록 대화형 로그인 셸로 묻는다. 늦거나 실패하면 지금 값을 그대로 쓴다.
fn shell_path(shell: &Path, limit: Duration) -> Option<String> {
    // 설정이 띄운 백그라운드 프로그램이 파이프를 잡고 있으면 끝나지 않으므로 파일로 받는다.
    let file = std::env::temp_dir().join(format!("beanlens-env-{}-{}", std::process::id(), limit.as_nanos()));
    let mut out = File::options().read(true).write(true).create_new(true).open(&file).ok()?;
    let result = run(shell, limit, &mut out);
    let _ = remove_file(&file);
    result
}

fn run(shell: &Path, limit: Duration, out: &mut File) -> Option<String> {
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
fn parse(out: &str) -> Option<String> {
    let env = &out[out.rfind(MARK)? + MARK.len()..];
    env.lines().find_map(|l| l.strip_prefix("PATH=")).filter(|p| !p.is_empty()).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::{MARK, parse, shell_path};
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn reads_path_after_noise() {
        let out = format!("PATH=/wrong\nwelcome\n{MARK}\nHOME=/h\nPATH=/a:/b\n");
        assert_eq!(parse(&out).as_deref(), Some("/a:/b"));
        assert_eq!(parse("PATH=/a\n"), None);
    }

    #[test]
    fn asks_a_real_shell() {
        let path = shell_path(Path::new("/bin/sh"), Duration::from_secs(5)).unwrap();
        assert!(path.contains("/bin"), "{path}");
        assert_eq!(shell_path(Path::new("/nonexistent"), Duration::from_secs(4)), None);
    }
}
