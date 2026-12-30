//! 임시: Windows에서 예전 방식과 새 방식의 시간을 잰다.
#![cfg(windows)]
use beanlens_run::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn tree(n: usize) -> (Supervisor, JobId) {
    let mut s = Supervisor::new(Limits { max_agents: 9, memory_budget: None }, Arc::new(|_, _| {}));
    let command =
        format!("(for /L %i in (1,1,{n}) do @start /b ping -n 300 127.0.0.1 >nul)& ping -n 300 127.0.0.1 >nul");
    let id = s.submit(JobSpec {
        command,
        kind: JobKind::Agent,
        cwd: std::env::temp_dir(),
        rows: 24,
        cols: 80,
        ..Default::default()
    });
    s.write(id, b"\x1b[1;1R");
    let t = Instant::now();
    while s.jobs()[0].processes < n + 1 {
        assert!(t.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(100));
        s.tick();
    }
    (s, id)
}

#[test]
fn probe() {
    let mut say = vec![];
    for n in [3, 12] {
        // 예전: sysinfo가 하나마다 taskkill을 띄운다
        let (mut s, _) = tree(n);
        let mut sys = sysinfo::System::new();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let pids: Vec<_> = sys
            .processes()
            .values()
            .filter(|p| p.name().to_string_lossy().eq_ignore_ascii_case("ping.exe"))
            .map(|p| p.pid())
            .collect();
        let t = Instant::now();
        for p in &pids {
            sys.process(*p).unwrap().kill();
        }
        say.push(format!("old {} procs {:?}", pids.len(), t.elapsed()));
        s.shutdown();
        // 새것
        let (mut s, id) = tree(n);
        let count = s.jobs()[0].processes;
        let t = Instant::now();
        s.stop(id);
        let blocked = t.elapsed();
        while !matches!(s.jobs()[0].state, JobState::Done(_)) {
            std::thread::sleep(Duration::from_millis(40));
            s.tick();
        }
        say.push(format!("new {count} procs block {blocked:?} done {:?}", t.elapsed()));
        let (mut s, _) = tree(1);
        let t = Instant::now();
        for _ in 0..20 {
            s.tick();
        }
        say.push(format!("tick {:?}", t.elapsed() / 20));
    }
    for page in [20932, 51932, 932, 936, 950, 1251, 949] {
        let o = std::process::Command::new("cmd").args(["/C", &format!("chcp {page}")]).output().unwrap();
        say.push(format!("chcp {page} {}", o.status.success()));
    }
    println!("::notice title=probe::{}", say.join(" / "));
}
