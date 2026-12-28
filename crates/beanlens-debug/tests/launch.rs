//! IDE에 적힌 대로 진짜 Gradle과 자바를 띄운다. Windows에서도 돈다.

mod util;

use beanlens_core::index::Index;
use beanlens_core::project::{Project, canonical};
use beanlens_core::run::{self, Launch, why};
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
    let out: Arc<Mutex<Vec<u8>>> = Default::default();
    let o = out.clone();
    let mut sup = Supervisor::new(Limits::default(), Arc::new(move |_, b| o.lock().unwrap().extend_from_slice(b)));
    let mut spec = spec(l);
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
    String::from_utf8_lossy(&all).into_owned()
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
