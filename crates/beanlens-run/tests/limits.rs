#![cfg(unix)]
use beanlens_run::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Out = Arc<Mutex<String>>;

fn sup(limits: Limits) -> (Supervisor, Out) {
    let out: Out = Default::default();
    let o = out.clone();
    (Supervisor::new(limits, Arc::new(move |_, b| o.lock().unwrap().push_str(&String::from_utf8_lossy(b)))), out)
}

fn job(kind: JobKind, cmd: &str) -> JobSpec {
    JobSpec {
        title: cmd.into(),
        command: cmd.into(),
        cwd: std::env::temp_dir(),
        kind,
        memory_limit: None,
        time_limit: None,
        rows: 24,
        cols: 80,
        ..Default::default()
    }
}

fn state(s: &Supervisor, id: JobId) -> JobState {
    s.jobs().into_iter().find(|j| j.id == id).unwrap().state
}

fn until(s: &mut Supervisor, what: &str, f: impl Fn(&Supervisor) -> bool) {
    let t = Instant::now();
    while !f(s) {
        assert!(t.elapsed() < Duration::from_secs(15), "시간 초과: {what} {:#?}", s.jobs());
        std::thread::sleep(Duration::from_millis(30));
        s.tick();
    }
}

fn done(s: &mut Supervisor, id: JobId) -> End {
    until(s, "끝나기", |s| matches!(state(s, id), JobState::Done(_)));
    match state(s, id) {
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
    let (mut s, out) = sup(Limits::default());
    let a = s.submit(job(JobKind::Command, "echo 한글; tty >/dev/null && echo is-tty"));
    assert_eq!(done(&mut s, a), End::Success);
    let b = s.submit(job(JobKind::Command, "exit 3"));
    assert_eq!(done(&mut s, b), End::Failed(3));
    let o = out.lock().unwrap();
    assert!(o.contains("한글") && o.contains("is-tty"), "{o}");
}

#[test]
fn only_so_many_agents_at_once() {
    let (mut s, _) = sup(Limits { max_agents: 2, memory_budget: None });
    let ids: Vec<_> = (0..5).map(|_| s.submit(job(JobKind::Agent, "sleep 0.4"))).collect();
    let mut most = 0;
    let t = Instant::now();
    while s.is_active() {
        assert!(t.elapsed() < Duration::from_secs(20));
        most = most.max(s.jobs().iter().filter(|j| j.state == JobState::Running).count());
        std::thread::sleep(Duration::from_millis(20));
        s.tick();
    }
    assert_eq!(most, 2);
    assert!(ids.iter().all(|i| state(&s, *i) == JobState::Done(End::Success)));
}

#[test]
fn terminal_does_not_wait_for_agents() {
    let (mut s, _) = sup(Limits::default());
    let a = s.submit(job(JobKind::Agent, "sleep 30"));
    let b = s.submit(job(JobKind::Agent, "sleep 30"));
    let c = s.submit(job(JobKind::Command, "sleep 30"));
    assert_eq!(state(&s, a), JobState::Running);
    assert_eq!(state(&s, b), JobState::Waiting(WaitReason::Slot));
    assert_eq!(state(&s, c), JobState::Running);
    // 자리를 늘리면 바로 시작한다.
    s.set_limits(Limits { max_agents: 2, memory_budget: None });
    assert_eq!(state(&s, b), JobState::Running);
}

#[test]
fn stop_ends_the_whole_tree_even_detached() {
    let (mut s, out) = sup(Limits::default());
    // 하나는 평범한 자식, 하나는 세션을 떠난 데몬, 하나는 TERM을 무시한다.
    let id = s.submit(job(
        JobKind::Agent,
        "sleep 98761 & (setsid sleep 98762 &) ; sh -c 'trap \"\" TERM; echo ready; sleep 98763; sleep 98763' & wait",
    ));
    until(&mut s, "준비", |_| out.lock().unwrap().contains("ready") && alive("sleep 98763") && alive("sleep 98762"));
    s.tick();
    assert!(s.jobs()[0].processes >= 4 && s.jobs()[0].memory > 0, "{:?}", s.jobs());
    s.stop(id);
    assert_eq!(done(&mut s, id), End::Stopped);
    for m in ["sleep 98761", "sleep 98762", "sleep 98763"] {
        assert!(!alive(m), "{m}가 남아 있음");
    }
}

#[test]
fn leftovers_are_cleaned_after_normal_exit() {
    let (mut s, _) = sup(Limits::default());
    let id = s.submit(job(JobKind::Agent, "(setsid sleep 98771 &); sleep 0.3"));
    assert_eq!(done(&mut s, id), End::Success);
    assert!(!alive("sleep 98771"));
}

#[test]
fn memory_and_time_limits() {
    let (mut s, _) = sup(Limits::default());
    let mut j = job(JobKind::Agent, "python3 -c \"import time; x = bytearray(200_000_000); time.sleep(30)\"");
    j.memory_limit = Some(100_000_000);
    let a = s.submit(j);
    assert_eq!(done(&mut s, a), End::MemoryLimit);
    let mut j = job(JobKind::Agent, "sleep 30");
    j.time_limit = Some(Duration::from_millis(300));
    let b = s.submit(j);
    assert_eq!(done(&mut s, b), End::TimeLimit);
}

#[test]
fn budget_holds_back_new_agents() {
    let (mut s, _) = sup(Limits { max_agents: 4, memory_budget: Some(100_000_000) });
    let a = s.submit(job(JobKind::Agent, "python3 -c \"import time; x = bytearray(200_000_000); time.sleep(30)\""));
    until(&mut s, "메모리 사용", |s| s.total_memory() > 100_000_000);
    let b = s.submit(job(JobKind::Agent, "echo hi"));
    assert_eq!(state(&s, b), JobState::Waiting(WaitReason::Memory));
    s.stop(a);
    assert_eq!(done(&mut s, b), End::Success);
}

#[test]
fn closing_leaves_nothing_behind() {
    let (mut s, _) = sup(Limits::default());
    s.submit(job(JobKind::Command, "sleep 98781 & sleep 98781"));
    // 대화형 셸
    s.submit(job(JobKind::Command, ""));
    until(&mut s, "시작", |_| alive("sleep 98781"));
    let t = Instant::now();
    drop(s);
    assert!(!alive("sleep 98781"));
    assert!(t.elapsed() < Duration::from_secs(5));
}

#[test]
fn missing_folder_is_reported() {
    let (mut s, _) = sup(Limits::default());
    let mut j = job(JobKind::Command, "true");
    j.cwd = "/no/such".into();
    let id = s.submit(j);
    assert!(matches!(state(&s, id), JobState::Done(End::CouldNotStart(_))));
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
    let (mut s, out) = sup(Limits::default());
    let ok = s.submit(JobSpec { steps: vec![first, last], ..job(JobKind::Command, "") });
    assert_eq!(done(&mut s, ok), End::Success);
    let text = out.lock().unwrap().clone();
    assert!(text.contains("one") && text.contains("[it's $HOME][/x/classes:a.jar:b c.jar]"), "{text}");
    assert!(!cp.exists());

    let bad = s.submit(JobSpec { steps: vec![sh("exit 3"), sh("echo never")], ..job(JobKind::Command, "") });
    assert_eq!(done(&mut s, bad), End::Failed(3));
    assert!(!out.lock().unwrap().contains("never"));
    std::fs::remove_dir_all(&d).unwrap();
}
