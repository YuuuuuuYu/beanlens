//! 진짜 Spring Boot 애플리케이션을 실행하고 디버깅한다.
//! 의존성을 내려받아야 하므로 `BEANLENS_E2E`가 있을 때만 돈다. CI가 매번 돌린다.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod util;

use beanlens_core::{http, index::Index, project::Project, text::Lang};
use beanlens_debug::*;
use beanlens_run::{End, JobState};
use std::path::{Path, PathBuf};
use std::time::Duration;
use util::*;

const LIMIT: Duration = Duration::from_secs(600);

fn copy(from: &Path, to: &Path, skip: &str) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (p, n) = (e.path(), e.file_name());
        if p.is_dir() {
            copy(&p, &to.join(&n), skip);
        } else if !n.to_string_lossy().ends_with(skip) {
            std::fs::copy(&p, to.join(&n)).unwrap();
        }
    }
}

/// `skip`으로 끝나는 빌드 파일을 빼고 복사한다.
fn project(skip: &str) -> Option<(tempfile::TempDir, PathBuf)> {
    std::env::var_os("BEANLENS_E2E")?;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap().join("shop");
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/boot"), &root, skip);
    Some((d, root))
}

const CONTROLLER: &str = "api/src/main/java/com/shop/OrderController.java";
const SERVICE: &str = "order/src/main/java/com/shop/order/OrderService.java";

fn app(root: &Path) {
    let bps = vec![
        breakpoint(root, 1, "api/src/main/java/com/shop/ShopApplication.java", "start"),
        breakpoint(root, 2, CONTROLLER, "controller"),
        breakpoint(root, 3, SERVICE, "found"),
    ];
    let place = breakpoint(root, 9, SERVICE, "place").line;
    let after = breakpoint(root, 9, CONTROLLER, "after").line;
    let mut s = debug(root, "Shop local", bps, LIMIT);

    let stop = s.stop();
    assert_eq!((stop.frames[0].class.as_str(), stop.frames[0].method.as_str()), ("ShopApplication", "main"));
    s.d.send(Command::Continue);
    s.wait_text("Tomcat started on port ");
    s.wait_text("Started ShopApplication");
    s.wait_text("주문 서버 준비");
    assert!(s.text().contains("\"local\""), "프로필이 전달되지 않았다");
    let text = s.text();
    let port: u16 = text
        .split("Tomcat started on port ")
        .nth(1)
        .unwrap()
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap();
    // 코드에서 만든 요청 초안을 그대로 보낸다. 포트만 이번에 뜬 것으로 바꾼다.
    let p = Project::open(root).unwrap();
    let ix = Index::build(&p);
    let entry = ix.entries.iter().find(|e| e.label == "POST /orders").unwrap();
    let draft = http::draft(Lang::En, &p, &ix, entry, None);
    assert_eq!(draft, "POST http://localhost:8080/orders?product=\n");
    let text = draft.replace(":8080", &format!(":{port}")).replace("product=", "product=마우스 mouse");
    let (tx, answer) = std::sync::mpsc::channel();
    let _sending = http::send(&http::parse(&text).unwrap(), move |r| drop(tx.send(r))).unwrap();

    let stop = s.stop();
    assert_eq!((stop.frames[0].class.as_str(), stop.breakpoints.as_slice()), ("OrderController", &[2][..]));
    let own = stop.frames.iter().filter(|f| f.file.is_some()).count();
    assert_eq!(own, 1, "요청 스레드에는 프로젝트 코드가 하나뿐이다");
    let this = s.locals(0).into_iter().find(|v| v.name == "this").unwrap();
    let fields = s.inside(&this);
    assert_eq!(get(&fields, "greeting").value.text, "\"안녕\"");
    let service = get(&fields, "service");
    assert_eq!((service.value.ty.as_str(), service.value.note), ("OrderService", Some(Note::Proxy)));
    let names: Vec<_> = s.inside(service).into_iter().map(|v| v.name).collect();
    assert_eq!(names, ["orders", "em"], "프록시를 펼치면 원래 객체가 나와야 한다");

    // 트랜잭션 프록시를 지나 서비스의 첫 줄로 들어간다.
    let stop = s.step(Depth::Into);
    assert_eq!((stop.frames[0].class.as_str(), stop.frames[0].line), ("OrderService", Some(place)));
    let own: Vec<_> = stop.frames.iter().filter(|f| f.file.is_some()).map(|f| f.class.as_str()).collect();
    assert_eq!(own, ["OrderService", "OrderController"]);

    s.d.send(Command::Continue);
    let stop = s.stop();
    assert_eq!(stop.breakpoints, [3]);
    let v = s.locals(0);
    let found = get(&v, "found");
    assert!(found.value.text.contains("product=\"마우스 mouse\""), "{:?}", found.value);
    let before = s.text().matches("select").count();
    let fields = s.inside(found);
    let member = get(&fields, "member");
    assert_eq!((member.value.ty.as_str(), member.value.note), ("Member", Some(Note::NotLoaded)));
    assert_eq!(get(&fields, "tags").value.note, Some(Note::NotLoaded));
    assert_eq!(s.text().matches("select").count(), before, "변수를 보는 것만으로 SQL이 나가면 안 된다");

    // 메서드 끝에서 한 줄 가면 커밋을 지나 컨트롤러로 돌아온다.
    let mut stop = s.step(Depth::Over);
    if stop.frames[0].class == "OrderService" {
        stop = s.step(Depth::Over);
    }
    assert_eq!(stop.frames[0].class, "OrderController");
    if stop.frames[0].line != Some(after) {
        stop = s.step(Depth::Over);
    }
    assert_eq!(stop.frames[0].line, Some(after));
    s.d.send(Command::Continue);
    let answer = answer.recv_timeout(LIMIT).unwrap().unwrap();
    assert_eq!((answer.status, answer.text().as_deref()), (200, Some("안녕 1")));

    let job = s.job;
    s.sup.stop(job);
    assert_eq!(s.wait_done(), JobState::Done(End::Stopped));
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err(), "멈추면 애플리케이션도 끝나야 한다");
}

fn one_test(root: &Path) {
    let bp = breakpoint(root, 1, "order/src/test/java/com/shop/order/OrderTest.java", "test");
    let mut s = debug(root, "order test", vec![bp], LIMIT);
    let stop = s.stop();
    assert_eq!(stop.frames[0].method, "keepsTheProduct");
    assert!(get(&s.locals(0), "order").value.text.contains("mouse"));
    s.d.send(Command::Continue);
    assert_eq!(s.wait_done(), JobState::Done(End::Success), "고른 테스트만 돌아야 한다\n{}", s.text());
}

#[test]
fn gradle_application() {
    let Some((_d, root)) = project("pom.xml") else { return };
    app(&root);
}

#[test]
fn gradle_test() {
    let Some((_d, root)) = project("pom.xml") else { return };
    one_test(&root);
}

#[test]
fn maven_application() {
    let Some((_d, root)) = project(".gradle") else { return };
    app(&root);
}

#[test]
fn maven_test() {
    let Some((_d, root)) = project(".gradle") else { return };
    one_test(&root);
}
