//! IDE에 적힌 대로 진짜 Gradle과 자바를 띄운다. Windows에서도 돈다.

mod util;

use beanlens_core::charset::{Charset, Stream, UTF_8, find};
use beanlens_core::index::Index;
use beanlens_core::project::{Project, canonical};
use beanlens_core::run::{self, Launch, RunKind, output, why};
use beanlens_core::text::Lang;
use beanlens_run::{JobState, Limits, Supervisor};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use util::{spec, write};

/// Java 8로도 컴파일되는 글만 쓴다.
const MAIN: &str = r#"package com.shop;
public class Tool {
    public static void main(String[] args) throws Exception {
        String at = new java.io.File("").getAbsoluteFile().getName();
        System.out.println("RAN at [" + at + "] " + Class.forName("com.shop.Lib").getSimpleName());
    }
}
"#;

/// 스프링 애플리케이션이 로그를 쓰는 여러 길. Java 8로도 컴파일되는 글만 쓴다.
const TALK: &str = r#"package com.shop;
import java.io.*;
import java.nio.charset.Charset;
public class Talk {
    static void raw(String s, String charset) throws Exception {
        FileOutputStream o = new FileOutputStream(FileDescriptor.out);
        o.write((s + "\n").getBytes(charset));
    }
    public static void main(String[] args) throws Exception {
        System.out.println("표준출력 주문 확인");
        Thread.sleep(200);
        System.err.println("표준오류 결제 실패");
        Thread.sleep(200);
        // logback의 기본은 자바의 기본 인코딩이고, UTF-8로 못 박아 두는 프로젝트도 많다.
        raw("기본값 재고 부족", Charset.defaultCharset().name());
        raw("고정 배송 시작", "UTF-8");
        for (String a : args) System.out.println("인자[" + a + "]");
    }
}
"#;
const SAID: [&str; 4] = ["표준출력 주문 확인", "표준오류 결제 실패", "기본값 재고 부족", "고정 배송 시작"];

fn have_gradle() -> bool {
    let program = if cfg!(windows) { "gradle.bat" } else { "gradle" };
    let ok = Command::new(program).arg("--version").output().is_ok_and(|o| o.status.success());
    assert!(ok || std::env::var_os("BEANLENS_NEED_GRADLE").is_none(), "gradle이 필요하다");
    ok
}

fn project(root: &Path, build: &str) -> Project {
    let config = |name: &str, dir: &str| {
        format!(
            r#"<configuration name="{name}" type="Application"><option name="MAIN_CLASS_NAME" value="com.shop.Tool" /><option name="WORKING_DIRECTORY" value="{dir}" /></configuration>"#
        )
    };
    let gone = if cfg!(windows) { "D:/old computer/shop" } else { "/old computer/shop" };
    let all = [
        config("module", "$MODULE_WORKING_DIR$"),
        config("url", "file://$PROJECT_DIR$/work"),
        config("relative", "work"),
        config("gone", gone),
        config("unknown", "$SOME_PLUGIN_DIR$"),
    ];
    write(
        root,
        &[
            ("settings.gradle", "rootProject.name = 'shop'\ninclude 'tool'\n"),
            ("tool/build.gradle", &format!("plugins {{ id 'java' }}\n{build}")),
            ("tool/src/main/java/com/shop/Tool.java", MAIN),
            ("tool/src/main/java/com/shop/Lib.java", "package com.shop;\npublic class Lib {}\n"),
            ("work/keep.txt", ""),
            (
                ".idea/workspace.xml",
                &format!("<project><component name=\"RunManager\">{}</component></project>", all.concat()),
            ),
        ],
    );
    Project::open(root).unwrap()
}

fn plan(p: &Project, name: &str) -> Launch {
    let configs = run::find(p, &Index::build(p), None);
    let c = configs.configs.iter().find(|c| c.name == name).expect(name);
    run::plan(c, p, None, &p.root.join(".work"), Lang::Ko).unwrap()
}

fn run(l: &Launch) -> String {
    String::from_utf8_lossy(&run_with(l, None)).into_owned()
}

/// `e`로 맞춰 실행하고, 화면이 읽는 것처럼 읽는다.
fn run_in(mut l: Launch, p: &Project, e: Charset) -> String {
    output::apply(&mut l, e, p, &p.root.join(".work")).unwrap();
    let b = run_with(&l, output::code_page(e));
    let chosen = if cfg!(windows) { UTF_8 } else { e };
    String::from_utf8_lossy(&Stream::new(Some(chosen), None).read(&b)).into_owned()
}

fn run_with(l: &Launch, code_page: Option<u32>) -> Vec<u8> {
    let out: Arc<Mutex<Vec<u8>>> = Default::default();
    let o = out.clone();
    let mut sup = Supervisor::new(Limits::default(), Arc::new(move |_, b| o.lock().unwrap().extend_from_slice(b)));
    let mut spec = spec(l);
    spec.code_page = code_page;
    // Windows에서는 새 프로세스가 레지스트리에 적힌 환경을 받는다. 시험이 정한 Gradle과 자바를 쓰게 한다.
    for s in &mut spec.steps {
        s.env.extend(["PATH", "JAVA_HOME"].iter().filter_map(|k| Some((k.to_string(), std::env::var(k).ok()?))));
    }
    let id = sup.submit(spec);
    let t = Instant::now();
    let mut answered = false;
    while !matches!(sup.jobs().iter().find(|j| j.id == id).unwrap().state, JobState::Done(_)) {
        sup.tick();
        // Windows의 터미널은 커서가 어디 있는지 묻고 답을 기다린다. 화면에서는 터미널 부품이 답한다.
        if !answered && out.lock().unwrap().windows(4).any(|w| w == b"\x1b[6n") {
            sup.write(id, b"\x1b[1;1R");
            answered = true;
        }
        let text = || String::from_utf8_lossy(&out.lock().unwrap()).into_owned();
        assert!(t.elapsed() < Duration::from_secs(300), "{}", text());
        std::thread::sleep(Duration::from_millis(50));
    }
    // 마지막 출력이 들어올 틈을 준다.
    std::thread::sleep(Duration::from_millis(300));
    let all = out.lock().unwrap();
    all.clone()
}

#[test]
fn starts_in_the_folder_the_ide_uses() {
    if !have_gradle() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = project(&canonical(d.path()).unwrap().join("my shop"), "");
    for (name, at) in [("module", "tool"), ("url", "work"), ("relative", "work"), ("gone", "tool"), ("unknown", "tool")]
    {
        let l = plan(&p, name);
        let text = run(&l);
        assert!(text.contains(&format!("RAN at [{at}] Lib")), "{name}: {:?}\n{text}", l.about);
        let told = l.about.iter().any(|a| a.contains("설정에 적힌 폴더가 없어"));
        assert_eq!(told, matches!(name, "gone" | "unknown"), "{:?}", l.about);
    }
}

#[test]
fn a_very_long_class_path_still_starts() {
    if !have_gradle() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let many = "dependencies { runtimeOnly files((1..400).collect { 'libs/' + 'x' * 100 + it + '.jar' }) }\n";
    let p = project(&canonical(d.path()).unwrap().join("my shop"), many);
    let text = run(&plan(&p, "module"));
    assert!(text.contains("RAN at [tool] Lib"), "{text}");
}

#[test]
fn says_why_java_did_not_start() {
    if !have_gradle() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = project(&canonical(d.path()).unwrap().join("my shop"), "");
    let broken = |key: &str| {
        let mut l = plan(&p, "module");
        l.steps[0].env.push((key.into(), p.root.join("gone").to_string_lossy().into_owned()));
        let text = run(&l);
        (why::why(Lang::Ko, &p, &text).unwrap_or_else(|| panic!("{text}")), text)
    };
    let (w, text) = broken("BEANLENS_JAVA");
    assert!(w.jdk && w.text.contains("java 실행 파일이 없습니다"), "{w:?}\n{text}");
    let (w, text) = broken("BEANLENS_CWD");
    assert!(w.text.contains("작업 폴더가 없습니다"), "{w:?}\n{text}");
    // 확인을 걸 수 없는 구성 캐시에서도 실행은 된다.
    std::fs::write(p.root.join("gradle.properties"), "org.gradle.configuration-cache=true\n").unwrap();
    let text = run(&plan(&p, "module"));
    assert!(text.contains("RAN at [tool] Lib"), "{text}");
}

#[test]
fn a_jar_can_stand_in_for_the_class_path() {
    let javac = |c: &mut Command| c.status().is_ok_and(|s| s.success());
    if !javac(Command::new("javac").arg("-version")) {
        assert!(std::env::var_os("BEANLENS_NEED_JDK").is_none(), "javac가 필요하다");
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let root = canonical(d.path()).unwrap().join("a b #1+%");
    write(&root, &[("src/Tool.java", MAIN), ("src/Lib.java", "package com.shop;\npublic class Lib {}\n")]);
    let (tool, lib) = (root.join("tool"), root.join("lib"));
    for (dir, file) in [(&tool, "Tool.java"), (&lib, "Lib.java")] {
        std::fs::create_dir_all(dir).unwrap();
        assert!(javac(Command::new("javac").arg("-d").arg(dir).arg(root.join("src").join(file))));
    }
    let gone: Vec<String> = (0..500).map(|i| root.join(format!("{i}.jar")).to_string_lossy().into_owned()).collect();
    let (tool, lib) = (tool.to_string_lossy().into_owned(), lib.to_string_lossy().into_owned());
    let parts: Vec<&str> = std::iter::once(tool.as_str()).chain(gone.iter().map(|g| &**g)).chain([&*lib]).collect();
    let jar = root.join("all.jar");
    beanlens_run::classpath_jar(&parts, &jar).unwrap();
    let out = Command::new("java").env("CLASSPATH", &jar).arg("com.shop.Tool").current_dir(&root).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(text.contains("] Lib"), "{text}");
}

#[test]
fn korean_logs_arrive_intact_through_gradle() {
    if !have_gradle() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let root = canonical(d.path()).unwrap().join("my shop");
    // bootRun처럼 옵션을 통째로 바꾸는 작업
    let serve = r#"
tasks.create('serve', JavaExec) { t ->
    t.classpath = sourceSets.main.runtimeClasspath
    if (t.hasProperty('mainClass')) t.mainClass.set('com.shop.Talk') else t.main = 'com.shop.Talk'
    t.jvmArgs = ['-Xmx64m']
}
"#;
    write(&root, &[("tool/src/main/java/com/shop/Talk.java", TALK)]);
    let p = project(&root, serve);
    let configs = run::find(&p, &Index::build(&p), None);
    let mut main = configs.configs.iter().find(|c| c.name == "module").unwrap().clone();
    let RunKind::Main(m) = &mut main.kind else { panic!("{main:?}") };
    m.class = "com.shop.Talk".into();
    let task =
        run::RunConfig { kind: RunKind::Gradle { tasks: vec![":tool:serve".into()] }, cwd: None, ..main.clone() };
    let go = |c: &run::RunConfig, e| run_in(run::plan(c, &p, None, &p.root.join(".work"), Lang::Ko).unwrap(), &p, e);
    // 빌드 파일에 인코딩을 적지 않았다. 컴파일도 소스대로 되어야 글이 온전하다.
    for properties in ["", "org.gradle.jvmargs=-Dfile.encoding=UTF-8\n"] {
        std::fs::write(root.join("gradle.properties"), properties).unwrap();
        for c in [&main, &task] {
            let text = go(c, UTF_8);
            assert!(SAID.iter().all(|s| text.contains(s)), "{properties} {:?}\n{text}", c.kind);
        }
        let text = go(&main, find("EUC-KR").unwrap());
        assert!(SAID[..3].iter().all(|s| text.contains(s)), "{properties}\n{text}");
    }
}

#[test]
fn korean_logs_arrive_intact_from_java() {
    let javac = |c: &mut Command| c.status().is_ok_and(|s| s.success());
    if !javac(Command::new("javac").arg("-version")) {
        assert!(std::env::var_os("BEANLENS_NEED_JDK").is_none(), "javac가 필요하다");
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let root = canonical(d.path()).unwrap().join("my shop");
    write(&root, &[("src/Talk.java", TALK), ("out/keep.txt", "")]);
    let src = root.join("src/Talk.java");
    assert!(javac(Command::new("javac").args(["-encoding", "UTF-8", "-d"]).arg(root.join("out")).arg(src)));
    // cmd를 거쳐도 인자가 그대로 닿아야 한다.
    let args = ["a b", "x&y|z", r#"{"id":1}"#, "100%", "^<>", r"C:\d\", ""];
    let mut argv: Vec<String> = vec!["java".into(), "com.shop.Talk".into()];
    argv.extend(args.map(String::from));
    let step = run::Step { argv, cwd: root.clone(), classpath: vec![root.join("out")], ..Default::default() };
    let l = Launch { steps: vec![step], about: vec![] };
    let p = Project { root: root.clone(), ..Default::default() };
    let text = run_in(l.clone(), &p, UTF_8);
    assert!(SAID.iter().all(|s| text.contains(s)), "{text}");
    assert!(args.iter().all(|a| text.contains(&format!("인자[{a}]"))), "{text}");
    let text = run_in(l, &p, find("EUC-KR").unwrap());
    assert!(SAID[..3].iter().all(|s| text.contains(s)), "{text}");
}
