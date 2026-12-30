//! Kotlin. 인라인 함수가 만드는 가짜 줄에 멈추지 않는지 본다. `kotlinc`가 있을 때만 돈다.
#![allow(clippy::unwrap_used)]

use beanlens_debug::*;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn kotlinc() -> Option<PathBuf> {
    let name = if cfg!(windows) { "kotlinc.bat" } else { "kotlinc" };
    let found = std::env::var_os("KOTLINC")
        .map(PathBuf::from)
        .or_else(|| std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file()));
    assert!(found.is_some() || std::env::var_os("BEANLENS_NEED_KOTLIN").is_none(), "kotlinc가 필요하다");
    found.and_then(|p| p.canonicalize().ok())
}

fn line(name: &str) -> u32 {
    let s = include_str!("fixtures/kotlin/Shop.kt");
    s.lines().position(|l| l.ends_with(&format!("break:{name}"))).unwrap() as u32 + 1
}

fn stop(rx: &Receiver<Event>) -> Stop {
    loop {
        match rx.recv_timeout(Duration::from_secs(30)).unwrap() {
            Event::Stopped(s) => return s,
            Event::Disconnected | Event::Failed(_) => panic!("먼저 끝났다"),
            _ => {}
        }
    }
}

fn locals(d: &Debugger, rx: &Receiver<Event>) -> Vec<Variable> {
    d.send(Command::Locals { frame: 0 });
    loop {
        if let Event::Locals { vars, .. } = rx.recv_timeout(Duration::from_secs(30)).unwrap() {
            return vars;
        }
    }
}

#[test]
fn stays_on_the_lines_people_wrote() {
    let Some(kotlinc) = kotlinc() else { return };
    let dir = tempfile::tempdir().unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kotlin/Shop.kt");
    let jar = dir.path().join("shop.jar");
    let ok = Process::new(&kotlinc).arg(src).arg("-include-runtime").arg("-d").arg(&jar).status().unwrap();
    assert!(ok.success());

    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let on: Sink = Arc::new(move |e| drop(tx.lock().unwrap().send(e)));
    let (d, port) = Debugger::listen(Sources { packages: vec!["com.shop".into()] }, on).unwrap();
    let bp = |id, name| Breakpoint { id, package: "com.shop".into(), file: "Shop.kt".into(), line: line(name) };
    d.send(Command::Breakpoints(vec![bp(1, "map"), bp(2, "each")]));
    let mut child = Process::new("java")
        .arg(format!("-agentlib:jdwp=transport=dt_socket,server=n,suspend=y,address=127.0.0.1:{port}"))
        .arg("-cp")
        .arg(&jar)
        .arg("com.shop.ShopKt")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();

    let s = stop(&rx);
    assert_eq!((s.frames[0].method.as_str(), s.frames[0].line), ("total", Some(line("map"))));
    let names: Vec<_> = locals(&d, &rx).into_iter().map(|v| v.name).collect();
    assert_eq!(names, ["this", "items"], "컴파일러가 만든 변수는 보이지 않는다");

    // 한 줄씩 가면 소스에 있는 줄만, 앞에서 뒤로 지나간다.
    let mut seen = vec![line("map")];
    while *seen.last().unwrap() < line("sum") {
        d.send(Command::Step(Depth::Over));
        let s = stop(&rx);
        assert_eq!(s.frames[0].method, "total");
        let l = s.frames[0].line.expect("줄");
        assert!((line("map")..=line("sum")).contains(&l), "{l}");
        seen.push(l);
        assert!(seen.len() < 40, "{seen:?}");
    }
    let mut lines = seen.clone();
    lines.dedup();
    assert!(lines.contains(&line("filter")), "{seen:?}");
    let v = locals(&d, &rx);
    let prices = v.iter().find(|v| v.name == "prices").unwrap();
    assert_eq!(prices.value.len, Some(2));

    for name in ["\"키보드\"", "\"mouse\""] {
        d.send(Command::Continue);
        let s = stop(&rx);
        assert_eq!((s.frames[0].line, s.breakpoints.as_slice()), (Some(line("each")), &[2][..]));
        let item = locals(&d, &rx).into_iter().find(|v| v.name == "item").unwrap();
        assert_eq!(item.value.ty, "Item");
        assert!(item.value.text.starts_with(&format!("name={name}")), "{}", item.value.text);
    }
    let _ = child.kill();
    let _ = child.wait();
}
