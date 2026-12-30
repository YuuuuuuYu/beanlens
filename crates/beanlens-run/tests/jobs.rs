#![cfg(unix)]
#![allow(clippy::unwrap_used)]
use beanlens_run::*;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Out = Arc<Mutex<String>>;

fn sup() -> (Supervisor, Out) {
    let out: Out = Default::default();
    let o = out.clone();
    let on = move |e: Event<'_>| {
        if let Event::Output(_, b) = e {
            o.lock().unwrap().push_str(&String::from_utf8_lossy(b));
        }
    };
    (Supervisor::new(Arc::new(on)), out)
}

fn job(cmd: &str) -> JobSpec {
    JobSpec {
        title: cmd.into(),
        command: cmd.into(),
        cwd: std::env::temp_dir(),
        rows: 24,
        cols: 80,
        ..Default::default()
    }
}

fn info(s: &Supervisor, id: JobId) -> JobInfo {
    s.jobs().into_iter().find(|j| j.id == id).unwrap()
}

fn until(s: &Supervisor, what: &str, f: impl Fn(&Supervisor) -> bool) {
    let t = Instant::now();
    while !f(s) {
        assert!(t.elapsed() < Duration::from_secs(15), "시간 초과: {what} {:#?}", s.jobs());
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn done(s: &Supervisor, id: JobId) -> End {
    until(s, "끝나기", |s| info(s, id).is_done());
    match info(s, id).state {
        JobState::Done(e) => e,
        _ => unreachable!(),
    }
}

fn alive(mark: &str) -> bool {
    let o = std::process::Command::new("pgrep").args(["-f", mark]).output().unwrap();
    !o.stdout.is_empty()
}

#[test]
fn runs_and_reports_exit() {
    let (s, out) = sup();
    let a = s.submit(job("echo 한글; tty >/dev/null && echo is-tty"));
    assert_eq!(done(&s, a), End::Success);
    let b = s.submit(job("exit 3"));
    assert_eq!(done(&s, b), End::Failed(3));
    let o = out.lock().unwrap();
    assert!(o.contains("한글") && o.contains("is-tty"), "{o}");
}

#[test]
fn stop_ends_the_whole_tree_even_detached() {
    let (s, out) = sup();
    // 하나는 평범한 자식, 하나는 세션을 떠난 데몬, 하나는 TERM을 무시한다.
    let id = s.submit(job(
        "sleep 98761 & (setsid sleep 98762 &) ; sh -c 'trap \"\" TERM; echo ready; sleep 98763; sleep 98763' & wait",
    ));
    until(&s, "준비", |_| out.lock().unwrap().contains("ready") && alive("sleep 98763") && alive("sleep 98762"));
    until(&s, "자손 세기", |s| s.jobs()[0].processes >= 4 && s.jobs()[0].memory > 0);
    s.stop(id);
    assert_eq!(done(&s, id), End::Stopped);
    for m in ["sleep 98761", "sleep 98762", "sleep 98763"] {
        assert!(!alive(m), "{m}가 남아 있음");
    }
}

#[test]
fn leftovers_are_cleaned_after_normal_exit() {
    let (s, _) = sup();
    let id = s.submit(job("(setsid sleep 98771 &); sleep 0.3"));
    assert_eq!(done(&s, id), End::Success);
    assert!(!alive("sleep 98771"));
}

#[test]
fn closing_leaves_nothing_behind() {
    let (s, _) = sup();
    s.submit(job("sleep 98781 & sleep 98781"));
    // 대화형 셸
    s.submit(job(""));
    until(&s, "시작", |_| alive("sleep 98781"));
    let t = Instant::now();
    drop(s);
    assert!(!alive("sleep 98781"));
    assert!(t.elapsed() < Duration::from_secs(5));
}

#[test]
fn missing_folder_is_reported() {
    let (s, _) = sup();
    let mut j = job("true");
    j.cwd = "/no/such".into();
    let id = s.submit(j);
    assert_eq!(done(&s, id), End::CouldNotStart(StartError::NoFolder("/no/such".into())));
}

#[test]
fn steps_run_in_order_and_stop_at_a_failure() {
    let d = std::env::temp_dir().join(format!("beanlens-steps-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let cp = d.join("cp.txt");
    let sh = |c: &str| beanlens_run::Step {
        argv: vec!["/bin/sh".into(), "-c".into(), c.into()],
        cwd: d.clone(),
        env: vec![("SECRET".into(), "it's $HOME".into())],
        ..Default::default()
    };
    let first = sh(&format!("echo one; printf 'a.jar:b c.jar\n' > '{}'", cp.display()));
    let last = beanlens_run::Step {
        classpath: vec!["/x/classes".into()],
        classpath_files: vec![cp.clone()],
        ..sh("echo \"[$SECRET][$CLASSPATH]\"")
    };
    let (s, out) = sup();
    let ok = s.submit(JobSpec { steps: vec![first, last], ..job("") });
    assert_eq!(done(&s, ok), End::Success);
    let text = out.lock().unwrap().clone();
    assert!(text.contains("one") && text.contains("[it's $HOME][/x/classes:a.jar:b c.jar]"), "{text}");
    assert!(!cp.exists());

    let bad = s.submit(JobSpec { steps: vec![sh("exit 3"), sh("echo never")], ..job("") });
    assert_eq!(done(&s, bad), End::Failed(3));
    assert!(!out.lock().unwrap().contains("never"));
    std::fs::remove_dir_all(&d).unwrap();
}

/// 화면이 기다리지 않는다. 읽지 않는 프로그램에 많이 붙여넣어도, 그동안 다른 작업도 그대로 다룰 수 있다.
#[test]
fn a_program_that_does_not_read_blocks_nobody() {
    let (s, out) = sup();
    let deaf = s.submit(job("stty raw -echo; echo deaf; sleep 2; head -c 300000 | wc -c"));
    until(&s, "준비", |_| out.lock().unwrap().contains("deaf"));
    let t = Instant::now();
    s.write(deaf, &vec![b'x'; 300_000]);
    let other = s.submit(job("echo other"));
    assert!(t.elapsed() < Duration::from_millis(50), "{:?}", t.elapsed());
    assert_eq!(done(&s, other), End::Success);
    assert!(!info(&s, deaf).is_done() && t.elapsed() < Duration::from_secs(2));
    assert_eq!(done(&s, deaf), End::Success);
    assert!(out.lock().unwrap().contains("300000"));
}

/// 터미널을 열어 직접 띄운 에이전트도 알아보고, 나가면 다시 보통 터미널이다.
#[test]
fn an_agent_started_in_a_terminal_is_noticed() {
    let d = std::env::temp_dir().join(format!("beanlens-agent-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    // `sleep`을 이름만 바꿔 베끼면, 이름으로 할 일을 정하는 배포판에서는 돌지 않는다.
    let agent = d.join("claude");
    std::fs::write(&agent, "#!/bin/sh\nsleep $1\n").unwrap();
    std::fs::set_permissions(&agent, PermissionsExt::from_mode(0o755)).unwrap();
    let (s, _) = sup();
    let id = s.submit(job(""));
    assert!(!info(&s, id).agent);
    s.write(id, format!("'{}' 1.5\n", agent.display()).as_bytes());
    until(&s, "에이전트로 알아보기", |s| info(s, id).agent);
    until(&s, "보통 터미널로 돌아오기", |s| !info(s, id).agent);
    assert!(info(&s, s.submit(job("claude --help"))).agent);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn only_finished_jobs_can_be_removed() {
    let (s, _) = sup();
    let id = s.submit(job("sleep 30"));
    s.remove(id);
    assert_eq!(s.jobs().len(), 1);
    s.stop(id);
    done(&s, id);
    s.remove(id);
    assert!(s.jobs().is_empty());
}

#[test]
fn every_installed_shell_runs_the_command_and_reports_its_exit() {
    let found = shells();
    assert!(!found.is_empty() && usual_shell(&found).is_some());
    for shell in found {
        let (s, out) = sup();
        let a = s.submit(JobSpec { shell: Some(shell.clone()), ..job("echo 'from shell' 한글") });
        assert_eq!(done(&s, a), End::Success, "{}", shell.name);
        let b = s.submit(JobSpec { shell: Some(shell.clone()), ..job("exit 7") });
        assert_eq!(done(&s, b), End::Failed(7), "{}", shell.name);
        assert!(out.lock().unwrap().contains("from shell"), "{}", shell.name);
    }
}

#[test]
fn a_terminal_opens_in_the_chosen_shell() {
    let (s, out) = sup();
    let shell = Shell::at(std::path::Path::new("/bin/bash"));
    let a = s.submit(JobSpec { shell: Some(shell), ..job("") });
    s.write(a, b"echo in-$((6*7))-$BASH_VERSINFO\n");
    until(&s, "출력", |_| out.lock().unwrap().contains("in-42-"));
    s.stop(a);
    done(&s, a);
}
