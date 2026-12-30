//! Windows에서만 다른 것: 따옴표, 배치 파일, 끝내기
#![cfg(windows)]
use beanlens_run::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Out = Arc<Mutex<Vec<u8>>>;

fn start(spec: JobSpec) -> (Supervisor, JobId, Out) {
    let out = Out::default();
    let o = out.clone();
    let mut s = Supervisor::new(Limits::default(), Arc::new(move |_, b| o.lock().unwrap().extend_from_slice(b)));
    let id = s.submit(JobSpec { rows: 24, cols: 200, cwd: std::env::temp_dir(), ..spec });
    // 터미널이 커서 위치를 답해야 첫 프로그램이 출력을 시작한다.
    s.write(id, b"\x1b[1;1R");
    (s, id, out)
}

fn text(out: &Out) -> String {
    String::from_utf8_lossy(&out.lock().unwrap()).into_owned()
}

fn until(s: &mut Supervisor, out: &Out, what: &str, f: impl Fn(&Supervisor) -> bool) {
    let t = Instant::now();
    while !f(s) {
        assert!(t.elapsed() < Duration::from_secs(30), "시간 초과: {what} {:?}\n{}", s.jobs(), text(out));
        std::thread::sleep(Duration::from_millis(40));
        s.tick();
    }
}

fn run(spec: JobSpec) -> (End, String) {
    let cwd = if spec.cwd.as_os_str().is_empty() { std::env::temp_dir() } else { spec.cwd.clone() };
    let out: Arc<Mutex<Vec<u8>>> = Default::default();
    let o = out.clone();
    let mut s = Supervisor::new(Limits::default(), Arc::new(move |_, b| o.lock().unwrap().extend_from_slice(b)));
    let id = s.submit(JobSpec { rows: 24, cols: 200, cwd, ..spec });
    s.write(id, b"\x1b[1;1R");
    let t = Instant::now();
    loop {
        s.tick();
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
    let (mut s, id, out) = start(JobSpec { command, ..Default::default() });
    until(&mut s, &out, "자식들", |s| s.jobs()[0].processes >= 13);
    let t = Instant::now();
    s.stop(id);
    let blocked = t.elapsed();
    until(&mut s, &out, "끝나기", |s| s.jobs()[0].state == JobState::Done(End::Stopped));
    // 프로세스마다 `taskkill`을 띄우면 앞의 것만으로 1초를 넘긴다.
    assert!(
        blocked < Duration::from_millis(500) && t.elapsed() < Duration::from_secs(2),
        "{blocked:?} {:?}",
        t.elapsed()
    );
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
    let (mut s, id, out) = start(JobSpec { command: command.into(), ..Default::default() });
    until(&mut s, &out, "첫 출력", |_| text(&out).contains("line9"));
    s.clear(id);
    until(&mut s, &out, "다음 출력", |_| text(&out).contains("last"));
    let now = screen(&out.lock().unwrap());
    assert_eq!((now[0].as_str(), now[1].as_str(), now[2].as_str()), ("after", "last", ""), "{:?}", text(&out));
    s.stop(id);

    // 입력을 기다리는 셸: 치던 글을 지우고 프롬프트를 다시 낸다.
    let (mut s, id, out) = start(JobSpec::default());
    until(&mut s, &out, "프롬프트", |s| text(&out).contains('>') && s.jobs()[0].processes == 1);
    s.write(id, b"echo first\r");
    s.write(id, b"abc");
    until(&mut s, &out, "치던 글", |_| text(&out).contains("abc"));
    s.clear(id);
    let cleared = |v: &[String]| v[..3].iter().any(|l| l.ends_with('>')) && !v.iter().any(|l| l.contains("first"));
    until(&mut s, &out, "새 프롬프트", |_| cleared(&screen(&out.lock().unwrap())));
}
