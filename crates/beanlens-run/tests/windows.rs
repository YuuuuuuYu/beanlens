//! Windows에서만 다른 것: 따옴표, 배치 파일, 끝내기
#![cfg(windows)]
#![allow(clippy::unwrap_used)]
use beanlens_run::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Out = Arc<Mutex<Vec<u8>>>;

fn sup() -> (Supervisor, Out) {
    let out = Out::default();
    let o = out.clone();
    let on = move |e: Event<'_>| {
        if let Event::Output(_, b) = e {
            o.lock().unwrap().extend_from_slice(b);
        }
    };
    (Supervisor::new(Arc::new(on)), out)
}

/// 셸을 정하지 않은 시험은 cmd의 문법으로 적었다. 정하지 않으면 시스템의 것(PowerShell)이 골라진다.
fn or_cmd(shell: Option<Shell>) -> Option<Shell> {
    shell.or_else(|| Some(Shell::at(std::path::Path::new("cmd.exe"))))
}

fn start(spec: JobSpec) -> (Supervisor, JobId, Out) {
    let spec = JobSpec { shell: or_cmd(spec.shell.clone()), ..spec };
    let (s, out) = sup();
    let id = s.submit(JobSpec { rows: 24, cols: 200, cwd: std::env::temp_dir(), ..spec });
    // 터미널이 커서 위치를 답해야 첫 프로그램이 출력을 시작한다.
    s.write(id, b"\x1b[1;1R");
    (s, id, out)
}

fn text(out: &Out) -> String {
    String::from_utf8_lossy(&out.lock().unwrap()).into_owned()
}

fn until(s: &Supervisor, out: &Out, what: &str, f: impl Fn(&Supervisor) -> bool) {
    let t = Instant::now();
    while !f(s) {
        assert!(t.elapsed() < Duration::from_secs(30), "시간 초과: {what} {:?}\n{}", s.jobs(), text(out));
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn run(spec: JobSpec) -> (End, String) {
    let cwd = if spec.cwd.as_os_str().is_empty() { std::env::temp_dir() } else { spec.cwd.clone() };
    let (s, out) = sup();
    let shell = or_cmd(spec.shell.clone());
    let id = s.submit(JobSpec { rows: 24, cols: 200, cwd, shell, ..spec });
    s.write(id, b"\x1b[1;1R");
    let t = Instant::now();
    loop {
        if let JobState::Done(e) = &s.jobs()[0].state {
            std::thread::sleep(Duration::from_millis(200));
            return (e.clone(), text(&out));
        }
        assert!(t.elapsed() < Duration::from_secs(30), "시간 초과 {}", text(&out));
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn quotes_reach_the_shell_as_typed() {
    let command = r#"echo "a b" c& exit 3"#.to_string();
    let (end, out) = run(JobSpec { command, cwd: std::env::temp_dir(), ..Default::default() });
    assert_eq!(end, End::Failed(3), "{out}");
    assert!(out.contains(r#""a b" c"#), "{out}");
}

#[test]
fn batch_files_run_from_folders_with_spaces() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("my shop");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("gradlew.bat"), "@echo off\r\necho [%*] in \"%CD%\"\r\n").unwrap();
    let argv =
        vec![dir.join("gradlew.bat").to_string_lossy().into_owned(), "--init-script".into(), "x y.gradle".into()];
    let steps = vec![Step { argv, cwd: dir.clone(), ..Default::default() }];
    let (end, out) = run(JobSpec { steps, cwd: dir, ..Default::default() });
    assert_eq!(end, End::Success, "{out}");
    assert!(out.contains(r#"[--init-script "x y.gradle"]"#) && out.contains("my shop"), "{out}");
}

/// `type`은 파일의 바이트를 콘솔의 코드 페이지로 읽는다. 인코딩을 모르는 프로그램과 같다.
#[test]
fn the_console_reads_the_chosen_encoding() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("내 가게");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("utf8.txt"), "주문 확인\r\n").unwrap();
    std::fs::write(dir.join("kr.txt"), b"\xc1\xd6\xb9\xae \xc8\xae\xc0\xce\r\n").unwrap();
    std::fs::write(dir.join("show.bat"), "@cmd /D /C type %1\r\n@exit /b 7\r\n").unwrap();
    let step = |a: &[&str]| {
        vec![Step { argv: a.iter().map(|s| s.to_string()).collect(), cwd: dir.clone(), ..Default::default() }]
    };
    let bat = dir.join("show.bat").to_string_lossy().into_owned();
    for (page, file) in [(65001, "utf8.txt"), (949, "kr.txt")] {
        let base = || JobSpec { cwd: dir.clone(), code_page: Some(page), ..Default::default() };
        // 셸의 명령, 배치 파일, 바로 부르는 프로그램
        let (end, out) = run(JobSpec { command: format!("type {file}& exit 3"), ..base() });
        assert_eq!((end, out.contains("주문 확인")), (End::Failed(3), true), "{out:?}");
        let (end, out) = run(JobSpec { steps: step(&[&bat, file]), ..base() });
        assert_eq!((end, out.contains("주문 확인")), (End::Failed(7), true), "{out:?}");
        let (end, out) = run(JobSpec { steps: step(&["cmd.exe", "/D", "/C", "type", file]), ..base() });
        assert_eq!((end, out.contains("주문 확인")), (End::Success, true), "{out:?}");
    }
}

#[test]
fn a_whole_tree_stops_at_once() {
    let command = "(for /L %i in (1,1,12) do @start /b ping -n 300 127.0.0.1 >nul)& ping -n 300 127.0.0.1 >nul".into();
    let (s, id, out) = start(JobSpec { command, ..Default::default() });
    until(&s, &out, "자식들", |s| s.jobs()[0].processes >= 13);
    let t = Instant::now();
    s.stop(id);
    until(&s, &out, "끝나기", |s| s.jobs()[0].state == JobState::Done(End::Stopped));
    // 프로세스마다 `taskkill`을 띄우면 앞의 것만으로 1초를 넘긴다.
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
}

/// 화면 프로그램의 터미널과 같은 부품으로 그려 본 화면
fn screen(bytes: &[u8]) -> Vec<String> {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::index::{Column, Line};
    use alacritty_terminal::term::{Config, Term};
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
    struct Size;
    impl Dimensions for Size {
        fn total_lines(&self) -> usize {
            24
        }
        fn screen_lines(&self) -> usize {
            24
        }
        fn columns(&self) -> usize {
            200
        }
    }
    let mut t = Term::new(Config::default(), &Size, VoidListener);
    Processor::<StdSyncHandler>::new().advance(&mut t, bytes);
    let row = |l: i32| (0..200).map(|c| t.grid()[Line(l)][Column(c)].c).collect::<String>().trim_end().to_string();
    (0..24).map(row).collect()
}

#[test]
fn clearing_also_clears_the_console() {
    // 돌고 있는 프로그램
    let command = "(for /L %i in (1,1,9) do @echo line%i)& ping -n 3 127.0.0.1 >nul& echo after& echo last& ping -n 300 127.0.0.1 >nul";
    let (s, id, out) = start(JobSpec { command: command.into(), ..Default::default() });
    until(&s, &out, "첫 출력", |_| text(&out).contains("line9"));
    s.clear(id);
    until(&s, &out, "다음 출력", |_| text(&out).contains("last"));
    let now = screen(&out.lock().unwrap());
    assert_eq!((now[0].as_str(), now[1].as_str(), now[2].as_str()), ("after", "last", ""), "{:?}", text(&out));
    s.stop(id);

    // 입력을 기다리는 셸: 치던 글을 지우고 프롬프트를 다시 낸다.
    let (s, id, out) = start(JobSpec::default());
    until(&s, &out, "프롬프트", |s| text(&out).contains('>') && s.jobs()[0].processes == 1);
    s.write(id, b"echo first\r");
    s.write(id, b"abc");
    until(&s, &out, "치던 글", |_| text(&out).contains("abc"));
    s.clear(id);
    let cleared = |v: &[String]| v[..3].iter().any(|l| l.ends_with('>')) && !v.iter().any(|l| l.contains("first"));
    until(&s, &out, "새 프롬프트", |_| cleared(&screen(&out.lock().unwrap())));
}

#[test]
fn every_installed_shell_runs_the_command_and_reports_its_exit() {
    let found = shells();
    let names: Vec<_> = found.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"Windows PowerShell") && names.contains(&"Command Prompt"), "{names:?}");
    assert!(usual_shell(&found).is_some());
    for shell in found.iter().filter(|s| s.kind != ShellKind::Wsl) {
        let with =
            |command: &str| run(JobSpec { command: command.into(), shell: Some(shell.clone()), ..Default::default() });
        let (end, out) = with(r#"echo "from shell 한글""#);
        assert_eq!(end, End::Success, "{} {out}", shell.name);
        assert!(out.contains("from shell 한글"), "{} {out}", shell.name);
        let (end, out) = with("exit 7");
        assert_eq!(end, End::Failed(7), "{} {out}", shell.name);
        // 프로그램의 종료 코드도 그대로 온다.
        // Git Bash는 `/c`를 경로로 바꾸므로 두 번 적는다.
        let (end, out) = with(if shell.kind == ShellKind::Posix { "cmd //c exit 5" } else { "cmd /c exit 5" });
        assert_eq!(end, End::Failed(5), "{} {out}", shell.name);
    }
}

#[test]
fn powershell_reads_and_writes_the_chosen_code_page() {
    let found = shells();
    for shell in found.iter().filter(|s| s.kind == ShellKind::PowerShell) {
        let command = "[Console]::OutputEncoding.CodePage; cmd /c echo 한글".to_string();
        let (end, out) =
            run(JobSpec { command, code_page: Some(949), shell: Some(shell.clone()), ..Default::default() });
        assert_eq!(end, End::Success, "{} {out}", shell.name);
        assert!(out.contains("949") && out.contains("한글"), "{} {out}", shell.name);
    }
}

#[test]
fn a_terminal_opens_in_powershell_and_clears() {
    let shell = shells().into_iter().find(|s| s.kind == ShellKind::PowerShell).unwrap();
    let (s, id, out) = start(JobSpec { shell: Some(shell), ..Default::default() });
    until(&s, &out, "프롬프트", |_| text(&out).contains("PS "));
    s.write(id, b"echo (\"before-\" + 'clear')\r");
    until(&s, &out, "출력", |_| text(&out).contains("before-clear"));
    s.clear(id);
    s.write(id, b"echo (\"after-\" + 'clear')\r");
    until(&s, &out, "지운 다음", |_| text(&out).contains("after-clear"));
    s.stop(id);
}
