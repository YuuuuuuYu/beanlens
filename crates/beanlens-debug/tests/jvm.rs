//! 진짜 JVM을 띄워 확인한다. JDK가 없으면 건너뛴다(CI에서는 `BEANLENS_NEED_JDK`로 막는다).
#![allow(clippy::unwrap_used)]

use beanlens_debug::*;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn have(tool: &str) -> bool {
    let ok = Process::new(tool).arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok();
    assert!(ok || std::env::var_os("BEANLENS_NEED_JDK").is_none(), "{tool}가 필요하다");
    ok
}

fn compile() -> Option<&'static Path> {
    static DIR: OnceLock<Option<tempfile::TempDir>> = OnceLock::new();
    DIR.get_or_init(|| {
        if !have("javac") {
            return None;
        }
        let d = tempfile::tempdir().unwrap();
        let src = fixture("java/com/shop");
        let run = |args: &[&str], files: &[&str]| {
            let s = Process::new("javac")
                .args(["-encoding", "UTF-8", "-d"])
                .arg(d.path())
                .arg("-cp")
                .arg(d.path())
                .args(args)
                .args(files.iter().map(|f| src.join(f)))
                .status()
                .unwrap();
            assert!(s.success());
        };
        run(&["-g"], &["Main.java", "OrderService.java", "../../org/unknown/Transactions.java"]);
        run(&["-g:none"], &["OrderService$$SpringCGLIB$$0.java"]);
        Some(d)
    })
    .as_ref()
    .map(|d| d.path())
}

/// `// break:이름`이 있는 줄
fn line(file: &str, name: &str) -> u32 {
    let s = std::fs::read_to_string(fixture(file)).unwrap();
    s.lines().position(|l| l.ends_with(&format!("break:{name}"))).unwrap_or_else(|| panic!("{name}")) as u32 + 1
}

fn bp(id: u64, file: &str, name: &str) -> Breakpoint {
    let path = format!("java/com/shop/{file}");
    Breakpoint { id, package: "com.shop".into(), file: file.into(), line: line(&path, name) }
}

struct Run {
    d: Debugger,
    rx: Receiver<Event>,
    child: Child,
    bound: Vec<(u64, usize)>,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn sink() -> (Sink, Receiver<Event>) {
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    (Arc::new(move |e| drop(tx.lock().unwrap().send(e))), rx)
}

fn sources() -> Sources {
    Sources { packages: vec!["com.shop".into()] }
}

fn agent(port: u16) -> String {
    format!("-agentlib:jdwp=transport=dt_socket,server=n,suspend=y,address=127.0.0.1:{port}")
}

fn start(cp: &Path, main: &str, bps: Vec<Breakpoint>) -> Run {
    let (on, rx) = sink();
    let (d, port) = Debugger::listen(sources(), on).unwrap();
    d.send(Command::Breakpoints(bps));
    let child = Process::new("java")
        .arg(agent(port))
        .arg("-cp")
        .arg(cp)
        .arg(main)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    Run { d, rx, child, bound: vec![] }
}

impl Run {
    fn next(&mut self) -> Event {
        loop {
            match self.rx.recv_timeout(WAIT).expect("디버거가 답하지 않는다") {
                Event::Bound { id, places } => self.bound.push((id, places)),
                Event::Connected(_) | Event::Resumed => {}
                e => return e,
            }
        }
    }

    fn stop(&mut self) -> Stop {
        match self.next() {
            Event::Stopped(s) => s,
            e => panic!("멈춰야 하는데 {e:?}"),
        }
    }

    fn go(&mut self) -> Stop {
        self.d.send(Command::Continue);
        self.stop()
    }

    fn step(&mut self, d: Depth) -> Stop {
        self.d.send(Command::Step(d));
        self.stop()
    }

    fn locals(&mut self, frame: usize) -> Vec<Variable> {
        self.d.send(Command::Locals { frame });
        match self.next() {
            Event::Locals { vars, .. } => vars,
            e => panic!("{e:?}"),
        }
    }

    fn inside(&mut self, v: &Variable) -> Vec<Variable> {
        self.d.send(Command::Children { object: v.value.object.expect("펼칠 수 있는 값") });
        match self.next() {
            Event::Children { vars, .. } => vars,
            e => panic!("{e:?}"),
        }
    }

    fn finish(&mut self) -> String {
        self.d.send(Command::Continue);
        assert_eq!(self.next(), Event::Disconnected);
        let mut s = String::new();
        std::io::Read::read_to_string(self.child.stdout.as_mut().unwrap(), &mut s).unwrap();
        s
    }
}

fn top(s: &Stop) -> (String, u32) {
    let f = &s.frames[0];
    (format!("{}.{}", f.class, f.method), f.line.unwrap_or(0))
}

fn get<'a>(v: &'a [Variable], n: &str) -> &'a Variable {
    v.iter().find(|x| x.name == n).unwrap_or_else(|| panic!("{n} 없음: {v:#?}"))
}

#[test]
fn stops_steps_and_shows_values() {
    let Some(cp) = compile() else { return };
    let bps = vec![
        bp(1, "Main.java", "startup"),
        bp(2, "OrderService.java", "sum"),
        Breakpoint { id: 3, package: "com.shop".into(), file: "OrderService.java".into(), line: 1 },
        Breakpoint { id: 4, package: "com.other".into(), file: "OrderService.java".into(), line: 13 },
    ];
    let mut r = start(cp, "com.shop.Main", bps);

    // main보다 먼저 도는 정적 초기화에도 멈춘다.
    let s = r.stop();
    assert_eq!((top(&s).0.as_str(), s.breakpoints.clone()), ("Main.start", vec![1]));
    assert_eq!(s.thread, "main");

    let s = r.go();
    assert_eq!(top(&s), ("OrderService.place".into(), line("java/com/shop/OrderService.java", "sum")));
    assert!(r.bound.contains(&(1, 1)) && r.bound.contains(&(2, 1)), "{:?}", r.bound);
    assert!(
        !r.bound.iter().any(|(id, n)| (*id == 3 || *id == 4) && *n > 0),
        "코드가 없는 줄과 다른 패키지: {:?}",
        r.bound
    );
    // 프록시와 라이브러리 프레임에는 줄이 없고, 부른 쪽에는 있다.
    let own: Vec<_> = s.frames.iter().filter(|f| f.line.is_some()).map(|f| f.class.as_str()).collect();
    assert_eq!(own, ["OrderService", "Main"]);
    assert!(s.frames.iter().any(|f| f.class == "Transactions" && f.package == "org.unknown"));
    let caller = s.frames.len() - 1;

    let v = r.locals(0);
    let shown: Vec<_> = v.iter().map(|v| (v.name.as_str(), v.kind)).collect();
    use VarKind::*;
    assert_eq!(
        shown,
        [
            ("this", This),
            ("order", Argument),
            ("count", Argument),
            ("lines", Local),
            ("text", Local),
            ("numbers", Local),
            ("tags", Local),
            ("many", Local)
        ],
        "아직 값이 없는 total과 범위를 벗어난 i는 빼야 한다"
    );
    assert_eq!(get(&v, "count").value.text, "3");
    assert_eq!(get(&v, "text").value.text, "\"주문 \\\"keyboard\\\"\\n\"");
    let order = get(&v, "order");
    // toString()은 예외를 던진다. 부르지 않았다는 뜻이다.
    assert_eq!(
        (order.value.ty.as_str(), order.value.text.as_str()),
        ("Order", "name=\"keyboard\", price=12900.50, memo=null, id=1")
    );
    let o = r.inside(order);
    assert_eq!(get(&o, "price").value.text, "12900.50");
    assert_eq!(get(&o, "day").value.text, "2026-12-24");
    assert_eq!((get(&o, "status").value.ty.as_str(), get(&o, "status").value.text.as_str()), ("Status", "PAID"));
    assert_eq!((get(&o, "memo").value.ty.as_str(), get(&o, "memo").value.text.as_str()), ("String", "null"));
    assert_eq!(get(&o, "id").value.text, "1");
    let lines = get(&v, "lines");
    assert_eq!((lines.value.ty.as_str(), lines.value.len), ("ArrayList", Some(3)));
    assert_eq!(r.inside(lines).len(), 3);
    let numbers = r.inside(get(&v, "numbers"));
    assert_eq!(numbers.iter().map(|n| n.value.text.as_str()).collect::<Vec<_>>(), ["1", "2", "3"]);
    assert_eq!(numbers[0].value.ty, "int");
    assert_eq!(r.inside(get(&v, "tags"))[0].value.text, "\"new\"");
    let many = get(&v, "many");
    assert_eq!((many.value.len, r.inside(many).len()), (Some(300), 200), "너무 많으면 앞부분만");
    let this = r.inside(get(&v, "this"));
    let stock = r.inside(get(&this, "stock"));
    let stock: Vec<_> = stock.iter().map(|x| (x.name.as_str(), x.value.text.as_str())).collect();
    assert_eq!(stock, [("\"keyboard\"", "3"), ("\"mouse\"", "null")]);
    // 부른 쪽 프레임. 프록시를 펼치면 원래 객체가 나온다.
    let v = r.locals(caller);
    let service = get(&v, "service");
    assert_eq!((service.value.ty.as_str(), service.value.note), ("OrderService", Some(Note::Proxy)));
    assert_eq!(get(&r.inside(service), "stock").value.len, Some(2));

    // 한 줄 실행
    let s = r.step(Depth::Into);
    assert_eq!(top(&s).0, "OrderService.sum");
    assert!(s.breakpoints.is_empty());
    let s = r.step(Depth::Out);
    assert_eq!(top(&s).0, "OrderService.place");
    let ret = line("java/com/shop/OrderService.java", "return");
    let s = if top(&s).1 == ret { s } else { r.step(Depth::Over) };
    assert_eq!(top(&s).1, ret);
    assert_eq!(get(&r.locals(0), "total").value.text, "3");
    // 끝에서 한 줄 더 가면 프록시를 지나 부른 곳으로 나온다.
    let s = r.step(Depth::Over);
    assert_eq!(top(&s).0, "Main.main");
    let out = r.finish();
    assert!(out.contains("total 3") && out.contains("done 4"), "{out}");
}

#[test]
fn steps_into_through_a_proxy() {
    let Some(cp) = compile() else { return };
    let mut r = start(cp, "com.shop.Main", vec![bp(1, "Main.java", "call")]);
    let s = r.stop();
    assert_eq!(top(&s).0, "Main.main");
    let s = r.step(Depth::Into);
    // 인자를 만드는 Order 생성자를 먼저 지날 수 있다.
    let mut at = top(&s);
    for _ in 0..12 {
        if at.0 == "OrderService.place" {
            break;
        }
        at = top(&r.step(if at.0 == "Main.main" { Depth::Into } else { Depth::Out }));
    }
    assert_eq!(at, ("OrderService.place".into(), line("java/com/shop/OrderService.java", "place")));
    r.finish();
}

#[test]
fn lambdas_and_anonymous_classes() {
    let Some(cp) = compile() else { return };
    let mut r = start(cp, "com.shop.Main", vec![bp(1, "Main.java", "lambda"), bp(2, "Main.java", "anonymous")]);
    assert_eq!(top(&r.stop()).0, "Main.main");
    for want in ["\"b\"", "\"a\""] {
        let s = r.go();
        assert!(top(&s).0.contains("lambda"), "{:?}", top(&s));
        assert_eq!(get(&r.locals(0), "n").value.text, want);
    }
    assert_eq!(top(&r.go()).0, "Main$1.run");
    // 실행 중에 중단점을 모두 풀면 더 멈추지 않는다.
    r.d.send(Command::Breakpoints(vec![]));
    r.finish();
}

#[test]
fn threads_that_stop_together_are_shown_one_by_one() {
    let Some(cp) = compile() else { return };
    let mut r = start(cp, "com.shop.Main", vec![bp(1, "Main.java", "worker")]);
    let mut seen = vec![r.stop().thread];
    while seen.len() < 4 {
        seen.push(r.go().thread);
    }
    seen.sort();
    assert_eq!(seen, ["worker-0", "worker-1", "worker-2", "worker-3"]);
    assert!(r.finish().contains("done 4"));
}

#[test]
fn breakpoints_can_be_added_after_classes_are_loaded() {
    let Some(cp) = compile() else { return };
    let mut r = start(cp, "com.shop.Main", vec![bp(1, "Main.java", "lambda")]);
    r.stop();
    r.d.send(Command::Breakpoints(vec![bp(2, "Main.java", "worker"), bp(3, "OrderService.java", "place")]));
    assert_eq!(top(&r.go()).0, "Worker.run");
    // OrderService는 이미 로드되어 있어서 바로 걸린다.
    assert!(r.bound.contains(&(3, 1)), "{:?}", r.bound);
}

/// 떠 있는 JVM에 붙었다가 떼면 프로그램은 계속 돈다.
#[test]
fn attaches_and_detaches() {
    let Some(cp) = compile() else { return };
    let mut child = Process::new("java")
        .arg("-agentlib:jdwp=transport=dt_socket,server=y,suspend=y,address=127.0.0.1:0")
        .arg("-cp")
        .arg(cp)
        .arg("com.shop.Main")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // "Listening for transport dt_socket at address: 12345"
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut l = String::new();
    std::io::BufRead::read_line(&mut out, &mut l).unwrap();
    let port = l.trim().rsplit([' ', ':']).next().unwrap().parse().unwrap();
    let (on, rx) = sink();
    let d = Debugger::attach("127.0.0.1", port, sources(), on).unwrap();
    d.send(Command::Breakpoints(vec![bp(1, "OrderService.java", "place")]));
    let t = Instant::now();
    loop {
        assert!(t.elapsed() < WAIT);
        if let Event::Stopped(s) = rx.recv_timeout(WAIT).unwrap() {
            assert_eq!(top(&s).0, "OrderService.place");
            break;
        }
    }
    drop(d);
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut out, &mut rest).unwrap();
    assert!(child.wait().unwrap().success() && rest.contains("done 4"), "{rest}");
}

/// 떠 있는 JVM의 클래스를 새 것으로 바꿔 끼우면 다음 호출부터 새 코드가 돌고, 중단점은 그대로 남는다.
#[test]
fn classes_are_swapped_in_while_running() {
    if !have("javac") {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let source = |price: &str, more: &str| {
        format!(
            "package com.shop;\npublic class Swap {{\n    static int price() {{\n        return {price};\n    }}\n    {more}\n    public static void main(String[] args) {{\n        int sum = 0;\n        for (int i = 0; i < 3; i++) sum = sum * 1000 + price();\n        System.out.println(\"sum \" + sum);\n    }}\n}}\n"
        )
    };
    let built = |name: &str, text: String| {
        let out = d.path().join(name);
        let src = out.join("Swap.java");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(&src, text).unwrap();
        let ok = Process::new("javac").args(["-g", "-d"]).arg(&out).arg(&src).status().unwrap();
        assert!(ok.success());
        out
    };
    let (old, new) = (built("old", source("1", "")), built("new", source("2", "")));
    let more = built("more", source("3", "static void added() {}"));
    let class =
        |dir: &Path| vec![("com.shop.Swap".to_string(), std::fs::read(dir.join("com/shop/Swap.class")).unwrap())];

    let at = Breakpoint { id: 1, package: "com.shop".into(), file: "Swap.java".into(), line: 4 };
    let mut r = start(&old, "com.shop.Swap", vec![at]);
    r.stop();
    // 메서드를 더한 것은 받아들이지 않고, 아무것도 바뀌지 않는다.
    r.d.send(Command::Redefine(class(&more)));
    assert_eq!(r.next(), Event::Redefined(Err(Refused::Shape)));
    r.bound.clear();
    r.d.send(Command::Redefine(class(&new)));
    assert_eq!(r.next(), Event::Redefined(Ok(1)));
    assert_eq!(r.bound, [(1, 1)], "중단점을 다시 건다");
    assert_eq!(top(&r.go()), ("Swap.price".to_string(), 4));
    r.go();
    // 첫 호출은 바꾸기 전에 시작한 것이라 옛 코드로 끝난다.
    assert!(r.finish().contains("sum 1002002"));
}

#[test]
fn a_wrong_address_is_reported() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (on, rx) = sink();
    let _d = Debugger::attach("127.0.0.1", port, sources(), on).unwrap();
    assert!(matches!(rx.recv_timeout(WAIT).unwrap(), Event::Failed(e) if e.contains(&port.to_string())));
}

/// 화면이 "걸 수 있다"고 한 줄에는 컴파일러도 번호를 남겨야 한다.
#[test]
fn breakable_lines_agree_with_the_compiler() {
    let Some(cp) = compile() else { return };
    let mut real = std::collections::HashMap::<String, std::collections::BTreeSet<u32>>::new();
    for e in std::fs::read_dir(cp.join("com/shop")).unwrap().flatten() {
        let o = Process::new("javap").args(["-l", "-p", "-v"]).arg(e.path()).output().unwrap();
        let s = String::from_utf8_lossy(&o.stdout).into_owned();
        let Some(file) = s.lines().find_map(|l| l.strip_prefix("SourceFile: ")) else { continue };
        let lines = s.lines().filter_map(|l| l.trim().strip_prefix("line ")?.split(':').next()?.parse().ok());
        real.entry(file.trim_matches('"').to_string()).or_default().extend(lines.collect::<Vec<u32>>());
    }
    for file in ["Main.java", "OrderService.java"] {
        let src = std::fs::read_to_string(fixture("java/com/shop").join(file)).unwrap();
        for l in 1..=src.lines().count() as u32 {
            if let Some(b) = beanlens_core::parse::lines::breakable(beanlens_core::facts::Lang::Java, &src, l) {
                assert!(real[file].contains(&b), "{file}:{l} → {b} {:?}", src.lines().nth(b as usize - 1));
            }
        }
    }
}
