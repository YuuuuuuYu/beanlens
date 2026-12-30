//! IntelliJ 구성을 실제 Gradle로 실행하고 디버거를 붙인다. Gradle이 있을 때만 돈다.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod util;

use beanlens_debug::*;
use beanlens_run::{End, JobState};
use std::time::Duration;
use util::*;

fn have_gradle() -> bool {
    let ok = std::process::Command::new("gradle").arg("--version").output().is_ok_and(|o| o.status.success());
    assert!(ok || std::env::var_os("BEANLENS_NEED_GRADLE").is_none(), "gradle이 필요하다");
    ok
}

const MAIN: &str = r#"package com.shop;
public class Tool {
    public static void main(String[] args) throws Exception {
        String all = String.join("|", args) + "/" + System.getProperty("k") + "/" + System.getenv("SECRET");
        String cwd = new java.io.File("").getAbsoluteFile().getName();
        System.out.println(Lib.hello(all) + "@" + cwd); // break:main
        System.out.println("leak:" + System.getenv().keySet().stream().filter(k -> k.startsWith("BEANLENS_")).sorted().toList());
        int c = System.in.read();
        System.out.println("read " + (char) c);
    }
}
"#;

#[test]
fn runs_an_intellij_application_through_gradle() {
    if !have_gradle() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    write(
        &root,
        &[
            // 폴더와 이름이 다른 Gradle 프로젝트
            (
                "settings.gradle",
                "rootProject.name = 'shop'\ninclude 'renamed', 'lib'\nproject(':renamed').projectDir = file('apps/tool')\n",
            ),
            ("gradle.properties", "org.gradle.configuration-cache=true\norg.gradle.jvmargs=-Xmx256m\n"),
            ("lib/build.gradle", "plugins { id 'java' }\n"),
            (
                "lib/src/main/java/com/shop/Lib.java",
                "package com.shop;\npublic class Lib { public static String hello(String s) { return \"hello \" + s; } }\n",
            ),
            ("apps/tool/build.gradle", "plugins { id 'java' }\ndependencies { implementation project(':lib') }\n"),
            ("apps/tool/src/main/java/com/shop/Tool.java", MAIN),
            (
                ".idea/workspace.xml",
                r#"<project><component name="RunManager"><configuration name="Tool" type="Application">
  <option name="MAIN_CLASS_NAME" value="com.shop.Tool" />
  <option name="PROGRAM_PARAMETERS" value="&quot;내 가게&quot; it's $5 a\b" />
  <option name="VM_PARAMETERS" value="&quot;-Dk=x y&quot;" />
  <option name="WORKING_DIRECTORY" value="$MODULE_WORKING_DIR$" />
  <envs><env name="SECRET" value="p'w &quot;$HOME" /></envs>
</configuration></component></project>"#,
            ),
        ],
    );
    let bp = breakpoint(&root, 1, "apps/tool/src/main/java/com/shop/Tool.java", "main");
    let mut s = debug(&root, "Tool", vec![bp], Duration::from_secs(120));
    let stop = s.stop();
    assert_eq!((stop.frames[0].class.as_str(), stop.frames[0].line), ("Tool", Some(6)));
    let v = s.locals(0);
    assert_eq!(get(&v, "all").value.text, r#""내 가게|it's|$5|a\\b/x y/p'w \"$HOME""#);
    assert_eq!(get(&v, "cwd").value.text, "\"tool\"");
    // 다른 모듈의 코드로 들어간다.
    let stop = s.step(Depth::Into);
    assert_eq!(stop.frames[0].class, "Lib");
    s.d.send(Command::Continue);
    s.wait_text("leak:[BEANLENS_JOB]");
    // 터미널에서 넣은 글이 애플리케이션까지 간다.
    let job = s.job;
    s.sup.write(job, b"Q\n");
    s.wait_text("read Q");
    assert_eq!(s.wait_done(), JobState::Done(End::Success), "{}", s.text());
}
