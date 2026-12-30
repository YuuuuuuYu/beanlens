//! 진짜 톰캣에 웹 애플리케이션을 올려 실행하고 디버깅한다. `BEANLENS_TOMCAT`이 설치 폴더다.
#![allow(clippy::unwrap_used)]

mod util;

use beanlens_core::charset::UTF_8;
use beanlens_core::index::Index;
use beanlens_core::project::Project;
use beanlens_core::run::server::{self, Tomcat};
use beanlens_core::run::{self, Launch, RunConfig, output};
use beanlens_core::text::Lang;
use beanlens_debug::*;
use beanlens_run::{JobId, JobState, Supervisor};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use util::{breakpoint, spec, write};

/// Java 8로도 컴파일되는 글만 쓴다.
const SERVLET: &str = r#"package com.shop.web;
import NAMESPACE.servlet.http.*;
import javax.naming.InitialContext;
public class Hello extends HttpServlet {
    protected void doGet(HttpServletRequest q, HttpServletResponse r) throws java.io.IOException {
        String jndi;
        try {
            jndi = String.valueOf(new InitialContext().lookup("java:comp/env/shopName"));
        } catch (Exception e) {
            jndi = e.toString();
        }
        String text = com.shop.Lib.name() + "|" + System.getenv("UPLOAD") + "|" + System.getProperty("my.opt") + "|" + jndi; // break:text
        System.out.println("표준출력 주문 확인");
        java.util.logging.Logger.getLogger("shop").info("톰캣로그 배송 시작");
        r.getWriter().print("[" + text + "|" + q.getContextPath() + "]");
    }
}
"#;
const WEB: &str = r#"<web-app><servlet><servlet-name>h</servlet-name><servlet-class>com.shop.web.Hello</servlet-class></servlet>
<servlet-mapping><servlet-name>h</servlet-name><url-pattern>/hello</url-pattern></servlet-mapping></web-app>"#;
const CONTEXT: &str = r#"<Context><Environment name="shopName" value="a &amp; b" type="java.lang.String"/></Context>"#;

fn tomcat() -> Option<Tomcat> {
    let home = std::env::var_os("BEANLENS_TOMCAT").map(PathBuf::from);
    assert!(home.is_some() || std::env::var_os("BEANLENS_NEED_TOMCAT").is_none(), "톰캣이 필요하다");
    home.map(|h| Tomcat::at(&h).expect("톰캣 폴더"))
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn project(root: &Path, t: &Tomcat, port: u16, artifact: &str) -> Project {
    let ns = if t.number().0 >= 10 { "jakarta" } else { "javax" };
    let config = format!(
        r##"<component name="ProjectRunConfigurationManager">
<configuration default="false" name="Tomcat" type="#com.intellij.j2ee.web.tomcat.TomcatRunConfigurationFactory" factoryName="Local" APPLICATION_SERVER_NAME="no such name" ALTERNATIVE_JRE_ENABLED="false">
<option name="COMMON_VM_ARGUMENTS" value="-Dmy.opt=&quot;x y&quot; -Xmx256m" />
<deployment><artifact name="{artifact}"><settings><option name="CONTEXT_PATH" value="/shop" /></settings></artifact></deployment>
<server-settings><option name="BASE_DIRECTORY_NAME" value="b" /><option name="HTTP_PORT" value="{port}" /></server-settings>
<envs><env name="UPLOAD" value="$PROJECT_DIR$/../upload" /></envs>
<method v="2"><option name="Make" enabled="true" /></method></configuration></component>"##
    );
    write(
        root,
        &[
            ("web/src/main/java/com/shop/web/Hello.java", &SERVLET.replace("NAMESPACE", ns)),
            ("web/src/main/webapp/WEB-INF/web.xml", WEB),
            ("web/src/main/webapp/META-INF/context.xml", CONTEXT),
            (
                "lib/src/main/java/com/shop/Lib.java",
                "package com.shop;\npublic class Lib { public static String name() { return \"lib\"; } }\n",
            ),
            (".run/Tomcat.run.xml", &config),
        ],
    );
    Project::open(root).unwrap()
}

fn gradle(root: &Path, t: &Tomcat) {
    let api = t.home.join("lib/servlet-api.jar").to_string_lossy().replace('\\', "/");
    let web = format!(
        "plugins {{ id 'war' }}\ndependencies {{\n  implementation project(':lib')\n  compileOnly files('{api}')\n}}\n"
    );
    write(
        root,
        &[
            ("settings.gradle", "rootProject.name = 'shop'\ninclude 'web', 'lib'\n"),
            ("lib/build.gradle", "plugins { id 'java-library' }\n"),
            ("web/build.gradle", &web),
        ],
    );
}

fn maven(root: &Path, t: &Tomcat) {
    let dep = if t.number().0 >= 10 {
        ("jakarta.servlet", "jakarta.servlet-api", "5.0.0")
    } else {
        ("javax.servlet", "javax.servlet-api", "3.1.0")
    };
    let head = "<project xmlns=\"http://maven.apache.org/POM/4.0.0\"><modelVersion>4.0.0</modelVersion>";
    let parent = "<parent><groupId>com.shop</groupId><artifactId>shop</artifactId><version>1.0</version></parent>";
    let api = format!(
        "<dependency><groupId>{}</groupId><artifactId>{}</artifactId><version>{}</version><scope>provided</scope></dependency>",
        dep.0, dep.1, dep.2
    );
    let lib = "<dependency><groupId>com.shop</groupId><artifactId>lib</artifactId><version>1.0</version></dependency>";
    write(
        root,
        &[
            (
                "pom.xml",
                &format!(
                    "{head}<groupId>com.shop</groupId><artifactId>shop</artifactId><version>1.0</version><packaging>pom</packaging><modules><module>lib</module><module>web</module></modules><properties><maven.compiler.source>8</maven.compiler.source><maven.compiler.target>8</maven.compiler.target><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties></project>"
                ),
            ),
            ("lib/pom.xml", &format!("{head}{parent}<artifactId>lib</artifactId></project>")),
            (
                "web/pom.xml",
                &format!(
                    "{head}{parent}<artifactId>web</artifactId><packaging>war</packaging><dependencies>{api}{lib}</dependencies><build><finalName>storefront</finalName><plugins><plugin><artifactId>maven-war-plugin</artifactId><version>3.4.0</version></plugin></plugins></build></project>"
                ),
            ),
        ],
    );
}

fn config(p: &Project, t: &Tomcat) -> RunConfig {
    let found = run::find(p, &Index::build(p), None);
    assert_eq!(found.configs.len(), 1, "{:#?}", found.configs);
    let mut c = found.configs[0].clone();
    server::resolve(&mut c, p, None, std::slice::from_ref(t));
    c
}

struct App {
    sup: Supervisor,
    id: JobId,
    out: Arc<Mutex<Vec<u8>>>,
    answered: usize,
}

fn start(l: &Launch) -> App {
    let (sup, out) = util::supervisor();
    let mut spec = spec(l);
    spec.code_page = output::code_page(UTF_8);
    // Windows에서는 새 프로세스가 레지스트리에 적힌 환경을 받는다. 시험이 정한 것을 쓰게 한다.
    for s in &mut spec.steps {
        for k in ["PATH", "JAVA_HOME", "JRE_HOME"] {
            let v = std::env::var(if k == "JRE_HOME" { "JAVA_HOME" } else { k });
            s.env.extend(v.ok().filter(|_| cfg!(windows)).map(|v| (k.to_string(), v)));
        }
    }
    let id = sup.submit(spec);
    App { sup, id, out, answered: 0 }
}

impl App {
    /// 끝까지 성공하기를 기다린다.
    fn succeed(&mut self) {
        let t = Instant::now();
        loop {
            while self.text().matches("\x1b[6n").count() > self.answered {
                self.sup.write(self.id, b"\x1b[1;1R");
                self.answered += 1;
            }
            match self.sup.jobs().into_iter().find(|j| j.id == self.id).unwrap().state {
                JobState::Done(beanlens_run::End::Success) => return,
                JobState::Done(end) => panic!("{end:?}\n{}", self.text()),
                _ => assert!(t.elapsed() < Duration::from_secs(300), "끝나지 않는다\n{}", self.text()),
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.out.lock().unwrap()).into_owned()
    }

    fn wait(&mut self, what: &str) {
        let t = Instant::now();
        while !self.text().contains(what) {
            // Windows의 터미널은 단계마다 커서 자리를 물은 다음 답을 기다린다.
            while self.text().matches("\x1b[6n").count() > self.answered {
                self.sup.write(self.id, b"\x1b[1;1R");
                self.answered += 1;
            }
            let state = self.sup.jobs().into_iter().find(|j| j.id == self.id).unwrap().state;
            let ok = !matches!(state, JobState::Done(_)) && t.elapsed() < Duration::from_secs(300);
            assert!(ok, "'{what}'가 나오지 않는다 {state:?}\n{}", self.text());
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn get(port: u16, path: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

fn serves(p: &Project, t: &Tomcat, port: u16) {
    let c = config(p, t);
    let work = p.root.join(".work");
    let mut l = run::plan(&c, p, None, &work, Lang::Ko).unwrap();
    output::apply(&mut l, UTF_8, p, &work).unwrap();
    assert!(l.about.iter().any(|a| a.contains(&format!("http://localhost:{port}/shop/"))), "{:?}", l.about);
    let mut app = start(&l);
    app.wait("Server startup in");
    let got = get(port, "/shop/hello");
    let want = format!("[lib|{}/../upload|x y|a & b|/shop]", p.root.display());
    assert!(got.contains(&want), "{got}\n바란 것 {want}\n{}", app.text());
    app.wait("표준출력 주문 확인");
    app.wait("톰캣로그 배송 시작");
}

/// 떠 있는 서버는 두고 다시 빌드한 다음 설정을 새로 적으면, 톰캣이 애플리케이션만 다시 올린다.
fn redeploys(p: &Project, t: &Tomcat, port: u16) {
    let c = config(p, t);
    let work = p.root.join(".work");
    let mut l = run::plan(&c, p, None, &work, Lang::Ko).unwrap();
    l.each_list(|l| output::apply(l, UTF_8, p, &work)).unwrap();
    let mut app = start(&l);
    app.wait("Server startup in");
    assert!(get(port, "/shop/hello").contains("[lib|"), "{}", app.text());

    write(
        &p.root,
        &[(
            "lib/src/main/java/com/shop/Lib.java",
            "package com.shop;\npublic class Lib { public static String name() { return \"changed\"; } }\n",
        )],
    );
    let live = l.live.clone().unwrap();
    start(&Launch { steps: live.redeploy, about: vec![], browse: None, live: None }).succeed();
    for f in &live.fill {
        beanlens_run::redeploy(&util::fill_of(f)).unwrap();
    }
    let until = Instant::now() + Duration::from_secs(120);
    loop {
        // 다시 올리는 동안에는 404가 나오거나 끊길 수 있다.
        let got = TcpStream::connect(("127.0.0.1", port)).map(|_| get(port, "/shop/hello")).unwrap_or_default();
        if got.contains("[changed|") {
            break;
        }
        assert!(Instant::now() < until, "다시 올라오지 않는다: {got}\n{}", app.text());
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[test]
fn a_gradle_war_runs_and_stops_at_a_breakpoint() {
    let Some(t) = tomcat() else { return };
    let d = tempfile::Builder::new().prefix("web app").tempdir().unwrap();
    let port = free_port();
    gradle(d.path(), &t);
    let p = project(d.path(), &t, port, "Gradle : shop : web.war (exploded)");
    serves(&p, &t, port);

    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let on: Sink = Arc::new(move |e| drop(tx.lock().unwrap().send(e)));
    let (dbg, jdwp) = Debugger::listen(Sources { packages: util::packages(&p) }, on).unwrap();
    dbg.send(Command::Breakpoints(vec![breakpoint(&p.root, 1, "web/src/main/java/com/shop/web/Hello.java", "text")]));
    let l = run::plan(&config(&p, &t), &p, Some(jdwp), &p.root.join(".work"), Lang::Ko).unwrap();
    let mut app = start(&l);
    app.wait("Server startup in");
    let ask = std::thread::spawn(move || get(port, "/shop/hello"));
    let until = Instant::now() + Duration::from_secs(60);
    let stop = loop {
        let left = until.checked_duration_since(Instant::now()).expect("멈추지 않는다");
        if let Event::Stopped(s) = rx.recv_timeout(left).expect("멈추지 않는다") {
            break s;
        }
    };
    assert!(stop.frames[0].class.ends_with("Hello"), "{:?}", stop.frames[0]);
    dbg.send(Command::Continue);
    assert!(ask.join().unwrap().contains("[lib|"));
    drop(app);
    redeploys(&p, &t, free_again(port));
}

/// 필요한 것을 Maven Central에서 받으므로 CI에서만 돈다.
#[test]
fn a_maven_war_runs() {
    let Some(t) = tomcat().filter(|_| std::env::var_os("BEANLENS_E2E").is_some()) else { return };
    let d = tempfile::Builder::new().prefix("web app").tempdir().unwrap();
    let port = free_port();
    maven(d.path(), &t);
    let p = project(d.path(), &t, port, "web:war exploded");
    serves(&p, &t, port);
    // war로 묶지 않고 컴파일한 폴더와 jar를 붙였다. `provided`인 것은 빠진다.
    let made = descriptor(&p);
    assert!(made.contains("lib/target/classes") || made.contains(r"lib\target\classes"), "{made}");
    assert!(!made.contains("servlet-api"), "{made}");
    assert!(!p.root.join("web/target/storefront.war").exists());
    redeploys(&p, &t, free_again(port));
}

/// 앞서 띄운 서버가 다 끝나 포트가 풀릴 때까지 기다린다.
fn free_again(port: u16) -> u16 {
    let until = Instant::now() + Duration::from_secs(60);
    while TcpListener::bind(("127.0.0.1", port)).is_err() || TcpStream::connect(("127.0.0.1", port)).is_ok() {
        assert!(Instant::now() < until, "포트가 풀리지 않는다");
        std::thread::sleep(Duration::from_millis(200));
    }
    port
}

/// 톰캣이 읽은 설명 파일
fn descriptor(p: &Project) -> String {
    let tomcats = std::fs::read_dir(p.root.join(".work/tomcat")).unwrap().flatten();
    let found = tomcats.map(|d| d.path().join("conf/Catalina/localhost/shop.xml")).find(|f| f.is_file());
    std::fs::read_to_string(found.expect("설명 파일")).unwrap()
}
