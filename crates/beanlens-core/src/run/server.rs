//! 톰캣에 올려 실행하는 웹 애플리케이션(WAR).
//!
//! 설치된 톰캣은 고치지 않는다. 설정(`conf`)을 이 프로그램의 폴더에 복사해서 거기에 포트와 애플리케이션을 넣고,
//! 그 폴더를 `CATALINA_BASE`로 삼아 실행한다. IntelliJ와 Eclipse도 같은 방식이다.

use super::launch::Build;
use super::xml::{self, El};
use super::{RunConfig, RunKind, read_small, workspace};
use crate::keymap;
use crate::project::{FileData, Project};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Server {
    /// IDE에 등록된 이름. 설치된 자리를 찾는 데 쓴다
    pub named: Option<String>,
    /// 톰캣을 설치한 폴더
    pub home: Option<PathBuf>,
    /// 설치 폴더의 `conf` 대신 쓸 설정
    pub conf: Option<PathBuf>,
    /// 없으면 `server.xml`에 적힌 대로
    pub port: Option<u16>,
    pub vm: Vec<String>,
    pub java_home: Option<PathBuf>,
    pub apps: Vec<App>,
    /// JMX를 이 컴퓨터에만 열 포트
    pub jmx: Option<u16>,
    /// 뜨면 브라우저를 연다
    pub browse: bool,
    /// 열 주소. 없으면 첫 애플리케이션
    pub url: Option<String>,
    /// 빌드하지 않고 앞서 만든 것을 올린다
    pub skip_build: bool,
    /// 빌드하기 전에 할 Gradle 작업이나 Maven 골
    pub tasks: Vec<String>,
    /// 업데이트를 누르면 할 것. 정한 것이 없으면 다시 시작한다
    pub update: Option<Update>,
    /// 창을 벗어날 때 할 것. 정한 것이 없으면 아무것도 하지 않는다
    pub leave: Option<Update>,
}

/// 떠 있는 서버를 고친 것으로 바꾸는 방법
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Update {
    Nothing,
    /// 화면과 설정 파일만
    Resources,
    /// 클래스까지. 디버그 중이면 바꿔 끼운다
    Classes,
    /// 애플리케이션만 다시 올린다
    Redeploy,
    /// 서버를 다시 시작한다
    Restart,
}

impl Update {
    /// IDE가 적는 이름. `update-classes-and-resources`, `redeploy-artifacts`처럼 생겼다
    pub fn named(s: &str) -> Option<Self> {
        let has = |w: &str| s.contains(w);
        match () {
            _ if has("restart") => Some(Self::Restart),
            _ if has("redeploy") => Some(Self::Redeploy),
            _ if has("classes") => Some(Self::Classes),
            _ if has("resources") => Some(Self::Resources),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct App {
    /// IDE가 부르는 이름
    pub name: String,
    /// 주소에서 애플리케이션이 시작하는 자리. 맨 위면 빈 글이다
    pub path: String,
    /// 빌드하지 않고 그대로 올릴 폴더나 war
    pub ready: Option<PathBuf>,
    /// 웹 파일이 든 소스 폴더
    pub source: Option<PathBuf>,
    /// 빌드할 모듈
    pub module: Option<String>,
    /// war 파일로 묶어서 올린다. 아니면 펼친 채로 올린다
    pub packed: bool,
}

/// 사용자가 이 프로그램에서 바꾼 것. IDE의 파일에는 적지 않는다
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub home: Option<PathBuf>,
    pub port: Option<u16>,
    /// 애플리케이션의 이름과 주소
    pub paths: BTreeMap<String, String>,
    /// 애플리케이션의 이름과, war 파일로 올릴지
    pub packed: BTreeMap<String, bool>,
    pub vm: Option<String>,
    pub java_home: Option<PathBuf>,
    /// 0이면 끈다
    pub jmx: Option<u16>,
    pub browse: Option<bool>,
    pub url: Option<String>,
    pub build: Option<bool>,
    pub tasks: Option<String>,
    /// 예전에 `이름=값;이름=값` 한 줄로 저장한 환경 변수. 읽기만 하고, 새로 저장할 때는 [`vars`](Self::vars)에 적는다
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    /// 환경 변수의 이름과 값. 실행 구성의 것에 더하고, 같은 이름은 바꾼다
    pub vars: Vec<(String, String)>,
    pub update: Option<Update>,
    pub leave: Option<Update>,
}

impl Saved {
    /// 저장해 둔 환경 변수. 예전 형식도 함께 읽는다.
    pub fn variables(&self) -> Vec<(String, String)> {
        let mut all = self.env.as_deref().map(env_pairs).unwrap_or_default();
        all.extend(self.vars.iter().cloned());
        all
    }
}

/// 붙여 넣은 글에서 환경 변수를 읽는다. 여러 줄이면 `.env`처럼, 한 줄이면 `이름=값;이름=값`으로 읽는다.
/// 한 줄인데 `;` 뒤에 `=`가 없는 조각이 있으면 `PATH`처럼 값에 든 `;`로 본다.
pub fn pasted_env(text: &str) -> Vec<(String, String)> {
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if text.contains('\n') {
        return super::intellij::dotenv(text);
    }
    let text = text.strip_prefix("export ").unwrap_or(text);
    if text.split(';').all(|p| p.trim().is_empty() || p.contains('=')) {
        return env_pairs(text);
    }
    super::intellij::dotenv(text)
}

/// `이름=값;이름=값`. 값에 든 `;`는 `\;`로 적는다.
pub fn env_pairs(text: &str) -> Vec<(String, String)> {
    let mut parts = vec![String::new()];
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&';') => parts.last_mut().into_iter().for_each(|p| p.extend(chars.next())),
            ';' => parts.push(String::new()),
            _ => parts.last_mut().into_iter().for_each(|p| p.push(c)),
        }
    }
    let one = |p: &String| p.split_once('=').map(|(k, v)| (k.trim().to_string(), v.to_string()));
    parts.iter().filter_map(one).filter(|(k, _)| !k.is_empty()).collect()
}

/// `/`와 빈 글은 맨 위를 뜻하고, 나머지는 `/`로 시작한다.
pub fn context(s: &str) -> String {
    let s = s.trim().trim_matches('/');
    if s.is_empty() { String::new() } else { format!("/{s}") }
}

/// 입력 칸에 보여줄 한 줄. [`split_args`](super::split_args)로 되돌리면 같은 것이 된다.
pub fn join_args(v: &[String]) -> String {
    let one = |a: &String| {
        let a = a.replace('"', "\\\"");
        if a.is_empty() || a.contains(char::is_whitespace) { format!("\"{a}\"") } else { a }
    };
    v.iter().map(one).collect::<Vec<_>>().join(" ")
}

// ── 설치된 톰캣 ─────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tomcat {
    pub home: PathBuf,
    /// `9.0.98`. 알 수 없으면 비어 있다
    pub version: String,
    /// IDE에 등록된 이름들
    pub names: Vec<String>,
    /// IDE에 따로 정한 `CATALINA_BASE`
    pub base: Option<PathBuf>,
}

impl Tomcat {
    pub fn at(home: &Path) -> Option<Self> {
        let there = ["bin/bootstrap.jar", "lib/catalina.jar"].iter().all(|f| home.join(f).is_file());
        // 6보다 낮은 것은 `server/lib`에 있다.
        let old = home.join("server/lib/catalina.jar").is_file() && home.join("bin/bootstrap.jar").is_file();
        ((there || old) && conf_of(home).is_some()).then(|| Self {
            home: home.into(),
            version: version(home),
            names: vec![],
            base: None,
        })
    }

    pub fn number(&self) -> (u32, u32) {
        let mut n = self.version.split('.').map(|v| v.parse().ok());
        (n.next().flatten().unwrap_or(0), n.next().flatten().unwrap_or(0))
    }

    /// 이 톰캣이 필요로 하는 자바
    pub fn least_java(&self) -> u32 {
        match self.number() {
            (11.., _) => 17,
            (10, 1..) => 11,
            _ => 8,
        }
    }

    pub fn label(&self) -> String {
        format!("Tomcat {}", self.version).trim_end().to_string()
    }
}

/// 설정 폴더. 리눅스 배포판의 패키지는 `/etc/tomcat10`에 따로 둔다.
pub(super) fn conf_of(home: &Path) -> Option<PathBuf> {
    let etc = home.file_name().map(|n| Path::new("/etc").join(n));
    [Some(home.join("conf")), etc].into_iter().flatten().find(|d| d.join("server.xml").is_file())
}

fn version(home: &Path) -> String {
    let text = std::fs::read(home.join("RELEASE-NOTES")).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let written = text.split_once("Apache Tomcat Version ").map(|(_, v)| v);
    let name = home.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let digits = |s: &str| -> String {
        s.trim_start_matches(|c: char| !c.is_ascii_digit())
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect::<String>()
            .trim_end_matches('.')
            .to_string()
    };
    written.map(digits).filter(|v| !v.is_empty()).unwrap_or_else(|| digits(&name))
}

/// 이 컴퓨터의 톰캣. IDE에 등록된 것, 환경 변수, 흔히 두는 자리에서 찾는다.
pub fn installed(root: &Path) -> Vec<Tomcat> {
    let mut out: Vec<Tomcat> = vec![];
    let mut add = |home: &Path, name: Option<String>, base: Option<PathBuf>| {
        let Some(t) = Tomcat::at(home) else { return };
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
        let i = out.iter().position(|o| real(&o.home) == real(home)).unwrap_or_else(|| {
            out.push(t);
            out.len() - 1
        });
        out[i].names.extend(name);
        out[i].base = out[i].base.take().or(base);
    };
    for d in keymap::intellij_dirs() {
        let read = |f: &str| read_small(&d.join("options").join(f)).as_deref().and_then(xml::parse);
        if let Some(x) = read("javaeeAppServers.xml") {
            for (name, home, base) in intellij_servers(&x) {
                add(&home, Some(name), base);
            }
        }
        if let Some(x) = read("smart.tomcat.xml") {
            for i in all(&x, "TomcatInfo") {
                if let Some(p) = i.option("path") {
                    add(Path::new(p), i.option("name").map(str::to_string), None);
                }
            }
        }
    }
    for w in workspace::all(root) {
        for (id, home) in eclipse_runtimes(&w) {
            add(&home, Some(id), None);
        }
    }
    for k in ["CATALINA_HOME", "TOMCAT_HOME"] {
        if let Some(h) = std::env::var_os(k).filter(|h| !h.is_empty()) {
            add(Path::new(&h), None, None);
        }
    }
    let like = |d: &PathBuf| {
        let n = d.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        n.contains("tomcat") || n.contains("tomee")
    };
    for d in places().iter().flat_map(|p| super::jdk::dirs(p)).filter(like) {
        // 압축을 풀면 같은 이름의 폴더가 한두 겹 더 생기곤 한다. Homebrew는 `libexec`에 둔다.
        let inner = super::jdk::dirs(&d);
        let deeper: Vec<PathBuf> = inner.iter().filter(|d| like(d)).flat_map(|d| super::jdk::dirs(d)).collect();
        [d].iter().chain(&inner).chain(&deeper).for_each(|d| add(d, None, None));
    }
    out
}

/// 톰캣을 흔히 두는 자리
fn places() -> Vec<PathBuf> {
    let home = PathBuf::from(super::intellij::home());
    let mut out: Vec<PathBuf> =
        ["", "Documents", "Downloads", "Desktop", "dev", "tools", "servers"].iter().map(|d| home.join(d)).collect();
    if cfg!(windows) {
        for p in ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(std::env::var_os).map(PathBuf::from) {
            out.extend([p.join("Apache Software Foundation"), p]);
        }
        out.extend(super::jdk::drives());
    } else {
        let common = ["/opt", "/usr/local", "/usr/share", "/opt/homebrew/opt", "/usr/local/opt", "/Applications"];
        out.extend(common.map(PathBuf::from));
    }
    out
}

fn all<'a>(x: &'a El, name: &str) -> Vec<&'a El> {
    let mut v = vec![];
    x.find(name, &mut v);
    v
}

/// `<ServerDK NAME="Tomcat 9"><DATA><option name="CATALINA_HOME" …/></DATA></ServerDK>`
fn intellij_servers(x: &El) -> Vec<(String, PathBuf, Option<PathBuf>)> {
    let path = |s: &str| PathBuf::from(super::intellij::plain(s, Path::new("")));
    all(x, "ServerDK")
        .into_iter()
        .filter_map(|s| {
            let get = |k: &str| all(s, "option").into_iter().find(|o| o.attr("name") == Some(k))?.attr("value");
            let get = |k: &str| get(k).filter(|v| !v.trim().is_empty()).map(path);
            Some((s.attr("NAME")?.trim().to_string(), get("CATALINA_HOME")?, get("CATALINA_BASE")))
        })
        .collect()
}

pub(super) fn eclipse_runtimes(ws: &Path) -> Vec<(String, PathBuf)> {
    let x = workspace::pref(ws, "org.eclipse.wst.server.core", "runtimes");
    let Some(x) = x.as_deref().and_then(xml::parse) else { return vec![] };
    x.all("runtime").filter_map(|r| Some((r.attr("id")?.to_string(), PathBuf::from(r.attr("location")?)))).collect()
}

// ── 웹 모듈 ─────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Web {
    pub module: String,
    pub name: String,
}

/// war로 묶는 모듈들
pub fn web_modules(p: &Project) -> Vec<Web> {
    let mut out: Vec<Web> = vec![];
    for f in p.files.iter().filter(|f| matches!(f.data, FileData::Build(_))) {
        let (dir, file) = f.path.rsplit_once('/').unwrap_or(("", &f.path));
        if !matches!(file, "pom.xml" | "build.gradle" | "build.gradle.kts") || out.iter().any(|w| w.module == dir) {
            continue;
        }
        let Some(t) = read_small(&p.root.join(&f.path)) else { continue };
        let maven = file == "pom.xml";
        if !(if maven { maven_war(&t) } else { gradle_war(&t) }) {
            continue;
        }
        let folder = p.dir_of(dir).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let name = if maven { artifact(&t).unwrap_or(folder) } else { folder };
        out.push(Web { module: dir.to_string(), name });
    }
    out
}

fn maven_war(pom: &str) -> bool {
    let t: String = super::java::without_comments(pom).split_whitespace().collect();
    t.contains("<packaging>war</packaging>")
}

fn gradle_war(t: &str) -> bool {
    t.lines().map(str::trim).filter(|l| !l.starts_with("//") && !l.starts_with('*')).any(|l| {
        let quoted = l.contains("'war'") || l.contains("\"war\"");
        l == "war" || l == "`war`" || (quoted && (l.contains("id") || l.contains("plugin")))
    })
}

/// 부모의 것이 아닌, 이 pom의 `artifactId`
fn artifact(pom: &str) -> Option<String> {
    let t = super::java::without_comments(pom);
    let own = match (t.find("<parent>"), t.find("</parent>")) {
        (Some(a), Some(b)) if a < b => format!("{}{}", &t[..a], &t[b..]),
        _ => t,
    };
    let v = own.split_once("<artifactId>")?.1.split_once("</artifactId>")?.0.trim();
    Some(v.to_string()).filter(|v| !v.contains('$'))
}

/// IDE가 부르는 이름에서 모듈을 찾는다.
/// `web:war exploded`, `Gradle : com.shop : web.war (exploded)`, `shop.web.main`
pub(super) fn bind(p: &Project, webs: &[Web], s: &mut Server) {
    if s.apps.is_empty() {
        s.apps = webs.iter().map(|w| App { name: w.name.clone(), ..Default::default() }).collect();
    }
    let one = webs.len() == 1 && s.apps.len() == 1;
    for a in &mut s.apps {
        let inside = |d: &Option<PathBuf>| {
            let d = d.as_ref()?;
            let d = crate::project::canonical(d).unwrap_or_else(|_| d.clone());
            webs.iter().filter(|w| d.starts_with(p.dir_of(&w.module))).max_by_key(|w| w.module.len())
        };
        if let Some(w) = inside(&a.ready) {
            // 이 프로젝트가 만드는 것이면 늘 새로 만든다.
            (a.module, a.ready) = (Some(w.module.clone()), None);
        }
        if a.ready.is_some() || a.module.is_some() {
            continue;
        }
        let n = a.name.split(":war").next().unwrap_or("").rsplit(" : ").next().unwrap_or("").trim();
        let n = n.split(".war").next().unwrap_or("").trim();
        let hit = inside(&a.source)
            .or_else(|| webs.iter().find(|w| w.name == n))
            // 버전이 붙은 이름: `web-1.0`
            .or_else(|| webs.iter().filter(|w| n.starts_with(&format!("{}-", w.name))).max_by_key(|w| w.name.len()))
            .or_else(|| webs.iter().filter(|w| n.split('.').any(|x| x == w.name)).max_by_key(|w| w.name.len()))
            .or_else(|| webs.first().filter(|_| one));
        a.module = hit.map(|w| w.module.clone());
    }
}

// ── 고르기 ──────────────────────────────────────────────────

/// 서블릿을 `jakarta`로 쓰는지. 둘 다 없으면 모른다. 톰캣은 10부터 `jakarta`만 읽는다.
fn jakarta(p: &Project, s: &Server) -> Option<bool> {
    let mut old = false;
    for m in s.apps.iter().filter_map(|a| a.module.as_ref()) {
        for f in ["pom.xml", "build.gradle", "build.gradle.kts"] {
            let t = read_small(&p.dir_of(m).join(f)).unwrap_or_default();
            if t.contains("jakarta.servlet") || t.contains("jakarta.platform") {
                return Some(true);
            }
            old |= ["javax.servlet", "servlet-api", "javax:javaee"].iter().any(|k| t.contains(k));
        }
    }
    old.then_some(false)
}

/// 사용자가 바꾼 것을 덮어쓰고, 쓸 톰캣을 정한다. 톰캣 구성이 아니면 아무 일도 하지 않는다.
pub fn resolve(c: &mut RunConfig, p: &Project, saved: Option<&Saved>, found: &[Tomcat]) {
    let RunKind::Server(s) = &mut c.kind else { return };
    if let Some(o) = saved {
        s.port = o.port.or(s.port);
        for a in &mut s.apps {
            if let Some(x) = o.paths.get(&a.name) {
                a.path = context(x);
            }
            a.packed = o.packed.get(&a.name).copied().unwrap_or(a.packed);
        }
        if let Some(v) = &o.vm {
            s.vm = super::split_args(v, false);
        }
        s.java_home = o.java_home.clone().or_else(|| s.java_home.take());
        s.jmx = o.jmx.map_or(s.jmx, |p| Some(p).filter(|p| *p > 0));
        s.browse = o.browse.unwrap_or(s.browse);
        if let Some(u) = &o.url {
            s.url = Some(u.trim().to_string()).filter(|u| !u.is_empty());
        }
        s.skip_build = o.build.map_or(s.skip_build, |b| !b);
        if let Some(t) = &o.tasks {
            s.tasks = super::split_args(t, false);
        }
        s.update = o.update.or(s.update);
        s.leave = o.leave.or(s.leave);
        for (k, v) in o.variables() {
            c.env.retain(|(n, _)| *n != k);
            c.env.push((k, v));
        }
    }
    let same = |h: &Path| found.iter().find(|t| t.home == h).cloned().or_else(|| Tomcat::at(h));
    let picked = saved.and_then(|o| same(o.home.as_ref()?));
    let written = || s.home.as_deref().and_then(same);
    let named = || {
        let n = s.named.as_ref()?;
        found.iter().find(|t| t.names.iter().any(|x| x.eq_ignore_ascii_case(n))).cloned()
    };
    // 이 컴퓨터에 그 이름이 없으면 이름에 든 버전으로 찾는다: `Tomcat 9.0.59`, `Apache Tomcat v8.5`
    let newest = |ok: &dyn Fn(&Tomcat) -> bool| found.iter().filter(|t| ok(t)).max_by_key(|t| numbers(t)).cloned();
    let alike = || {
        let n = s.named.as_ref()?;
        let v: String = n.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| !c.is_whitespace()).collect();
        let major = v.split('.').next()?.parse::<u32>().ok()?;
        found.iter().find(|t| t.version == v).cloned().or_else(|| newest(&|t| t.number().0 == major))
    };
    let kind = jakarta(p, s);
    let fits = |t: &Tomcat| kind.is_none_or(|j| j == (t.number().0 >= 10));
    let t =
        picked.or_else(written).or_else(named).or_else(alike).or_else(|| newest(&fits)).or_else(|| newest(&|_| true));
    s.home = t.as_ref().map(|t| t.home.clone());
    if s.conf.is_none() {
        s.conf = t.and_then(|t| t.base).map(|b| b.join("conf")).filter(|c| c.join("server.xml").is_file());
    }
}

fn numbers(t: &Tomcat) -> Vec<u32> {
    t.version.split('.').map(|v| v.parse().unwrap_or(0)).collect()
}

/// 애플리케이션이 쓰는 서블릿과 톰캣의 짝이 맞지 않으면, 띄워도 404만 나온다.
pub(super) fn mismatch(p: &Project, s: &Server, t: &Tomcat) -> Option<bool> {
    let j = jakarta(p, s)?;
    (t.number().0 != 0 && j != (t.number().0 >= 10)).then_some(j)
}

// ── server.xml ──────────────────────────────────────────────

struct Tag {
    start: usize,
    end: usize,
    name: String,
    close: bool,
    empty: bool,
}

/// 주석과 선언을 건너뛰며 태그의 자리를 찾는다. 고칠 곳만 바꾸고 나머지는 글자 그대로 둔다.
fn tags(x: &str) -> Vec<Tag> {
    let mut out = vec![];
    let mut i = 0;
    while let Some(a) = x[i..].find('<').map(|a| a + i) {
        let r = &x[a..];
        let skip = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>"), ("<!", ">")];
        if let Some((open, close)) = skip.iter().find(|(o, _)| r.starts_with(o)) {
            let Some(b) = r[open.len()..].find(close) else { break };
            i = a + open.len() + b + close.len();
            continue;
        }
        let mut quote = None;
        let end = r.char_indices().skip(1).find(|(_, c)| {
            match quote {
                Some(q) if q == *c => quote = None,
                None if matches!(c, '"' | '\'') => quote = Some(*c),
                None if *c == '>' => return true,
                _ => {}
            }
            false
        });
        let Some((end, _)) = end else { break };
        let inner = &r[1..end];
        let close = inner.starts_with('/');
        let name = inner.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        out.push(Tag { start: a, end: a + end + 1, name: name.into(), close, empty: inner.ends_with('/') });
        i = a + end + 1;
    }
    out
}

/// 이 태그부터 짝이 되는 닫는 태그까지
fn whole(t: &[Tag], i: usize) -> (usize, usize) {
    if t[i].empty {
        return (t[i].start, t[i].end);
    }
    let mut depth = 0;
    for x in t[i..].iter().filter(|x| x.name == t[i].name && !x.empty) {
        depth = if x.close { depth - 1 } else { depth + 1 };
        if depth == 0 {
            return (t[i].start, x.end);
        }
    }
    (t[i].start, t[i].end)
}

fn attrs(tag: &str) -> Vec<(String, String)> {
    let one = format!("{}/>", tag.trim_end_matches('>').trim_end_matches('/'));
    xml::parse(&one).map(|x| x.attrs).unwrap_or_default()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

fn write_tag(name: &str, attrs: &[(String, String)], empty: bool) -> String {
    let a: String = attrs.iter().map(|(k, v)| format!(" {k}=\"{}\"", escape(v))).collect();
    format!("<{name}{a}{}", if empty { "/>" } else { ">" })
}

fn set(attrs: &mut Vec<(String, String)>, k: &str, v: &str) {
    match attrs.iter_mut().find(|(n, _)| n == k) {
        Some(a) => a.1 = v.into(),
        None => attrs.push((k.into(), v.into())),
    }
}

/// `doc`에 있는 애플리케이션의 설명 파일. 애플리케이션의 `META-INF/context.xml`이 있으면 그 내용을 담는다.
/// 설명 파일을 따로 둔 애플리케이션에서는 톰캣이 그 파일을 읽지 않기 때문이다.
/// `mounts`는 `<Resources>` 안에 더할 것이다.
pub(super) fn context_xml(own: Option<&str>, doc: &str, mounts: &str) -> String {
    let own = own.unwrap_or("");
    let t = tags(own);
    let root = t.iter().position(|t| t.name == "Context" && !t.close);
    let mut a = root.map(|i| attrs(&own[t[i].start..t[i].end])).unwrap_or_default();
    // 주소는 설명 파일의 이름이 정한다.
    a.retain(|(k, _)| k != "docBase" && k != "path");
    a.insert(0, ("docBase".to_string(), doc.to_string()));
    let inner = root.filter(|i| !t[*i].empty).map(|i| {
        let end = t.iter().rfind(|x| x.close && x.name == "Context").map(|x| x.start).unwrap_or(own.len());
        &own[t[i].end..end.max(t[i].end)]
    });
    let mut inner = inner.unwrap_or("").to_string();
    if !mounts.is_empty() {
        // `<Resources>`는 하나만 둘 수 있다.
        let t = tags(&inner);
        match t.iter().find(|t| t.name == "Resources" && !t.close) {
            Some(r) if r.empty => {
                let tag = write_tag("Resources", &attrs(&inner[r.start..r.end]), false);
                inner.replace_range(r.start..r.end, &format!("{tag}\n{mounts}</Resources>"));
            }
            Some(r) => inner.insert_str(r.end, &format!("\n{mounts}")),
            None => inner.push_str(&format!("\n<Resources>\n{mounts}</Resources>\n")),
        }
    }
    if inner.is_empty() {
        write_tag("Context", &a, true)
    } else {
        format!("{}{inner}</Context>", write_tag("Context", &a, false))
    }
}

/// 이 주소에 올리는 설명 파일의 이름
pub(super) fn descriptor(path: &str) -> String {
    let name = path.trim_matches('/').replace('/', "#");
    format!("{}.xml", if name.is_empty() { "ROOT" } else { &name })
}

pub(super) struct Patched {
    pub xml: String,
    /// 실제로 쓰는 HTTP 포트. 변수로 적혀 있으면 모른다
    pub port: Option<u16>,
    /// 설명 파일을 두는 자리: `conf/<engine>/<host>`
    pub engine: String,
    pub host: String,
}

/// 포트를 바꾸고, 애플리케이션을 설명 파일로 올릴 수 있게 한다. 다른 톰캣과 부딪히는 종료 포트와 AJP는 끈다.
/// `paths`는 올릴 주소들이다. 같은 주소에 적혀 있는 것은 뺀다.
pub(super) fn patch(x: &str, port: Option<u16>, paths: &[String]) -> Option<Patched> {
    let t = tags(x);
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let mut http = None;
    let get = |a: &[(String, String)], k: &str| a.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let open = |i: &usize| !t[*i].close;
    let text = |i: usize| &x[t[i].start..t[i].end];
    let engine = (0..t.len()).filter(open).find(|i| t[*i].name == "Engine")?;
    let main = get(&attrs(text(engine)), "defaultHost");
    let hosts: Vec<usize> = (0..t.len()).filter(open).filter(|i| t[*i].name == "Host").collect();
    let host = *hosts.iter().find(|i| get(&attrs(text(**i)), "name") == main).or(hosts.first())?;
    for i in (0..t.len()).filter(open) {
        let mut a = attrs(text(i));
        match t[i].name.as_str() {
            "Server" => {
                set(&mut a, "port", "-1");
                edits.push((t[i].start, t[i].end, write_tag("Server", &a, false)));
            }
            "Engine" if i == engine => {
                // 설명 파일이 바뀌면 곧 알아차리게 한다.
                set(&mut a, "backgroundProcessorDelay", "2");
                edits.push((t[i].start, t[i].end, write_tag("Engine", &a, t[i].empty)));
            }
            "Host" if i == host => {
                set(&mut a, "autoDeploy", "true");
                set(&mut a, "deployOnStartup", "true");
                a.retain(|(k, _)| k != "xmlBase");
                edits.push((t[i].start, t[i].end, write_tag("Host", &a, t[i].empty)));
            }
            "Connector" => {
                let is = |k: &str, v: &str| get(&a, k).is_some_and(|x| x.eq_ignore_ascii_case(v));
                if get(&a, "protocol").is_some_and(|p| p.to_uppercase().contains("AJP")) {
                    let (from, to) = whole(&t, i);
                    edits.push((from, to, String::new()));
                } else if http.is_none() && !is("SSLEnabled", "true") && !is("scheme", "https") {
                    if let Some(p) = port {
                        set(&mut a, "port", &p.to_string());
                        edits.push((t[i].start, t[i].end, write_tag("Connector", &a, t[i].empty)));
                    }
                    http = Some(get(&a, "port").and_then(|p| p.parse().ok()));
                }
            }
            // Eclipse가 넣어 둔 것이나, 같은 주소에 올라가는 것
            "Context" => {
                let here = context(&get(&a, "path").unwrap_or_default());
                let eclipse = get(&a, "source").is_some_and(|s| s.starts_with("org.eclipse."));
                if eclipse || paths.contains(&here) {
                    let (from, to) = whole(&t, i);
                    edits.push((from, to, String::new()));
                }
            }
            _ => {}
        }
    }
    edits.sort_by_key(|e| e.0);
    let mut out = String::new();
    let mut at = 0;
    for (from, to, s) in edits {
        // 지우는 요소 안에 든 것은 이미 사라졌다.
        if from < at {
            continue;
        }
        out.push_str(&x[at..from]);
        out.push_str(&s);
        at = to;
    }
    out.push_str(&x[at..]);
    // 다른 인코딩으로 적혀 있었더라도 UTF-8로 쓴다.
    if let Some((_, rest)) = out.trim_start_matches('\u{feff}').split_once("?>").filter(|(d, _)| d.starts_with("<?xml"))
    {
        out = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>{rest}");
    }
    let named = |i: usize, usual: &str| get(&attrs(text(i)), "name").unwrap_or_else(|| usual.to_string());
    Some(Patched { xml: out, port: http.flatten(), engine: named(engine, "Catalina"), host: named(host, "localhost") })
}

// ── war로 묶지 않아도 되는지 ────────────────────────────────

/// 펼친 폴더와 jar를 그대로 붙이면 war와 내용이 달라지는 설정이 이 pom들에 있으면, 그 설정의 이름
pub(super) fn maven_needs_war(module: &Path, root: &Path) -> Option<&'static str> {
    const PACKS: [&str; 13] = [
        "webResources",
        "overlays",
        "packagingExcludes",
        "packagingIncludes",
        "warSourceExcludes",
        "warSourceIncludes",
        "warSourceDirectory",
        "filteringDeploymentDescriptors",
        "dependentWarExcludes",
        "<type>war</type>",
        "<type>zip</type>",
        "<scope>system</scope>",
        "<phase>prepare-package</phase>",
    ];
    module.ancestors().take_while(|d| d.starts_with(root)).find_map(|d| {
        let pom = read_small(&d.join("pom.xml"))?;
        let t: String = super::java::without_comments(&pom).split_whitespace().collect();
        PACKS.into_iter().find(|k| if k.starts_with('<') { t.contains(k) } else { t.contains(&format!("<{k}>")) })
    })
}

/// pom에 `optional`로 적은 것. war에는 들어가지 않는다.
pub(super) fn maven_optional(pom: &str) -> Vec<String> {
    let t = super::java::without_comments(pom);
    let one = |d: &str| {
        let d = d.split("</dependency>").next()?;
        let compact: String = d.split_whitespace().collect();
        let name = d.split_once("<artifactId>")?.1.split_once("</artifactId>")?.0.trim();
        (compact.contains("<optional>true</optional>") && !name.contains('$')).then(|| name.to_string())
    };
    t.split("<dependency>").skip(1).filter_map(one).collect()
}

/// Gradle의 war 작업에 내용을 바꾸는 설정이 있으면, 그 설정의 이름
pub(super) fn gradle_needs_war(module: &Path, root: &Path) -> Option<&'static str> {
    const PACKS: [&str; 14] = [
        "from",
        "into",
        "exclude",
        "include",
        "webInf",
        "metaInf",
        "rootSpec",
        "filesMatching",
        "eachFile",
        "expand",
        "filter",
        "rename",
        "doFirst",
        "doLast",
    ];
    let files = [module, root].into_iter().flat_map(|d| ["build.gradle", "build.gradle.kts"].map(|f| d.join(f)));
    files.filter_map(|f| read_small(&f)).find_map(|t| {
        let code: Vec<&str> = t.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
        let code = code.join("\n");
        if let Some(k) = ["webAppDirName", "webAppDirectory"].into_iter().find(|k| code.contains(k)) {
            return Some(k);
        }
        war_blocks(&code).iter().find_map(|b| {
            let words: Vec<&str> = b.split(|c: char| !c.is_alphanumeric() && c != '_').collect();
            PACKS.into_iter().find(|k| words.contains(k))
        })
    })
}

/// `war { … }`, `tasks.named<War>("war") { … }` 같은 것의 안쪽
fn war_blocks(code: &str) -> Vec<&str> {
    let mut out = vec![];
    for (open, _) in code.match_indices('{') {
        let head = code[..open].rsplit(['\n', ';', '}', '{']).next().unwrap_or("").trim();
        let is_war = head == "war"
            || head.ends_with(".war")
            || ["'war'", "\"war\"", "(War)", "<War>", "War)"].iter().any(|k| head.contains(k));
        if !is_war || head.contains("id(") || head.starts_with("plugins") {
            continue;
        }
        let mut depth = 0;
        let end = code[open..].char_indices().find(|(_, c)| {
            depth += i32::from(*c == '{') - i32::from(*c == '}');
            depth == 0
        });
        out.push(&code[open + 1..end.map_or(code.len(), |e| open + e.0)]);
    }
    out
}

/// 애플리케이션에 든 `META-INF/context.xml`
pub(super) fn own_context(a: &App, module: Option<&Path>) -> Option<String> {
    let mut dirs: Vec<PathBuf> = a.source.iter().chain(&a.ready).cloned().collect();
    if let Some(m) = module {
        dirs.extend(["src/main/webapp", "WebContent", "webapp", "web"].map(|d| m.join(d)));
    }
    dirs.iter().find_map(|d| read_small(&d.join("META-INF/context.xml")))
}

/// 설정을 복사한다. 설치 폴더에 따로 올려 둔 애플리케이션(`Catalina/localhost`)은 가져오지 않는다.
pub(super) fn copy_conf(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let (p, n) = (e.path(), e.file_name());
        if p.is_dir() {
            if n != "Catalina" {
                copy_conf(&p, &to.join(n))?;
            }
        } else if n == "logging.properties" {
            // 콘솔의 인코딩은 띄울 때 자바의 기본 인코딩으로 정한다. 여기에 따로 적혀 있으면 어긋난다.
            let t = std::fs::read(&p)?;
            let t = String::from_utf8_lossy(&t);
            let keep = |l: &&str| !l.trim_start().starts_with("java.util.logging.ConsoleHandler.encoding");
            std::fs::write(to.join(n), t.lines().filter(keep).collect::<Vec<_>>().join("\n"))?;
        } else {
            std::fs::write(to.join(n), std::fs::read(&p)?)?;
        }
    }
    Ok(())
}

pub(super) fn build_of(p: &Project, module: &str) -> Option<Build> {
    Build::of(&p.dir_of(module))
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version='1.0' encoding='EUC-KR'?>
<!-- <Connector port="1" /> -->
<Server port="8005" shutdown="SHUTDOWN">
  <Service name="Catalina">
    <Connector port="8080" protocol="HTTP/1.1" connectionTimeout="20000" redirectPort="8443" />
    <Connector port="8443" SSLEnabled="true"><SSLHostConfig/></Connector>
    <Connector protocol="AJP/1.3" port="8009"/>
    <Engine name="Catalina" defaultHost="localhost">
      <Host name="other" appBase="o"/>
      <Host name="localhost" appBase="webapps">
        <Valve className="V" pattern="%h &quot;%r&quot; > %s" />
        <Context docBase="shop" path="/old" source="org.eclipse.jst.jee.server:shop"><Resource name="a"/></Context>
        <Context docBase="/keep" path="/keep"/>
      </Host>
    </Engine>
  </Service>
</Server>
"#;

    #[test]
    fn puts_the_app_into_the_default_host() {
        let own = "<?xml version=\"1.0\"?>\n<!-- c -->\n<Context docBase=\"x\" antiResourceLocking=\"true\">\n  <Resource name=\"jdbc/shop\" password=\"a&amp;b\"/>\n</Context>\n";
        let c = context_xml(Some(own), "C:/a & b", "");
        assert_eq!(
            c,
            "<Context docBase=\"C:/a &amp; b\" antiResourceLocking=\"true\">\n  <Resource name=\"jdbc/shop\" password=\"a&amp;b\"/>\n</Context>"
        );
        let r = patch(XML, Some(9090), &["/shop".into(), "/old".into()]).unwrap();
        assert_eq!((r.port, r.engine.as_str(), r.host.as_str()), (Some(9090), "Catalina", "localhost"));
        let x = &r.xml;
        assert!(x.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- <Connector port=\"1\" /> -->"), "{x}");
        assert!(x.contains("<Server port=\"-1\" shutdown=\"SHUTDOWN\">"));
        assert!(x.contains("<Connector port=\"9090\" protocol=\"HTTP/1.1\""));
        assert!(x.contains("port=\"8443\" SSLEnabled") && !x.contains("AJP") && !x.contains("/old"), "{x}");
        assert!(x.contains("/keep") && x.contains("%h &quot;%r&quot; > %s"), "{x}");
        assert!(x.contains("appBase=\"webapps\" autoDeploy=\"true\" deployOnStartup=\"true\">"), "{x}");
        assert!(xml::parse(x).is_some());
        assert_eq!(patch(XML, None, &[]).unwrap().port, Some(8080));
        assert!(patch("<Server/>", None, &[]).is_none());
    }

    #[test]
    fn context_paths() {
        assert_eq!(["", "/", "shop", "/shop/", "/a/b"].map(context), ["", "", "/shop", "/shop", "/a/b"]);
        assert_eq!(["", "/shop", "/a/b"].map(descriptor), ["ROOT.xml", "shop.xml", "a#b.xml"]);
        assert_eq!(context_xml(None, "/x", ""), "<Context docBase=\"/x\"/>");
    }

    #[test]
    fn mounts_go_into_the_only_resources_element() {
        assert_eq!(
            context_xml(None, "/x", "<P/>\n"),
            "<Context docBase=\"/x\">\n<Resources>\n<P/>\n</Resources>\n</Context>"
        );
        for own in [
            r#"<Context><Resources cachingAllowed="false"/></Context>"#,
            r#"<Context><Resources cachingAllowed="false"></Resources></Context>"#,
        ] {
            let c = context_xml(Some(own), "/x", "<P/>\n");
            assert!(c.contains("<Resources cachingAllowed=\"false\">\n<P/>\n</Resources>"), "{c}");
            assert_eq!(c.matches("<Resources").count(), 1);
        }
    }

    #[test]
    fn knows_when_a_war_must_be_built() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("web");
        std::fs::create_dir_all(&m).unwrap();
        let gradle = |t: &str| {
            std::fs::write(m.join("build.gradle"), t).unwrap();
            gradle_needs_war(&m, d.path())
        };
        assert_eq!(gradle("plugins { id 'war' }\nwar { archiveFileName = 'a.war' }\njar { from 'x' }"), None);
        assert_eq!(gradle("war {\n  from('dist') { into 'static' }\n}"), Some("from"));
        assert_eq!(gradle("tasks.named<War>(\"war\") {\n  exclude(\"**/*.map\")\n}"), Some("exclude"));
        assert_eq!(gradle("// war { from 'x' }\nproject.webAppDirName = 'web'"), Some("webAppDirName"));
        std::fs::write(m.join("pom.xml"), "<project><!-- <overlays> --></project>").unwrap();
        assert_eq!(maven_needs_war(&m, d.path()), None);
        std::fs::write(d.path().join("pom.xml"), "<project><webResources><resource/></webResources></project>")
            .unwrap();
        assert_eq!(maven_needs_war(&m, d.path()), Some("webResources"));
        let pom = "<dependencies><dependency><artifactId>lombok</artifactId><optional>true</optional></dependency><dependency><artifactId>a</artifactId></dependency></dependencies>";
        assert_eq!(maven_optional(pom), ["lombok"]);
    }

    #[test]
    fn pasted_environment_variables() {
        let pairs = |v: &[(&str, &str)]| v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        assert_eq!(pasted_env("A=1;B=two words;"), pairs(&[("A", "1"), ("B", "two words")]));
        assert_eq!(pasted_env("# local\r\nexport A=1\r\nB=\"x;y\"\r\n\r\n"), pairs(&[("A", "1"), ("B", "x;y")]));
        assert_eq!(pasted_env(r"PATH=C:\a;C:\b"), pairs(&[("PATH", r"C:\a;C:\b")]));
        assert_eq!(pasted_env("just a sentence"), vec![]);
    }

    #[test]
    fn old_one_line_settings_are_still_read() {
        let old = Saved { env: Some("A=1;B=2".into()), ..Default::default() };
        assert_eq!(old.variables(), [("A".to_string(), "1".to_string()), ("B".into(), "2".into())]);
    }

    #[test]
    fn environment_variables_in_one_line() {
        let want = [("A".to_string(), "1".to_string()), ("B".to_string(), "x;y=z".to_string())];
        assert_eq!(env_pairs(r"A=1; B=x\;y=z;;broken"), want);
    }

    #[test]
    fn options_survive_the_input_box() {
        let v = ["-Da=b c", "-Xmx1g", "-Dq=\"x\"", "", "-Dp=C:\\a\\b"].map(String::from);
        assert_eq!(super::super::split_args(&join_args(&v), false), v);
    }

    #[test]
    fn finds_war_builds() {
        assert!(maven_war("<project><packaging> war </packaging></project>"));
        assert!(!maven_war("<project><!-- <packaging>war</packaging> --></project>"));
        for t in ["plugins {\n  id 'war'\n}", "apply plugin: \"war\"", "plugins {\n  war\n}", "plugins { id(\"war\") }"]
        {
            assert!(gradle_war(t), "{t}");
        }
        assert!(!gradle_war("// id 'war'\nplugins { id 'java' }"));
        let pom = "<project><parent><artifactId>p</artifactId></parent><artifactId>web</artifactId></project>";
        assert_eq!(artifact(pom).as_deref(), Some("web"));
    }

    #[test]
    fn reads_servers_registered_in_ides() {
        let x = xml::parse(
            r#"<application><component name="AppserversManager"><ServerDK NAME="Tomcat 9"><option name="SOURCE_INTEGRATION_NAME" value="Tomcat Server" /><DATA><option name="CATALINA_HOME" value="D:/tomcat 9" /><option name="CATALINA_BASE" value="" /></DATA></ServerDK></component></application>"#,
        );
        assert_eq!(intellij_servers(&x.unwrap()), [("Tomcat 9".to_string(), PathBuf::from("D:/tomcat 9"), None)]);
        let d = tempfile::tempdir().unwrap();
        let f =
            d.path().join(".metadata/.plugins/org.eclipse.core.runtime/.settings/org.eclipse.wst.server.core.prefs");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "runtimes=<?xml version\\=\"1.0\" encoding\\=\"UTF-8\"?>\\r\\n<runtimes>\\r\\n  <runtime id\\=\"Apache Tomcat v8.0\" location\\=\"D\\:/apache-tomcat-8.0.37\" name\\=\"x\"/>\\r\\n</runtimes>\\r\\n\n").unwrap();
        let want = ("Apache Tomcat v8.0".to_string(), PathBuf::from("D:/apache-tomcat-8.0.37"));
        assert_eq!(eclipse_runtimes(d.path()), [want]);
    }
}
