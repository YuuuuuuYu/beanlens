//! Windows에서만 다른 것: 따옴표, 배치 파일, 끝내기
#![cfg(windows)]
use beanlens_run::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn run(spec: JobSpec) -> (End, String) {
    let out: Arc<Mutex<String>> = Default::default();
    let o = out.clone();
    let on = Arc::new(move |_: JobId, b: &[u8]| o.lock().unwrap().push_str(&String::from_utf8_lossy(b)));
    let mut s = Supervisor::new(Limits::default(), on);
    let id = s.submit(JobSpec { rows: 24, cols: 200, ..spec });
    // 터미널이 커서 위치를 답해야 첫 프로그램이 출력을 시작한다.
    s.write(id, b"\x1b[1;1R");
    let t = Instant::now();
    loop {
        s.tick();
        if let JobState::Done(e) = &s.jobs()[0].state {
            std::thread::sleep(Duration::from_millis(200));
            return (e.clone(), out.lock().unwrap().clone());
        }
        assert!(t.elapsed() < Duration::from_secs(30), "시간 초과 {}", out.lock().unwrap());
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
