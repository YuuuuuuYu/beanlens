//! IntelliJ·Eclipse 실행 구성을 읽고 명령으로 푸는 과정
#![allow(clippy::unwrap_used)]

use beanlens_core::index::Index;
use beanlens_core::project::Project;
use beanlens_core::run::{Launch, Origin, PlanError, RunConfigs, RunKind, RunNote, TestSelect, find, of_file, plan};
use beanlens_core::text::Lang;
use std::path::Path;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (p, s) in files {
        let f = root.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, s).unwrap();
    }
}

const APP: &str = "package com.shop;\n@SpringBootApplication\npublic class ShopApplication {\n  public static void main(String[] a) {}\n}\n";
const KT: &str =
    "package com.shop.batch\n@SpringBootApplication\nclass BatchApplication\nfun main(args: Array<String>) {}\n";
const TOOL: &str = "package com.shop.tool;\npublic class Tool { public static void main(String[] a) {} }\n";
const TEST: &str = "package com.shop.order;\nclass OrderTest { @Test void places() {} }\n";

fn sources() -> Vec<(&'static str, &'static str)> {
    vec![
        ("api/src/main/java/com/shop/ShopApplication.java", APP),
        ("api/src/test/java/com/shop/order/OrderTest.java", TEST),
        ("batch/src/main/kotlin/com/shop/batch/BatchApplication.kt", KT),
        ("tool/src/main/java/com/shop/tool/Tool.java", TOOL),
    ]
}

fn open(root: &Path) -> (Project, RunConfigs) {
    let p = Project::open(root).unwrap();
    let c = find(&p, &Index::build(&p), None);
    (p, c)
}

fn launch(p: &Project, c: &RunConfigs, name: &str, debug: Option<u16>) -> Result<Launch, PlanError> {
    let c = c.configs.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("{name}: {:#?}", c.configs));
    plan(c, p, debug, &p.root.join("work"), Lang::Ko)
}

fn env<'a>(l: &'a Launch, k: &str) -> &'a str {
    l.steps[0].env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("")
}

#[test]
fn gradle_project_with_intellij_files() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &sources());
    write(
        d.path(),
        &[
            ("settings.gradle", "include 'api', 'batch', 'tool'"),
            ("gradlew", "#!/bin/sh\n"),
            ("gradlew.bat", ""),
            ("api/build.gradle", ""),
            ("batch/build.gradle.kts", ""),
            ("tool/build.gradle", ""),
            (
                ".idea/runConfigurations/Shop.xml",
                r#"<component name="ProjectRunConfigurationManager">
  <configuration default="false" name="Shop local" type="SpringBootApplicationConfigurationType" factoryName="Spring Boot">
    <option name="ACTIVE_PROFILES" value="local" />
    <option name="ALTERNATIVE_JRE_PATH" value="corretto-17" />
    <option name="ALTERNATIVE_JRE_PATH_ENABLED" value="true" />
    <envs><env name="DB_PASSWORD" value="s3cret&amp;1" /></envs>
    <module name="shop.api.main" />
    <option name="PROGRAM_PARAMETERS" value="--server.port=8081 --title=&quot;내 가게&quot;" />
    <option name="SPRING_BOOT_MAIN_CLASS" value="com.shop.ShopApplication" />
    <option name="VM_PARAMETERS" value="-Xmx512m -Dlog.dir=$PROJECT_DIR$/logs -Dapi.token=abc" />
    <method v="2"><option name="Make" enabled="true" /></method>
  </configuration>
</component>"#,
            ),
            (
                ".run/order test.run.xml",
                r#"<component name="ProjectRunConfigurationManager">
  <configuration default="false" name="order test" type="JUnit" factoryName="JUnit">
    <option name="PACKAGE_NAME" value="com.shop.order" />
    <option name="MAIN_CLASS_NAME" value="com.shop.order.OrderTest" />
    <option name="METHOD_NAME" value="places()" />
    <option name="TEST_OBJECT" value="method" />
    <option name="VM_PARAMETERS" value="-ea" />
  </configuration>
</component>"#,
            ),
            (
                ".idea/workspace.xml",
                r##"<?xml version="1.0" encoding="UTF-8"?>
<project version="4">
  <component name="PropertiesComponent"><![CDATA[{"a": "<b>"}]]></component>
  <component name="RunManager" selected="Application.Tool">
    <configuration default="true" type="Application" factoryName="Application"><option name="MAIN_CLASS_NAME" value="X" /></configuration>
    <configuration name="Tool" type="Application" factoryName="Application" temporary="true">
      <option name="MAIN_CLASS_NAME" value="com.shop.tool.Tool" />
      <option name="PROGRAM_PARAMETERS" value="$FilePath$" />
      <option name="WORKING_DIRECTORY" value="$MODULE_WORKING_DIR$" />
    </configuration>
    <configuration name="gone" type="Application" factoryName="Application"><option name="MAIN_CLASS_NAME" value="com.shop.Gone" /></configuration>
    <configuration name="bootRun" type="GradleRunConfiguration" factoryName="Gradle">
      <ExternalSystemSettings>
        <option name="env"><map><entry key="A" value="1" /></map></option>
        <option name="externalProjectPath" value="$PROJECT_DIR$/api" />
        <option name="scriptParameters" value="-x test" />
        <option name="taskNames"><list><option value=":api:bootRun" /></list></option>
        <option name="vmOptions" value="-Xmx1g -Dx=y" />
      </ExternalSystemSettings>
    </configuration>
    <configuration name="docker" type="Remote"><option name="USE_SOCKET_TRANSPORT" value="true" /><option name="SERVER_MODE" value="false" /><option name="HOST" value="10.0.0.5" /><option name="PORT" value="8000" /></configuration>
    <configuration name="Tomcat 9" type="#com.intellij.j2ee.web.tomcat.TomcatRunConfigurationFactory" factoryName="Local" />
  </component>
</project>"##,
            ),
        ],
    );
    let (p, c) = open(d.path());
    let names: Vec<_> = c.configs.iter().map(|c| (c.name.as_str(), c.origin)).collect();
    let i = Origin::IntelliJ;
    assert_eq!(
        names,
        [
            ("Shop local", i),
            ("order test", i),
            ("Tool", i),
            ("gone", i),
            ("bootRun", i),
            ("docker", i),
            ("Tomcat 9", i),
            // 이미 있는 ShopApplication은 다시 넣지 않는다.
            ("BatchApplication", Origin::Source),
        ]
    );
    assert_eq!(c.selected, Some(2), "IDE에서 골라 둔 구성");

    let l = launch(&p, &c, "Shop local", Some(4000)).unwrap();
    let s = &l.steps[0];
    assert_eq!(s.cwd, p.root);
    assert!(s.argv.iter().any(|a| a.contains("gradlew")) && s.argv.last().unwrap() == "beanlensRun", "{:?}", s.argv);
    assert_eq!(env(&l, "DB_PASSWORD"), "s3cret&1");
    assert_eq!(env(&l, "BEANLENS_MODULE"), p.root.join("api").to_string_lossy());
    assert_eq!(env(&l, "BEANLENS_ARGS"), "--server.port=8081\u{1}--title=내 가게");
    let vm = env(&l, "BEANLENS_JVM");
    assert!(vm.starts_with("-Dspring.profiles.active=local\u{1}-Xmx512m"), "{vm}");
    assert!(vm.contains(&format!("-Dlog.dir={}/logs", p.root.display())) && !vm.contains(r"\\?\"), "{vm}");
    assert!(env(&l, "BEANLENS_DEBUG").contains("server=n") && env(&l, "BEANLENS_DEBUG").ends_with("127.0.0.1:4000"));
    // 보여주는 글과 명령에는 비밀 값이 없다.
    let shown = format!("{:?}{:?}", l.about, s.argv);
    assert!(!shown.contains("s3cret") && !shown.contains("abc") && shown.contains("DB_PASSWORD"), "{shown}");
    assert!(shown.contains("corretto-17"));

    let l = launch(&p, &c, "order test", None).unwrap();
    let a = &l.steps[0].argv;
    assert!(a.windows(2).any(|w| w[0] == "--tests" && w[1] == "com.shop.order.OrderTest.places"), "{a:?}");
    assert_eq!(env(&l, "BEANLENS_TEST_JVM"), "-ea");

    let l = launch(&p, &c, "Tool", None).unwrap();
    assert_eq!(env(&l, "BEANLENS_CWD"), p.root.join("tool").to_string_lossy());
    assert_eq!(c.configs[2].notes, [RunNote::UnknownVariable("FilePath".into())]);

    let l = launch(&p, &c, "bootRun", None).unwrap();
    assert_eq!(l.steps[0].argv[l.steps[0].argv.len() - 4..], [":api:bootRun", "-x", "test", "-Dx=y"]);
    assert_eq!((l.steps[0].cwd.clone(), env(&l, "A")), (p.root.join("api"), "1"));

    let l = launch(&p, &c, "BatchApplication", None).unwrap();
    assert_eq!(env(&l, "BEANLENS_MAIN"), "com.shop.batch.BatchApplicationKt");

    assert_eq!(launch(&p, &c, "gone", None), Err(PlanError::MainNotFound("com.shop.Gone".into())));
    assert_eq!(launch(&p, &c, "docker", None), Err(PlanError::IsAttach));
    assert!(matches!(&c.configs[5].kind, RunKind::Attach { host, port: 8000 } if host == "10.0.0.5"));
    assert_eq!(launch(&p, &c, "Tomcat 9", None), Err(PlanError::NoServer(None)), "이 컴퓨터에 톰캣이 없으면");
}

#[test]
fn maven_project_in_an_eclipse_workspace() {
    let d = tempfile::tempdir().unwrap();
    let ws = d.path();
    let files: Vec<_> = sources().into_iter().map(|(p, s)| (format!("shop/{p}"), s)).collect();
    write(ws, &files.iter().map(|(p, s)| (p.as_str(), *s)).collect::<Vec<_>>());
    let launches = ".metadata/.plugins/org.eclipse.debug.core/.launches";
    write(
        ws,
        &[
            ("shop/pom.xml", "<project><modules><module>api</module></modules></project>"),
            (
                "shop/api/pom.xml",
                "<project><dependencies><dependency><artifactId>spring-boot-starter-tomcat</artifactId><scope>provided</scope></dependency></dependencies></project>",
            ),
            (
                "shop/batch/pom.xml",
                "<project><dependencies><dependency><artifactId>lombok</artifactId><scope>provided</scope></dependency></dependencies></project>",
            ),
            ("shop/tool/pom.xml", "<project/>"),
            ("shop/api/.project", "<projectDescription><name>shop-api</name></projectDescription>"),
            ("shop/tool/.project", "<projectDescription>\n <name>shop-tool</name></projectDescription>"),
            (
                "shop/api/shop.launch",
                r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<launchConfiguration type="org.springframework.ide.eclipse.boot.launch">
    <booleanAttribute key="spring.boot.debug.enable" value="false"/>
    <stringAttribute key="spring.boot.profile" value="dev"/>
    <stringAttribute key="spring.boot.prop.server.port:0" value="18082"/>
    <stringAttribute key="spring.boot.prop.off:1" value="0x"/>
    <mapAttribute key="org.eclipse.debug.core.environmentVariables"><mapEntry key="KEY" value="v"/></mapAttribute>
    <stringAttribute key="org.eclipse.jdt.launching.MAIN_TYPE" value="com.shop.ShopApplication"/>
    <stringAttribute key="org.eclipse.jdt.launching.PROJECT_ATTR" value="shop-api"/>
    <stringAttribute key="org.eclipse.jdt.launching.VM_ARGUMENTS" value="-Xmx1g -Dconf=${workspace_loc:/shop-tool/conf} -Dq=${string_prompt}"/>
</launchConfiguration>"#,
            ),
            (
                &format!("{launches}/tool.launch"),
                r#"<launchConfiguration type="org.eclipse.jdt.launching.localJavaApplication">
    <stringAttribute key="org.eclipse.jdt.launching.MAIN_TYPE" value="com.shop.tool.Tool"/>
    <stringAttribute key="org.eclipse.jdt.launching.PROJECT_ATTR" value="shop-tool"/>
</launchConfiguration>"#,
            ),
            (
                &format!("{launches}/other.launch"),
                r#"<launchConfiguration type="org.eclipse.jdt.launching.localJavaApplication">
    <stringAttribute key="org.eclipse.jdt.launching.MAIN_TYPE" value="x.Y"/>
    <stringAttribute key="org.eclipse.jdt.launching.PROJECT_ATTR" value="another"/>
</launchConfiguration>"#,
            ),
            (
                &format!("{launches}/verify.launch"),
                r#"<launchConfiguration type="org.eclipse.m2e.Maven2LaunchConfigurationType">
    <stringAttribute key="M2_GOALS" value="clean verify"/>
    <stringAttribute key="M2_PROFILES" value="a b"/>
    <booleanAttribute key="M2_SKIP_TESTS" value="true"/>
    <listAttribute key="M2_PROPERTIES"><listEntry value="k=v"/></listAttribute>
    <stringAttribute key="org.eclipse.jdt.launching.WORKING_DIRECTORY" value="${workspace_loc:/shop-api}"/>
</launchConfiguration>"#,
            ),
            (
                &format!("{launches}/remote.launch"),
                r#"<launchConfiguration type="org.eclipse.jdt.launching.remoteJavaApplication">
    <mapAttribute key="org.eclipse.jdt.launching.CONNECT_MAP"><mapEntry key="hostname" value="localhost"/><mapEntry key="port" value="8787"/></mapAttribute>
    <stringAttribute key="org.eclipse.jdt.launching.PROJECT_ATTR" value="shop-api"/>
</launchConfiguration>"#,
            ),
            (
                &format!("{launches}/OrderTest.launch"),
                r#"<launchConfiguration type="org.eclipse.jdt.junit.launchconfig">
    <stringAttribute key="org.eclipse.jdt.junit.CONTAINER" value=""/>
    <stringAttribute key="org.eclipse.jdt.launching.MAIN_TYPE" value="com.shop.order.OrderTest"/>
    <stringAttribute key="org.eclipse.jdt.launching.PROJECT_ATTR" value="shop-api"/>
</launchConfiguration>"#,
            ),
        ],
    );
    let (p, c) = open(&ws.join("shop"));
    let mut names: Vec<_> = c.configs.iter().map(|c| c.name.as_str()).collect();
    names.sort();
    assert_eq!(
        names,
        ["BatchApplication", "OrderTest", "remote", "shop", "tool", "verify"],
        "다른 프로젝트의 것은 뺀다"
    );

    let l = launch(&p, &c, "shop", Some(4000)).unwrap();
    assert_eq!(l.steps.len(), 3, "내장 Tomcat이 provided라서 한 번 더 받는다");
    let a = l.steps[0].argv.join(" ");
    assert!(a.contains("-pl api -am compile dependency:build-classpath -Dmdep.includeScope=runtime"), "{a}");
    let java = &l.steps[2];
    assert_eq!(java.cwd, p.root.join("api"), "Eclipse는 그 프로젝트의 폴더에서 실행한다");
    assert_eq!(java.classpath, [p.root.join("api/target/classes")]);
    assert_eq!(java.classpath_files.len(), 2);
    let a = java.argv[1..].join(" ");
    assert!(a.starts_with("-agentlib:jdwp=") && a.contains("-Dspring.profiles.active=dev"), "{a}");
    assert!(a.contains(&format!("-Dconf={}", p.root.join("tool").join("conf").display())), "{a}");
    assert!(a.ends_with("com.shop.ShopApplication --server.port=8082"), "{a}");
    assert!(l.about.iter().any(|x| x.contains("string_prompt")));

    let (old, new) = (p.root.join("work/classpath-1-0.txt"), p.root.join("work/classpath-1-1.txt"));
    let day = std::time::SystemTime::now() - std::time::Duration::from_secs(25 * 3600);
    std::fs::File::create(&old).unwrap().set_modified(day).unwrap();
    std::fs::File::create(&new).unwrap();
    assert_eq!(launch(&p, &c, "BatchApplication", None).unwrap().steps.len(), 2, "lombok은 실행에 필요 없다");
    assert!(!old.exists() && new.exists(), "지금 쓰는 파일은 두고 오래된 것만 치운다");
    let l = launch(&p, &c, "verify", None).unwrap();
    assert_eq!(l.steps[0].argv[1..], ["clean", "verify", "-Pa,b", "-Dk=v", "-DskipTests"]);
    assert_eq!(l.steps[0].cwd, p.root.join("api"));
    let l = launch(&p, &c, "OrderTest", Some(4000)).unwrap();
    let a = l.steps[0].argv.join(" ");
    assert!(
        a.contains("-pl api -am test -Dtest=com.shop.order.OrderTest") && a.contains("-Dmaven.surefire.debug="),
        "{a}"
    );
    let t = c.configs.iter().find(|c| c.name == "OrderTest").unwrap();
    assert!(matches!(&t.kind, RunKind::Test { select: TestSelect::Class(v), .. } if v.len() == 1));
}

#[test]
fn broken_files_are_skipped() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &sources());
    let deep = "<a>".repeat(5000);
    write(
        d.path(),
        &[
            (".idea/workspace.xml", "<project><component name=\"RunManager\"><configuration"),
            (".idea/runConfigurations/a.xml", ""),
            (".idea/runConfigurations/b.xml", deep.as_str()),
            ("a.launch", "<launchConfiguration type=\"x.y.Zed\"/>"),
            ("b.launch", "<other/>"),
        ],
    );
    let (p, c) = open(d.path());
    let names: Vec<_> = c.configs.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["a", "ShopApplication", "BatchApplication"]);
    assert_eq!(c.selected, Some(1));
    assert_eq!(launch(&p, &c, "ShopApplication", None), Err(PlanError::NoBuildFile));
}

#[test]
fn a_file_knows_what_it_can_run() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &sources());
    let nested = "package com.shop.order;\nclass NestedTest { class Inner { @ParameterizedTest void a() {} } }\n";
    write(
        d.path(),
        &[
            ("settings.gradle", ""),
            ("api/src/test/java/com/shop/order/NestedTest.java", nested),
            (
                "api/src/test/java/com/shop/order/Fixtures.java",
                "package com.shop.order;\nclass Fixtures { void a() {} }\n",
            ),
        ],
    );
    let (p, c) = open(d.path());
    let kind = |f: &str| of_file(&p, &c, f).map(|c| c.kind);
    assert!(matches!(kind("api/src/main/java/com/shop/ShopApplication.java"), Some(RunKind::Main(m)) if m.boot));
    let class = |n: &str| Some(RunKind::Test { select: TestSelect::Class(vec![n.into()]), vm: vec![] });
    assert_eq!(kind("api/src/test/java/com/shop/order/OrderTest.java"), class("com.shop.order.OrderTest"));
    assert_eq!(kind("api/src/test/java/com/shop/order/NestedTest.java"), class("com.shop.order.NestedTest"));
    assert_eq!(kind("api/src/test/java/com/shop/order/Fixtures.java"), None);
    assert_eq!(kind("settings.gradle"), None);
}

#[test]
fn a_tomcat_selection_falls_back_to_something_runnable() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &sources());
    write(
        d.path(),
        &[(
            ".idea/workspace.xml",
            r##"<project><component name="RunManager" selected="Tomcat Server.Tomcat 9">
<configuration name="Tomcat 9" type="#com.intellij.j2ee.web.tomcat.TomcatRunConfigurationFactory" /></component></project>"##,
        )],
    );
    let (_, c) = open(d.path());
    let chosen = &c.configs[c.selected.unwrap()];
    assert!(matches!(chosen.kind, RunKind::Main(_)), "{chosen:?}");
    assert!(c.configs.iter().any(|c| c.name == "Tomcat 9"), "목록에는 남아 있어야 한다");
}

mod imports {
    use super::*;
    use beanlens_core::run::ide::{self, GradleOptions, Ide, MavenOptions, Options};
    use beanlens_core::run::jdk::{self, Jdk, Machine, Reason};
    use beanlens_core::run::{Tool, find};
    use std::collections::BTreeMap;

    fn fake_jdk(d: &Path, name: &str, version: &str) -> Jdk {
        let exe = |n: &str| format!("{name}/bin/{n}{}", if cfg!(windows) { ".exe" } else { "" });
        write(
            d,
            &[
                (&exe("java"), ""),
                (&exe("javac"), ""),
                (&format!("{name}/release"), &format!("JAVA_VERSION=\"{version}\"\n")),
            ],
        );
        Jdk::at(&d.join(name)).unwrap()
    }

    #[test]
    fn settings_of_an_intellij_project() {
        let t = tempfile::tempdir().unwrap();
        let d = beanlens_core::project::canonical(t.path()).unwrap();
        let root = d.join("shop");
        write(&root, &sources());
        write(
            &root,
            &[
                ("settings.gradle", ""),
                (
                    ".idea/misc.xml",
                    r#"<project><component name="ProjectRootManager" languageLevel="JDK_17" project-jdk-name="ms-17"/></project>"#,
                ),
                (
                    ".idea/gradle.xml",
                    r#"<project><component name="GradleSettings"><option name="linkedExternalProjectsSettings"><GradleProjectSettings><option name="distributionType" value="LOCAL"/><option name="gradleHome" value="$PROJECT_DIR$/../gradle-8"/><option name="gradleJvm" value="ms-21"/></GradleProjectSettings></option><option name="offlineMode" value="true"/></component></project>"#,
                ),
                (
                    ".idea/encodings.xml",
                    r#"<project><component name="Encoding"><file url="file://$PROJECT_DIR$/src/main/resources" charset="UTF-8"/><file url="PROJECT" charset="x-windows-949"/></component></project>"#,
                ),
                (
                    ".idea/workspace.xml",
                    r#"<project><component name="RunManager" selected="Spring Boot.dev"><configuration name="dev" type="SpringBootApplicationConfigurationType"><option name="SPRING_BOOT_MAIN_CLASS" value="com.shop.ShopApplication"/><option name="ACTIVE_PROFILES" value="dev"/></configuration></component></project>"#,
                ),
            ],
        );
        let tool = if cfg!(windows) { "gradle-8/bin/gradle.bat" } else { "gradle-8/bin/gradle" };
        write(&d, &[(tool, "")]);
        let (j17, j21) = (fake_jdk(&d, "a", "17.0.9"), fake_jdk(&d, "b", "21.0.1"));
        let m = Machine {
            installed: vec![j17.clone(), j21.clone()],
            named: BTreeMap::from([("ms-17".to_string(), j17.clone()), ("ms-21".to_string(), j21.clone())]),
            ..Default::default()
        };
        let (p, c) = open(&root);
        let o = ide::offers(&p, &c, &m);
        assert_eq!(o.len(), 1, "{o:#?}");
        let o = &o[0];
        assert_eq!(
            (o.ide, o.configs.as_slice(), o.selected.as_deref()),
            (Ide::IntelliJ, &["dev".to_string()][..], Some("dev"))
        );
        // Gradle에 따로 정한 JDK가 먼저다.
        assert_eq!(o.java.as_ref().unwrap().jdk, Some(j21.clone()));
        assert_eq!(o.encoding.as_deref(), Some("EUC-KR"));
        let g = o.gradle.clone().unwrap();
        assert!(g.offline && g.home.is_some(), "{g:?}");

        // 고른 것이 명령에 들어간다.
        let chosen = Options { ide: Ide::IntelliJ, configs: true, gradle: Some(g), maven: None, encoding: None };
        let mut l = launch(&p, &c, "dev", None).unwrap();
        ide::apply(&mut l, &chosen);
        let choice = jdk::pick(&c.configs[0], &p, &m, None).unwrap();
        assert_eq!(choice.why, Reason::Named("ms-21".into()));
        jdk::apply(&mut l, &choice, Lang::Ko);
        let s = &l.steps[0];
        assert_eq!(s.tool, Tool::Gradle);
        assert!(Path::new(&s.argv[0]).ends_with(tool), "{:?}", s.argv);
        assert!(s.argv.contains(&"--offline".to_string()));
        let paths = s.argv.iter().find(|a| a.starts_with("-Porg.gradle.java.installations.paths=")).unwrap();
        assert!(paths.contains(&j17.home.display().to_string()) && paths.contains(&j21.home.display().to_string()));

        // 실행 구성을 고르지 않으면 소스에서 찾은 것만 남는다.
        let none = Options { configs: false, ..chosen };
        let c = find(&p, &Index::build(&p), Some(&none));
        assert!(!c.configs.is_empty() && c.configs.iter().all(|c| c.origin == Origin::Source));
    }

    #[test]
    fn settings_of_an_eclipse_project_outside_its_workspace() {
        let t = tempfile::tempdir().unwrap();
        let d = beanlens_core::project::canonical(t.path()).unwrap();
        let root = d.join("git/order");
        write(&root, &sources());
        std::fs::remove_file(root.join("build.gradle")).ok();
        write(
            &root,
            &[
                ("pom.xml", "<project><artifactId>order</artifactId></project>"),
                (".project", "<projectDescription><name>order</name></projectDescription>"),
                (
                    ".classpath",
                    r#"<classpath><classpathentry kind="con" path="org.eclipse.jdt.launching.JRE_CONTAINER/org.eclipse.jdt.internal.debug.ui.launcher.StandardVMType/JavaSE-1.8"/></classpath>"#,
                ),
                (".settings/org.eclipse.m2e.core.prefs", "activeProfiles=local\neclipse.preferences.version=1\n"),
                (
                    ".settings/org.eclipse.core.resources.prefs",
                    "eclipse.preferences.version=1\nencoding/<project>=EUC-KR\n",
                ),
            ],
        );
        // 프로젝트 옆에 있는 작업 공간에만 실행 구성이 있다.
        let uri = root.to_string_lossy().replace('\\', "/");
        let settings = d.join("maven-settings.xml");
        std::fs::write(&settings, "<settings/>").unwrap();
        let settings_pref = settings.to_string_lossy().replace('\\', "\\\\").replace(':', "\\:");
        write(
            &d.join("git/workspace"),
            &[
                (
                    ".metadata/.plugins/org.eclipse.core.resources/.projects/order/.location",
                    &format!("\u{1}URI//file:/{}\u{0}\u{1}", uri.trim_start_matches('/')),
                ),
                (
                    ".metadata/.plugins/org.eclipse.core.runtime/.settings/org.eclipse.m2e.core.prefs",
                    &format!("eclipse.m2.userSettingsFile={settings_pref}\n"),
                ),
                (
                    ".metadata/.plugins/org.eclipse.debug.core/.launches/order local.launch",
                    r#"<launchConfiguration type="org.springframework.ide.eclipse.boot.launch"><stringAttribute key="spring.boot.profile" value="local"/><stringAttribute key="org.eclipse.jdt.launching.MAIN_TYPE" value="com.shop.ShopApplication"/><stringAttribute key="org.eclipse.jdt.launching.PROJECT_ATTR" value="order"/><stringAttribute key="org.eclipse.jdt.launching.JRE_CONTAINER" value="org.eclipse.jdt.launching.JRE_CONTAINER/org.eclipse.jdt.internal.debug.ui.launcher.StandardVMType/JavaSE-11"/></launchConfiguration>"#,
                ),
            ],
        );
        let (j8, j11) = (fake_jdk(&d, "x", "1.8.0_202"), fake_jdk(&d, "y", "11.0.2"));
        let m = Machine { installed: vec![j8.clone(), j11.clone()], ..Default::default() };
        let (p, c) = open(&root);
        let o = ide::offers(&p, &c, &m);
        assert_eq!(o.len(), 1, "{o:#?}");
        let o = &o[0];
        assert_eq!((o.ide, o.configs.as_slice()), (Ide::Eclipse, &["order local".to_string()][..]));
        let java = o.java.as_ref().unwrap();
        assert_eq!((java.name.as_str(), java.jdk.as_ref()), ("JavaSE-1.8", Some(&j8)));
        assert_eq!(o.encoding.as_deref(), Some("EUC-KR"));
        let want =
            MavenOptions { settings: Some(settings.clone()), profiles: vec!["local".into()], ..Default::default() };
        assert_eq!(o.maven, Some(want.clone()));

        let mut one = c.configs.iter().find(|c| c.name == "order local").unwrap().clone();
        jdk::resolve_named(&mut one, &m);
        assert!(matches!(&one.kind, RunKind::Main(x) if x.java_home == Some(j11.home.clone())), "{one:#?}");
        let mut l = plan(&one, &p, None, &p.root.join("work"), Lang::Ko).unwrap();
        ide::apply(
            &mut l,
            &Options { ide: Ide::Eclipse, configs: true, gradle: None, maven: Some(want), encoding: None },
        );
        let argv = &l.steps[0].argv;
        assert!(argv.windows(2).any(|w| w[0] == "-s" && Path::new(&w[1]) == settings), "{argv:?}");
        assert!(argv.contains(&"-Plocal".to_string()));
    }

    #[test]
    fn nothing_is_offered_without_an_ide() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), &sources());
        let (p, c) = open(t.path());
        assert_eq!(ide::offers(&p, &c, &Machine::default()), []);
        let _ = GradleOptions::default();
    }
}
