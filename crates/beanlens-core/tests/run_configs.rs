//! IntelliJ·Eclipse 실행 구성을 읽고 명령으로 푸는 과정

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
    let c = find(&p, &Index::build(&p));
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
    assert_eq!(launch(&p, &c, "Tomcat 9", None), Err(PlanError::Unsupported("Tomcat".into())));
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
