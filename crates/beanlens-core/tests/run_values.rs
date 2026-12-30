//! IDE에 적은 값이 빠짐없이, 풀린 채로 실행에 들어가는지와 톰캣 구성을 읽는 과정
#![allow(clippy::unwrap_used)]

use beanlens_core::index::Index;
use beanlens_core::project::Project;
use beanlens_core::run::server::{self, Saved, Tomcat, Update};
use beanlens_core::run::{Launch, Part, PlanError, RunConfigs, RunKind, RunNote, find, jdk, plan};
use beanlens_core::text::Lang;
use std::path::Path;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (p, s) in files {
        let f = root.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, s).unwrap();
    }
}

fn open(root: &Path) -> (Project, RunConfigs) {
    let p = Project::open(root).unwrap();
    let c = find(&p, &Index::build(&p), None);
    (p, c)
}

fn env<'a>(l: &'a Launch, step: usize, k: &str) -> Option<&'a str> {
    l.steps[step].env.iter().rfind(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

const MAIN: &str = "package com.shop;\npublic class Tool { public static void main(String[] a) {} }\n";
const APP: &str =
    "package com.shop;\n@SpringBootApplication\npublic class App { public static void main(String[] a) {} }\n";

fn intellij(configs: &str) -> String {
    format!("<project><component name=\"RunManager\">{configs}</component></project>")
}

#[test]
fn variables_are_expanded_wherever_they_are_written() {
    let d = tempfile::tempdir().unwrap();
    let configs = r#"
<configuration name="boot" type="SpringBootApplicationConfigurationType">
  <additionalParameters><param><option name="enabled" value="true" /><option name="name" value="tus.path" /><option name="value" value="$PROJECT_DIR$\..\..\viva\upload\temp" /></param></additionalParameters>
  <option name="SPRING_BOOT_MAIN_CLASS" value="com.shop.App" />
  <option name="DEBUG_MODE" value="true" /><option name="HIDE_BANNER" value="true" />
  <option name="envFilePaths"><option value="$PROJECT_DIR$/.env.local" /></option>
  <envs><env name="UPLOAD" value="$PROJECT_DIR$\..\..\viva\upload\temp" /><env name="PW" value="a$bc$d" /><env name="HERE" value="$MODULE_WORKING_DIR$/x" /><env name="B" value="config" /></envs>
  <method v="2"><option name="Make" enabled="true" /><option name="Gradle.BeforeRunTask" enabled="true" tasks="generate" externalProjectPath="$PROJECT_DIR$" /></method>
</configuration>
<configuration name="bootRun" type="GradleRunConfiguration"><ExternalSystemSettings>
  <option name="env"><map><entry key="UPLOAD" value="$PROJECT_DIR$/up" /></map></option>
  <option name="externalProjectPath" value="$PROJECT_DIR$" />
  <option name="taskNames"><list><option value="bootRun" /><option value="--args=--dir=$PROJECT_DIR$/up" /></list></option>
</ExternalSystemSettings></configuration>
<configuration name="mvn" type="MavenRunConfiguration"><MavenSettings>
  <option name="myRunnerSettings"><MavenRunnerSettings><option name="environmentProperties"><map><entry key="UPLOAD" value="$PROJECT_DIR$/up" /></map></option><option name="mavenProperties"><map><entry key="dir" value="$PROJECT_DIR$/up" /></map></option></MavenRunnerSettings></option>
  <option name="myRunnerParameters"><MavenRunnerParameters><option name="goals"><list><option value="package" /></list></option><option name="workingDirPath" value="$PROJECT_DIR$" /></MavenRunnerParameters></option>
</MavenSettings></configuration>"#;
    write(
        d.path(),
        &[
            ("settings.gradle", "include 'api'"),
            ("api/build.gradle", "plugins { id 'java' }"),
            ("api/src/main/java/com/shop/App.java", APP),
            (".env.local", "# c\nexport A=\"1 # 2\"\nB=file # c\nC='x'\n\nbroken\n"),
            (".idea/workspace.xml", &intellij(configs)),
        ],
    );
    let (p, c) = open(d.path());
    let root = p.root.display().to_string();
    let go = |name: &str| {
        let c = c.configs.iter().find(|c| c.name == name).unwrap();
        plan(c, &p, None, &p.root.join("work"), Lang::Ko).unwrap()
    };
    let l = go("boot");
    let want = format!("{root}\\..\\..\\viva\\upload\\temp");
    assert_eq!(env(&l, 0, "UPLOAD"), Some(want.as_str()));
    let jvm = env(&l, 0, "BEANLENS_JVM").unwrap();
    assert!(jvm.contains(&format!("-Dtus.path={want}")), "{jvm}");
    assert!(jvm.contains("-Ddebug") && jvm.contains("-Dspring.main.banner-mode=OFF"), "{jvm}");
    let here = p.root.join("api").display().to_string() + "/x";
    assert_eq!(env(&l, 0, "HERE"), Some(here.as_str()));
    // 파일에 적힌 것을 읽되, 구성에 직접 적은 것이 앞선다.
    assert_eq!([env(&l, 0, "A"), env(&l, 0, "B"), env(&l, 0, "C")], [Some("1 # 2"), Some("config"), Some("x")]);
    // 비밀번호에 든 `$`는 그대로 넘기고, 화면에는 그 조각도 적지 않는다.
    assert_eq!(env(&l, 0, "PW"), Some("a$bc$d"));
    let about = l.about.join("\n");
    assert!(!about.contains("bc") && about.contains("generate"), "{about}");

    let l = go("bootRun");
    assert_eq!(env(&l, 0, "UPLOAD"), Some(format!("{root}/up").as_str()));
    assert!(l.steps[0].argv.contains(&format!("--args=--dir={root}/up")), "{:?}", l.steps[0].argv);
    let l = go("mvn");
    assert_eq!(env(&l, 0, "UPLOAD"), Some(format!("{root}/up").as_str()));
    assert!(l.steps[0].argv.contains(&format!("-Ddir={root}/up")), "{:?}", l.steps[0].argv);
}

#[test]
fn the_env_file_plugin_is_read_only_when_enabled() {
    let d = tempfile::tempdir().unwrap();
    let one = |name: &str, on: &str| {
        format!(
            r#"<configuration name="{name}" type="Application"><option name="MAIN_CLASS_NAME" value="com.shop.Tool" /><EXTENSION ID="net.ashald.envfile"><option name="IS_ENABLED" value="{on}" /><ENTRIES><ENTRY IS_ENABLED="true" PARSER="runconfig" /><ENTRY IS_ENABLED="true" PARSER="env" PATH="dev.env" /><ENTRY IS_ENABLED="true" PARSER="env" PATH="gone.env" /></ENTRIES></EXTENSION></configuration>"#
        )
    };
    write(
        d.path(),
        &[
            ("build.gradle", ""),
            ("src/main/java/com/shop/Tool.java", MAIN),
            ("dev.env", "A=1\r\nB=\r\n"),
            (".idea/workspace.xml", &intellij(&(one("on", "true") + &one("off", "false")))),
        ],
    );
    let (_, c) = open(d.path());
    let pair = |k: &str, v: &str| (k.to_string(), v.to_string());
    assert_eq!(c.configs[0].env, [pair("A", "1"), pair("B", "")]);
    assert!(matches!(&c.configs[0].notes[..], [RunNote::NotApplied(f)] if f.ends_with("gone.env")));
    assert!(c.configs[1].env.is_empty() && c.configs[1].notes.is_empty());
}

// ── 톰캣 ────────────────────────────────────────────────────

const WAR: &str = "<project><artifactId>web</artifactId><packaging>war</packaging><dependencies><dependency><groupId>javax.servlet</groupId></dependency></dependencies></project>";
const SERVER_XML: &str = r#"<Server port="8005"><Service name="Catalina"><Connector port="8080" protocol="HTTP/1.1"/><Engine name="Catalina" defaultHost="localhost"><Host name="localhost" appBase="webapps"></Host></Engine></Service></Server>"#;

fn tomcat(d: &Path, version: &str) -> Tomcat {
    let home = d.join(format!("apache-tomcat-{version}"));
    write(
        &home,
        &[
            ("bin/bootstrap.jar", ""),
            ("bin/catalina.sh", ""),
            ("bin/catalina.bat", ""),
            ("lib/catalina.jar", ""),
            ("conf/server.xml", SERVER_XML),
            ("conf/web.xml", "<web-app/>"),
            ("conf/Catalina/localhost/manager.xml", "<Context/>"),
        ],
    );
    let t = Tomcat::at(&home).unwrap();
    assert_eq!(t.version, version);
    t
}

#[test]
fn a_war_can_run_on_tomcat_but_spring_boot_is_left_alone() {
    let d = tempfile::tempdir().unwrap();
    let boot = WAR.replace(">web<", ">boot<");
    write(
        d.path(),
        &[
            ("shop/web/pom.xml", WAR),
            ("shop/web/src/main/java/com/shop/Tool.java", MAIN),
            ("shop/boot/pom.xml", &boot),
            ("shop/boot/src/main/java/com/shop/App.java", APP),
        ],
    );
    let (p, c) = open(&d.path().join("shop"));
    let names: Vec<&str> = c.configs.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["web (Tomcat)", "App"], "Spring Boot는 톰캣에 올리라고 하지 않는다");
    assert_eq!(c.configs[c.selected.unwrap()].name, "App");

    // 서블릿이 javax라서 10이 아니라 9 가운데 새것을 고른다.
    let found = ["8.5.100", "9.0.98", "9.0.9", "10.1.34"].map(|v| tomcat(d.path(), v));
    let mut web = c.configs[0].clone();
    server::resolve(&mut web, &p, None, &found);
    let home = |c: &beanlens_core::run::RunConfig| match &c.kind {
        RunKind::Server(s) => s.home.clone().unwrap(),
        k => panic!("{k:?}"),
    };
    assert_eq!(home(&web), found[1].home);
    let l = plan(&web, &p, Some(4000), &d.path().join("work"), Lang::Ko).unwrap();
    assert_eq!(l.steps.len(), 2);
    // war로 묶지 않고 컴파일만 한다.
    let build = l.steps[0].argv.join(" ");
    assert!(build.contains(" compile dependency:build-classpath ") && !build.contains("package"), "{build}");
    assert!(build.ends_with("-Dmdep.outputFile=target/beanlens-classpath.txt"), "{build}");
    let run = &l.steps[1];
    assert!(run.argv.join(" ").ends_with("jpda run"), "{:?}", run.argv);
    assert!(env(&l, 1, "JPDA_OPTS").unwrap().contains("127.0.0.1:4000"));
    let fill = &run.fill[0];
    let Part::Mounted { list, classes, .. } = &fill.parts[0] else { panic!("{:?}", fill.parts) };
    assert!(list.ends_with("web/target/beanlens-classpath.txt") && classes[0].ends_with("web/target/classes"));
    assert!(
        fill.to.ends_with("Catalina/localhost/ROOT.xml") || fill.to.ends_with("Catalina/localhost/web.xml"),
        "{fill:?}"
    );
    let made = std::fs::read_to_string(&fill.from).unwrap();
    assert!(made.contains("<Resources>") && made.contains("@beanlens-res-0@"), "{made}");
    let conf = fill.to.ancestors().nth(3).unwrap();
    assert!(std::fs::read_to_string(conf.join("server.xml")).unwrap().contains("port=\"8080\""));
    assert!(!conf.join("Catalina").exists(), "설치 폴더의 다른 애플리케이션은 올리지 않는다");
    assert_eq!(std::fs::read_to_string(found[1].home.join("conf/server.xml")).unwrap(), SERVER_XML);

    // war 아티팩트로 정하면 묶어서 그 파일을 올린다.
    let packed = Saved { packed: [("web".to_string(), true)].into(), ..Default::default() };
    let mut whole = c.configs[0].clone();
    server::resolve(&mut whole, &p, Some(&packed), &found);
    let l = plan(&whole, &p, None, &d.path().join("work"), Lang::Ko).unwrap();
    assert!(l.steps[0].argv.join(" ").ends_with("package -DskipTests"), "{:?}", l.steps[0].argv);
    assert!(matches!(&l.steps[1].fill[0].parts[0], Part::Built { folder: false, .. }), "{:?}", l.steps[1].fill);

    // 직접 바꾼 것이 먼저다.
    let saved = Saved {
        home: Some(found[3].home.clone()),
        port: Some(9000),
        paths: [("web".to_string(), "store".to_string())].into(),
        vm: Some("-Da=\"b c\" -Xmx1g".into()),
        ..Default::default()
    };
    let mut web = c.configs[0].clone();
    server::resolve(&mut web, &p, Some(&saved), &found);
    assert_eq!(home(&web), found[3].home);
    let l = plan(&web, &p, None, &d.path().join("work"), Lang::Ko).unwrap();
    let about = l.about.join("\n");
    assert!(about.contains("http://localhost:9000/store/") && about.contains("톰캣 9 이하가 필요"), "{about}");
    let opts = env(&l, 1, "JAVA_OPTS").unwrap();
    assert!(opts.contains(if cfg!(windows) { "\"-Da=b c\" -Xmx1g" } else { "'-Da=b c' -Xmx1g" }), "{opts}");
    // 톰캣 10.1은 자바 11부터 돈다.
    assert_eq!(jdk::need(Some(&web), &p).min, 11);

    let mut none = c.configs[0].clone();
    server::resolve(&mut none, &p, None, &[]);
    assert_eq!(plan(&none, &p, None, &d.path().join("work"), Lang::Ko), Err(PlanError::NoServer(None)));
}

#[test]
fn an_intellij_tomcat_is_found_by_its_registered_name() {
    let d = tempfile::tempdir().unwrap();
    let configs = r##"<configuration name="local" type="#com.intellij.j2ee.web.tomcat.TomcatRunConfigurationFactory" factoryName="Local" APPLICATION_SERVER_NAME="our server" ALTERNATIVE_JRE_ENABLED="true" ALTERNATIVE_JRE_PATH="1.8">
<option name="COMMON_VM_ARGUMENTS" value="-Dconf=$PROJECT_DIR$/conf" />
<deployment><artifact name="web:war exploded"><settings><option name="CONTEXT_PATH" value="/" /></settings></artifact><file path="$PROJECT_DIR$/docs.war"><settings><option name="CONTEXT_PATH" value="/docs" /></settings></file></deployment>
<server-settings><option name="HTTP_PORT" value="8070" /></server-settings>
<ConfigurationWrapper VM_VAR="JAVA_OPTS" RunnerId="Run"><option name="USE_ENV_VARIABLES" value="true" /><envs><env name="UP" value="$PROJECT_DIR$/up" /></envs><STARTUP><option name="USE_DEFAULT" value="true" /></STARTUP></ConfigurationWrapper></configuration>
<configuration name="remote" type="#com.intellij.j2ee.web.tomcat.TomcatRunConfigurationFactory" factoryName="Remote" />
<configuration name="smart" type="com.poratu.idea.plugins.tomcat"><option name="contextPath" value="/s" /><option name="docBase" value="$PROJECT_DIR$/web/src/main/webapp" /><option name="port" value="8081" /><option name="tomcatInfo"><TomcatInfo><option name="name" value="t" /><option name="path" value="/gone" /></TomcatInfo></option><module name="web" /></configuration>"##;
    write(
        &d.path().join("shop"),
        &[
            ("web/pom.xml", WAR),
            ("admin/pom.xml", &WAR.replace(">web<", ">admin<")),
            ("web/src/main/webapp/index.html", ""),
            ("docs.war", ""),
            (".idea/workspace.xml", &intellij(configs)),
        ],
    );
    let (p, c) = open(&d.path().join("shop"));
    let names: Vec<&str> = c.configs.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["local", "remote", "smart", "admin (Tomcat)"], "IDE에 구성이 있는 모듈은 다시 넣지 않는다");
    assert!(matches!(c.configs[1].kind, RunKind::Unsupported(_)));
    let RunKind::Server(s) = &c.configs[2].kind else { panic!() };
    assert_eq!((s.port, s.apps[0].module.as_deref(), s.apps[0].path.as_str()), (Some(8081), Some("web"), "/s"));

    let mut found = ["8.5.100", "9.0.98"].map(|v| tomcat(d.path(), v));
    found[0].names.push("Our Server".into());
    let mut local = c.configs[0].clone();
    assert_eq!(local.notes, [RunNote::NamedJdk("1.8".into())]);
    server::resolve(&mut local, &p, None, &found);
    let l = plan(&local, &p, None, &d.path().join("work"), Lang::Ko).unwrap();
    let about = l.about.join("\n");
    assert!(about.contains("Tomcat 8.5.100") && about.contains("http://localhost:8070/docs/"), "{about}");
    assert_eq!(env(&l, 1, "UP"), Some(format!("{}/up", p.root.display()).as_str()));
    assert!(env(&l, 1, "JAVA_OPTS").unwrap().contains("-Dconf="));
}

#[test]
fn server_options_come_from_the_ide_and_can_be_changed() {
    let d = tempfile::tempdir().unwrap();
    let configs = r##"<configuration name="local" type="#com.intellij.j2ee.web.tomcat.TomcatRunConfigurationFactory" factoryName="Local">
<option name="OPEN_IN_BROWSER" value="true" /><option name="OPEN_IN_BROWSER_URL" value="http://localhost:8080/shop/home" />
<deployment><artifact name="web:war exploded"><settings><option name="CONTEXT_PATH" value="/shop" /></settings></artifact></deployment>
<method v="2"><option name="Make" enabled="true" /><option name="Maven.BeforeRunTask" enabled="true" file="$PROJECT_DIR$/pom.xml" goal="clean generate-sources" /></method></configuration>"##;
    write(&d.path().join("shop"), &[("web/pom.xml", WAR), (".idea/workspace.xml", &intellij(configs))]);
    let (p, c) = open(&d.path().join("shop"));
    let found = [tomcat(d.path(), "9.0.98")];
    let work = d.path().join("work");
    let mut one = c.configs[0].clone();
    assert_eq!(one.notes, [], "빌드 전 작업은 그대로 한다");
    server::resolve(&mut one, &p, None, &found);
    let l = plan(&one, &p, None, &work, Lang::Ko).unwrap();
    assert_eq!(l.browse.as_deref(), Some("http://localhost:8080/shop/home"));
    assert!(l.steps[0].argv.join(" ").ends_with("clean generate-sources"), "{:?}", l.steps[0].argv);
    assert_eq!(l.steps.len(), 3);

    // 앞서 만든 것이 없으면 건너뛰라고 해도 빌드한다.
    let saved = Saved {
        build: Some(false),
        tasks: Some(String::new()),
        jmx: Some(1099),
        url: Some(String::new()),
        env: Some("A=1;B=two words".into()),
        ..Default::default()
    };
    let mut two = c.configs[0].clone();
    server::resolve(&mut two, &p, Some(&saved), &found);
    let l = plan(&two, &p, None, &work, Lang::Ko).unwrap();
    assert_eq!(l.steps.len(), 2);
    assert_eq!(l.browse.as_deref(), Some("http://localhost:8080/shop/"), "주소를 비우면 첫 애플리케이션");
    assert_eq!(env(&l, 1, "A"), Some("1"));
    assert_eq!(env(&l, 1, "B"), Some("two words"));
    let opts = env(&l, 1, "JAVA_OPTS").unwrap();
    assert!(opts.contains("jmxremote.port=1099") && opts.contains("jmxremote.host=127.0.0.1"), "{opts}");
    write(&d.path().join("shop/web/target"), &[("beanlens-classpath.txt", ""), ("classes/a.class", "")]);
    let l = plan(&two, &p, None, &work, Lang::Ko).unwrap();
    assert_eq!(l.steps.len(), 1, "{:?}", l.steps);
    assert!(l.about.iter().any(|a| a.contains("빌드하지 않고")), "{:?}", l.about);
}

#[test]
fn a_running_server_can_be_updated_without_building_what_it_does_not_need() {
    let d = tempfile::tempdir().unwrap();
    let configs = r##"<configuration name="local" type="#com.intellij.j2ee.web.tomcat.TomcatRunConfigurationFactory" factoryName="Local">
<option name="UPDATING_POLICY" value="update-classes-and-resources" /><option name="UPDATE_ON_FRAME_DEACTIVATION" value="true" />
<deployment><artifact name="web:war exploded"><settings><option name="CONTEXT_PATH" value="/shop" /></settings></artifact></deployment></configuration>"##;
    write(
        &d.path().join("shop"),
        &[
            ("web/pom.xml", WAR),
            ("web/src/main/java/A.java", "class A {}"),
            (".idea/workspace.xml", &intellij(configs)),
        ],
    );
    let (p, c) = open(&d.path().join("shop"));
    let found = [tomcat(d.path(), "9.0.98")];
    let mut one = c.configs[0].clone();
    server::resolve(&mut one, &p, None, &found);
    let l = plan(&one, &p, None, &d.path().join("work"), Lang::Ko).unwrap();
    let live = l.live.as_ref().unwrap();
    assert_eq!((live.update, live.leave, live.packed), (Update::Classes, Update::Resources, false));
    let last = |s: &[beanlens_core::run::Step]| s.last().unwrap().argv.last().unwrap().clone();
    assert_eq!(last(&live.resources), "process-resources");
    assert_eq!(last(&live.classes), "compile");
    assert!(live.redeploy[0].argv.iter().any(|a| a == "dependency:build-classpath"), "{:?}", live.redeploy[0].argv);
    assert_eq!(live.fill, l.steps.last().unwrap().fill);
    // Windows의 임시 폴더는 짧은 이름(`RUNNER~1`)일 수 있어, 프로젝트가 연 자리에서 센다.
    let classes = p.root.join("web/target/classes");
    assert!(live.watch.contains(&(classes, true)), "{:?}", live.watch);

    let saved = Saved { update: Some(Update::Redeploy), build: Some(false), ..Default::default() };
    let mut two = c.configs[0].clone();
    server::resolve(&mut two, &p, Some(&saved), &found);
    write(&d.path().join("shop/web/target"), &[("beanlens-classpath.txt", ""), ("classes/a.class", "")]);
    let l = plan(&two, &p, None, &d.path().join("work"), Lang::Ko).unwrap();
    let live = l.live.as_ref().unwrap();
    assert_eq!(l.steps.len(), 1, "빌드는 건너뛴다");
    assert_eq!((live.update, live.redeploy.len()), (Update::Redeploy, 1), "다시 올릴 때는 빌드한다");
}

#[test]
fn an_eclipse_server_brings_its_own_configuration() {
    let d = tempfile::tempdir().unwrap();
    let t = tomcat(d.path(), "8.0.37");
    let ws = d.path().join("ws");
    let home = t.home.to_string_lossy().replace('\\', "/").replace(':', "\\:");
    let conf = SERVER_XML.replace("8080", "8888").replace(
        "</Host>",
        r#"<Context docBase="shop-web" path="/shop" source="org.eclipse.jst.jee.server:shop-web"/></Host>"#,
    );
    let vm = r#"-Dcatalina.base=&quot;D:\ws\tmp0&quot; -Dcatalina.home=&quot;D:\t&quot; -Dwtp.deploy=&quot;D:\ws&quot; -Dfile.encoding=UTF-8"#;
    write(
        &ws,
        &[
            (
                ".metadata/.plugins/org.eclipse.core.runtime/.settings/org.eclipse.wst.server.core.prefs",
                &format!(
                    "runtimes=<?xml version\\=\"1.0\"?>\\r\\n<runtimes>\\r\\n<runtime id\\=\"Apache Tomcat v8.0\" location\\=\"{home}\"/>\\r\\n</runtimes>\n"
                ),
            ),
            (
                ".metadata/.plugins/org.eclipse.wst.server.core/servers.xml",
                r#"<servers><server configuration-id="/Servers/Tomcat v8.0-config" id="Tomcat v8.0" name="Tomcat v8.0" runtime-id="Apache Tomcat v8.0" server-type="org.eclipse.jst.server.tomcat.80"><list key="modules" value0="shop-web::org.eclipse.jst.jee.server:shop-web::jst.web::3.1" value1="other::x"/></server><server id="empty" server-type="org.eclipse.jst.server.tomcat.80"/></servers>"#,
            ),
            (
                ".metadata/.plugins/org.eclipse.debug.core/.launches/Tomcat v8.0.launch",
                &format!(
                    r#"<launchConfiguration type="org.eclipse.jst.server.tomcat.core.launchConfigurationType"><mapAttribute key="org.eclipse.debug.core.environmentVariables"><mapEntry key="UP" value="${{workspace_loc:/shop-web}}/up"/></mapAttribute><stringAttribute key="org.eclipse.jdt.launching.VM_ARGUMENTS" value="{vm}"/><stringAttribute key="server-id" value="Tomcat v8.0"/></launchConfiguration>"#
                ),
            ),
            ("Servers/Tomcat v8.0-config/server.xml", &conf),
            ("shop-web/.project", "<projectDescription><name>shop-web</name></projectDescription>"),
            ("shop-web/pom.xml", WAR),
            ("shop-web/src/main/java/com/shop/Tool.java", MAIN),
        ],
    );
    let (p, c) = open(&ws.join("shop-web"));
    let names: Vec<&str> = c.configs.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Tomcat v8.0"]);
    let mut one = c.configs[0].clone();
    server::resolve(&mut one, &p, None, &[]);
    let l = plan(&one, &p, None, &d.path().join("work"), Lang::Ko).unwrap();
    assert!(l.about.join("\n").contains("http://localhost:8888/shop/"), "{:?}", l.about);
    assert_eq!(env(&l, 1, "JAVA_OPTS"), Some("-Dfile.encoding=UTF-8"));
    assert_eq!(env(&l, 1, "UP"), Some(format!("{}/up", p.root.display()).as_str()));
    let to = &l.steps[1].fill[0].to;
    assert!(to.ends_with("Catalina/localhost/shop.xml"), "{to:?}");
    let conf = to.ancestors().nth(3).unwrap();
    let made = std::fs::read_to_string(conf.join("server.xml")).unwrap();
    assert!(!made.contains("<Context"), "{made}");
    assert!(conf.join("web.xml").is_file(), "Eclipse에 없는 파일은 설치 폴더에서 가져온다");
}
