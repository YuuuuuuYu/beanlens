//! IntelliJ 실행 구성. 공유한 파일과 개인 파일(`workspace.xml`)을 모두 읽는다.

use super::xml::{self, El};
use super::{MainClass, Origin, RunConfig, RunKind, RunNote, TestSelect, files_in, read_small, server, split_args};
use crate::keymap;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 경로 변수만 푼 글
pub fn plain(s: &str, root: &Path) -> String {
    Vars { root, macros: &BTreeMap::new(), notes: vec![] }.expand(s)
}

/// 사용자가 IntelliJ에 직접 등록한 경로 변수(설정 → 경로 변수)
fn macros() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for d in keymap::intellij_dirs() {
        let x = read_small(&d.join("options/path.macros.xml")).as_deref().and_then(xml::parse);
        for m in x.iter().flat_map(|x| found(x, "macro")) {
            if let (Some(k), Some(v)) = (m.attr("name"), m.attr("value")) {
                // 최근에 쓴 IntelliJ의 것이 먼저다.
                out.entry(k.to_string()).or_insert_with(|| v.to_string());
            }
        }
    }
    out
}

/// 구성과, IDE에서 골라 둔 구성의 (종류, 이름)
pub fn read(root: &Path) -> (Vec<RunConfig>, Option<(String, String)>) {
    let macros = macros();
    let config = |c: &El| config(c, root, &macros);
    let mut out: Vec<RunConfig> = vec![];
    let mut files = files_in(&root.join(".idea/runConfigurations"), ".xml");
    files.extend(files_in(&root.join(".run"), ".run.xml"));
    for f in files {
        if let Some(c) = read_small(&f).as_deref().and_then(xml::parse) {
            out.extend(c.all("configuration").filter_map(config));
        }
    }
    let mut selected = None;
    if let Some(w) = read_small(&root.join(".idea/workspace.xml")).as_deref().and_then(xml::parse) {
        for m in w.all("component").filter(|c| c.attr("name") == Some("RunManager")) {
            selected = m.attr("selected").and_then(|s| s.split_once('.')).map(|(k, n)| (k.into(), n.into()));
            for c in m.all("configuration").filter_map(config) {
                // 공유한 구성이 개인 파일에도 남아 있을 수 있다.
                if !out.iter().any(|o| o.name == c.name && same_kind(&o.kind, &c.kind)) {
                    out.push(c);
                }
            }
        }
    }
    (out, selected)
}

fn same_kind(a: &RunKind, b: &RunKind) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

struct Vars<'a> {
    root: &'a Path,
    macros: &'a BTreeMap<String, String>,
    notes: Vec<RunNote>,
}

impl Vars<'_> {
    /// `$PROJECT_DIR$` 같은 경로 변수를 푼다. 모르는 것은 그대로 두고 알린다.
    fn expand(&mut self, s: &str) -> String {
        let root = self.root.to_string_lossy();
        let mut out = String::new();
        let mut rest = s;
        while let Some(a) = rest.find('$') {
            let Some(len) = rest[a + 1..].find('$') else { break };
            let name = &rest[a + 1..a + 1 + len];
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                out.push_str(&rest[..a + 1]);
                rest = &rest[a + 1..];
                continue;
            }
            out.push_str(&rest[..a]);
            match name {
                "PROJECT_DIR" | "ProjectFileDir" => out.push_str(&root),
                "USER_HOME" => out.push_str(&home()),
                // 모듈 폴더는 실행할 때 정해진다.
                "MODULE_DIR" | "MODULE_WORKING_DIR" | "ModuleFileDir" | "ContentRoot" => out.push_str(MODULE),
                _ => match self.macros.get(name) {
                    Some(v) => out.push_str(v),
                    None if name == "MAVEN_REPOSITORY" => {
                        out.push_str(&Path::new(&home()).join(".m2/repository").to_string_lossy())
                    }
                    None => {
                        self.notes.push(RunNote::UnknownVariable(name.to_string()));
                        out.push_str(&format!("${name}$"));
                    }
                },
            }
            rest = &rest[a + len + 2..];
        }
        out.push_str(rest);
        out.replace("%MODULE_WORKING_DIR%", MODULE)
    }

    /// 작업 폴더. 예전 IntelliJ는 앞에 `file://`을 붙였고, 상대 경로는 프로젝트 폴더에서 센다.
    fn folder(&mut self, s: &str) -> Option<PathBuf> {
        let s = self.expand(s.trim());
        let s = s.strip_prefix("file://").unwrap_or(&s);
        // `file:///C:/work`
        let s = s.strip_prefix('/').filter(|d| d.as_bytes().get(1) == Some(&b':')).unwrap_or(s);
        (!s.is_empty()).then(|| if s.starts_with(MODULE) { s.into() } else { self.root.join(s) })
    }

    /// 환경 변수처럼 아무 글이나 올 수 있는 값. 비밀번호에 든 `$`를 변수로 잘못 알려 화면에 적지 않는다.
    fn value(&mut self, s: &str) -> String {
        let n = self.notes.len();
        let v = self.expand(s);
        self.notes.truncate(n);
        v
    }

    fn values(&mut self, v: Vec<(String, String)>) -> Vec<(String, String)> {
        v.into_iter().map(|(k, x)| (k, self.value(&x))).collect()
    }

    fn args(&mut self, s: Option<&str>) -> Vec<String> {
        split_args(&self.expand(s.unwrap_or("")), false)
    }
}

/// 실행할 때 모듈 폴더로 바꿀 자리
pub const MODULE: &str = "\u{1}module\u{1}";

pub fn home() -> String {
    ["HOME", "USERPROFILE"].iter().find_map(|k| std::env::var(k).ok()).unwrap_or_default()
}

/// 환경 변수를 적어 둔 파일(`.env`). IntelliJ의 것과 EnvFile 플러그인의 것을 모두 읽는다.
fn env_files(c: &El, v: &mut Vars) -> Vec<(String, String)> {
    let mut paths = vec![];
    if let Some(o) = c.option_el("envFilePaths") {
        paths.extend(found(o, "option").iter().filter_map(|x| x.attr("value")).map(str::to_string));
    }
    for name in ["EXTENSION", "extension"] {
        for e in c.all(name).filter(|e| [e.attr("ID"), e.attr("name")].contains(&Some("net.ashald.envfile"))) {
            let on = e.option("IS_ENABLED") == Some("true");
            for x in found(e, "ENTRY").iter().filter(|x| on && x.attr("IS_ENABLED") != Some("false")) {
                if x.attr("PARSER") == Some("env") {
                    paths.extend(x.attr("PATH").map(str::to_string));
                } else if x.attr("PARSER") != Some("runconfig") {
                    v.notes.push(RunNote::NotApplied(format!("EnvFile {}", x.attr("PATH").unwrap_or(""))));
                }
            }
        }
    }
    let mut out = vec![];
    for p in paths.iter().filter(|p| !p.trim().is_empty()) {
        let Some(f) = v.folder(p) else { continue };
        match read_small(&f) {
            Some(t) => out.extend(dotenv(&t)),
            None => v.notes.push(RunNote::NotApplied(f.display().to_string())),
        }
    }
    out
}

pub(super) fn dotenv(t: &str) -> Vec<(String, String)> {
    let line = |l: &str| {
        let l = l.trim();
        let (k, x) = l.strip_prefix("export ").unwrap_or(l).split_once('=').filter(|_| !l.starts_with('#'))?;
        let x = x.trim();
        let quoted = ['"', '\''].iter().find_map(|q| x.strip_prefix(*q)?.split_once(*q));
        let x = quoted.map(|q| q.0).unwrap_or_else(|| x.split(" #").next().unwrap_or("").trim_end());
        Some((k.trim().to_string(), x.to_string()))
    };
    t.trim_start_matches('\u{feff}').lines().filter_map(line).filter(|(k, _)| !k.is_empty()).collect()
}

/// 실행하기 전에 하라고 적어 둔 일 가운데 옮기지 못하는 것. 빌드는 늘 하므로 뺀다.
fn before(c: &El, server: bool, notes: &mut Vec<RunNote>) {
    for o in c.all("method").flat_map(|m| m.all("option")).filter(|o| o.attr("enabled") == Some("true")) {
        let n = o.attr("name").unwrap_or("");
        // 톰캣 구성에서는 Gradle 작업과 Maven 골을 빌드 전에 한다.
        let ours = server && matches!(n, "Gradle.BeforeRunTask" | "Maven.BeforeRunTask");
        if !ours && !matches!(n, "Make" | "MakeProject" | "BuildArtifacts" | "") {
            let what = ["tasks", "goal", "run_configuration_name", "actionId"].iter().find_map(|k| o.attr(k));
            notes.push(RunNote::BeforeLaunch(what.unwrap_or(n).trim().to_string()));
        }
    }
}

fn config(c: &El, root: &Path, macros: &BTreeMap<String, String>) -> Option<RunConfig> {
    // 새 구성을 만들 때 쓰는 틀은 실행 대상이 아니다.
    if c.attr("default") == Some("true") {
        return None;
    }
    let ty = c.attr("type")?;
    let mut v = Vars { root, macros, notes: vec![] };
    // 파일에 적힌 것보다 구성에 직접 적은 것이 앞선다.
    let mut env = env_files(c, &mut v);
    for e in c.all("envs").flat_map(|e| e.all("env")) {
        let Some(k) = e.attr("name") else { continue };
        env.retain(|(n, _)| n != k);
        env.push((k.to_string(), v.value(e.attr("value").unwrap_or(""))));
    }
    let server = ty.ends_with(".TomcatRunConfigurationFactory") || ty == "com.poratu.idea.plugins.tomcat";
    before(c, server, &mut v.notes);
    let mut cwd = c.option("WORKING_DIRECTORY").and_then(|d| v.folder(d));
    let kind = match ty {
        "SpringBootApplicationConfigurationType"
        | "Application"
        | "JetRunConfigurationType"
        | "KotlinRunConfigurationType" => {
            let boot = ty.starts_with("SpringBoot");
            let class = c.option("SPRING_BOOT_MAIN_CLASS").or_else(|| c.option("MAIN_CLASS_NAME"))?;
            let mut m = MainClass { class: class.to_string(), boot, ..Default::default() };
            if let Some(p) = c.option("ACTIVE_PROFILES") {
                m.vm.push(format!("-Dspring.profiles.active={}", v.expand(p)));
            }
            for x in c.all("additionalParameters").flat_map(|a| &a.children) {
                if let (Some(k), true) = (x.option("name"), x.option("enabled") != Some("false")) {
                    m.vm.push(format!("-D{k}={}", v.value(x.option("value").unwrap_or(""))));
                }
            }
            if c.option("DEBUG_MODE") == Some("true") {
                m.vm.push("-Ddebug".into());
            }
            if c.option("HIDE_BANNER") == Some("true") {
                m.vm.push("-Dspring.main.banner-mode=OFF".into());
            }
            m.vm.extend(v.args(c.option("VM_PARAMETERS")));
            m.args = v.args(c.option("PROGRAM_PARAMETERS"));
            if c.option("ALTERNATIVE_JRE_PATH_ENABLED") == Some("true")
                && let Some(j) = c.option("ALTERNATIVE_JRE_PATH")
            {
                let p = PathBuf::from(v.expand(j));
                if p.is_absolute() {
                    m.java_home = Some(p);
                } else {
                    v.notes.push(RunNote::NamedJdk(j.to_string()));
                }
            }
            // IntelliJ는 작업 폴더를 비워 두면 프로젝트 폴더에서 실행한다.
            cwd = cwd.or_else(|| Some(root.to_path_buf()));
            RunKind::Main(m)
        }
        "JUnit" => {
            let class = c.option("MAIN_CLASS_NAME").unwrap_or("").to_string();
            let package = c.option("PACKAGE_NAME").unwrap_or("").to_string();
            let select = match c.option("TEST_OBJECT").unwrap_or("class") {
                "method" => {
                    let m = c.option("METHOD_NAME").unwrap_or("");
                    TestSelect::Method { class, method: m.split('(').next().unwrap_or(m).to_string() }
                }
                "pattern" => TestSelect::Class(
                    found(c, "pattern").iter().filter_map(|p| p.attr("testClass")).map(str::to_string).collect(),
                ),
                "package" | "directory" => TestSelect::Package(package),
                _ => TestSelect::Class(vec![class]),
            };
            RunKind::Test { select, vm: v.args(c.option("VM_PARAMETERS")) }
        }
        "GradleRunConfiguration" => {
            let s = c.all("ExternalSystemSettings").next()?;
            let mut tasks: Vec<String> = s.list("taskNames").iter().map(|t| v.expand(t)).collect();
            tasks.extend(v.args(s.option("scriptParameters")));
            build_tool_vm(v.args(s.option("vmOptions")), &mut tasks, &mut v.notes);
            env.extend(v.values(s.map("env")));
            cwd = s.option("externalProjectPath").and_then(|d| v.folder(d));
            RunKind::Gradle { tasks }
        }
        "MavenRunConfiguration" => {
            let p = found(c, "MavenRunnerParameters");
            let p = p.first()?;
            let mut goals: Vec<String> = p.list("goals").iter().map(|g| v.expand(g)).collect();
            if let Some(o) = p.option("cmdOptions") {
                goals.extend(v.args(Some(o)));
            }
            let profiles: Vec<String> = p
                .map("profilesMap")
                .into_iter()
                .map(|(k, on)| if on == "false" { format!("!{k}") } else { k })
                .chain(p.list("profiles"))
                .collect();
            if !profiles.is_empty() {
                goals.push(format!("-P{}", profiles.join(",")));
            }
            if let Some(f) = p.option("pomFileName").filter(|f| *f != "pom.xml") {
                goals.extend(["-f".into(), v.expand(f)]);
            }
            for r in found(c, "MavenRunnerSettings") {
                goals.extend(v.values(r.map("mavenProperties")).into_iter().map(|(k, x)| format!("-D{k}={x}")));
                if r.option("skipTests") == Some("true") {
                    goals.push("-DskipTests".into());
                }
                build_tool_vm(v.args(r.option("vmOptions")), &mut goals, &mut v.notes);
                env.extend(v.values(r.map("environmentProperties")));
            }
            cwd = p.option("workingDirPath").and_then(|d| v.folder(d));
            RunKind::Maven { goals }
        }
        "Remote" if c.option("SERVER_MODE") != Some("true") && c.option("USE_SOCKET_TRANSPORT") != Some("false") => {
            RunKind::Attach {
                host: c.option("HOST").unwrap_or("localhost").to_string(),
                port: c.option("PORT").and_then(|p| p.parse().ok()).unwrap_or(5005),
            }
        }
        // 원격 서버에 배포하는 구성은 여기서 실행할 것이 아니다.
        _ if ty.ends_with(".TomcatRunConfigurationFactory") && c.attr("factoryName") != Some("Remote") => {
            RunKind::Server(tomcat(c, &mut v, &mut env))
        }
        "com.poratu.idea.plugins.tomcat" => RunKind::Server(smart_tomcat(c, &mut v, &mut env)),
        other => RunKind::Unsupported(kind_name(c.attr("factoryName").unwrap_or(""), other)),
    };
    Some(RunConfig {
        name: c.attr("name").unwrap_or("").to_string(),
        origin: Origin::IntelliJ,
        kind,
        env,
        cwd,
        notes: v.notes,
    })
}

/// IntelliJ의 Tomcat 구성
fn tomcat(c: &El, v: &mut Vars, env: &mut Vec<(String, String)>) -> server::Server {
    let mut s = server::Server {
        named: c.attr("APPLICATION_SERVER_NAME").map(|n| n.trim().to_string()),
        vm: v.args(c.option("COMMON_VM_ARGUMENTS")),
        port: c.all("server-settings").find_map(|s| s.option("HTTP_PORT")).and_then(|p| p.trim().parse().ok()),
        ..Default::default()
    };
    for d in c.all("deployment").flat_map(|d| &d.children) {
        let at = found(d, "option");
        let path = at.iter().find(|o| matches!(o.attr("name"), Some("CONTEXT_PATH" | "contextRoot")));
        let path = server::context(path.and_then(|o| o.attr("value")).unwrap_or(""));
        match (d.name.as_str(), d.attr("name"), d.attr("path")) {
            ("artifact", Some(n), _) => {
                // `web:war`, `Gradle : shop : web.war`는 묶은 것이고 `exploded`가 붙으면 펼친 것이다.
                let packed = !n.contains("exploded") && [":war", ".war"].iter().any(|e| n.trim().ends_with(e));
                s.apps.push(server::App { name: n.into(), path, packed, ..Default::default() })
            }
            ("file", _, Some(f)) => {
                let ready = v.folder(f);
                s.apps.push(server::App {
                    name: f.into(),
                    path,
                    ready,
                    packed: f.ends_with(".war"),
                    ..Default::default()
                });
            }
            _ => {}
        }
    }
    if c.attr("ALTERNATIVE_JRE_ENABLED") == Some("true")
        && let Some(j) = c.attr("ALTERNATIVE_JRE_PATH")
    {
        let p = PathBuf::from(v.expand(j));
        if p.is_absolute() {
            s.java_home = Some(p);
        } else {
            v.notes.push(RunNote::NamedJdk(j.to_string()));
        }
    }
    s.browse = c.option("OPEN_IN_BROWSER") == Some("true");
    s.url = c.option("OPEN_IN_BROWSER_URL").map(|u| v.expand(u.trim())).filter(|u| !u.is_empty());
    s.tasks = before_tasks(c, v);
    s.update = c.option("UPDATING_POLICY").and_then(server::Update::named);
    let on = |k: &str| c.option(k) == Some("true");
    s.leave = match () {
        _ if on("UPDATE_CLASSES_ON_FRAME_DEACTIVATION") => Some(server::Update::Classes),
        _ if on("UPDATE_ON_FRAME_DEACTIVATION") => Some(server::Update::Resources),
        _ => None,
    };
    // 시작 방식은 실행, 디버그, 커버리지마다 따로 적힌다.
    if let Some(w) = c.all("ConfigurationWrapper").find(|w| w.attr("RunnerId") == Some("Run")) {
        for (k, x) in v.values(wrapper_env(w)) {
            env.retain(|(n, _)| *n != k);
            env.push((k, x));
        }
        if let Some(up) = w.all("STARTUP").next().filter(|u| u.option("USE_DEFAULT") == Some("false")) {
            v.notes.extend(up.option("SCRIPT").map(|s| RunNote::NotApplied(s.to_string())));
        }
    }
    s
}

/// 실행 전에 하도록 적은 Gradle 작업과 Maven 골
fn before_tasks(c: &El, v: &mut Vars) -> Vec<String> {
    let on = c.all("method").flat_map(|m| m.all("option")).filter(|o| o.attr("enabled") == Some("true"));
    on.filter_map(|o| match o.attr("name")? {
        "Gradle.BeforeRunTask" => o.attr("tasks"),
        "Maven.BeforeRunTask" => o.attr("goal"),
        _ => None,
    })
    .flat_map(|t| v.args(Some(t)))
    .collect()
}

/// 시작 탭에 적은 환경 변수. 버전마다 적는 모양이 달라 이름과 값이 짝지어 있으면 받아들인다.
fn wrapper_env(w: &El) -> Vec<(String, String)> {
    let mut out = vec![];
    for e in w.children.iter().filter(|e| !matches!(e.name.as_str(), "STARTUP" | "SHUTDOWN")) {
        let attr = |ks: [&str; 3]| ks.iter().find_map(|k| e.attr(k));
        let by_attr = attr(["name", "NAME", "key"]).zip(attr(["value", "VALUE", "val"]));
        let by_option = e.option("NAME").zip(e.option("VALUE"));
        match by_option.or(by_attr.filter(|_| e.name != "option")) {
            Some((k, x)) => out.push((k.to_string(), x.to_string())),
            None => out.extend(wrapper_env(e)),
        }
    }
    out
}

/// 무료 플러그인 Smart Tomcat의 구성
fn smart_tomcat(c: &El, v: &mut Vars, env: &mut Vec<(String, String)>) -> server::Server {
    let info = found(c, "TomcatInfo");
    let info = info.first();
    let number = |k: &str| c.option(k).and_then(|p| p.parse().ok());
    env.extend(v.values(c.map("envOptions")));
    server::Server {
        named: info.and_then(|i| i.option("name")).map(str::to_string),
        home: info.and_then(|i| i.option("path")).and_then(|p| v.folder(p)),
        vm: v.args(c.option("vmOptions")),
        tasks: before_tasks(c, v),
        port: number("port"),
        apps: vec![server::App {
            name: c.all("module").find_map(|m| m.attr("name")).unwrap_or("").to_string(),
            path: server::context(c.option("contextPath").unwrap_or("")),
            source: c.option("docBase").and_then(|d| v.folder(d)),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn found<'a>(c: &'a El, name: &str) -> Vec<&'a El> {
    let mut v = vec![];
    c.find(name, &mut v);
    v
}

/// 빌드 도구 자신의 VM 옵션 가운데 `-D`만 인자로 옮길 수 있다.
fn build_tool_vm(vm: Vec<String>, to: &mut Vec<String>, notes: &mut Vec<RunNote>) {
    let (d, rest): (Vec<_>, Vec<_>) = vm.into_iter().partition(|a| a.starts_with("-D"));
    to.extend(d);
    if !rest.is_empty() {
        notes.push(RunNote::BuildToolVmOptions);
    }
}

/// `#com.intellij.j2ee.web.tomcat.TomcatRunConfigurationFactory` → `Tomcat`
fn kind_name(factory: &str, ty: &str) -> String {
    let n = ty.rsplit('.').next().unwrap_or(ty);
    let n = ["RunConfigurationFactory", "ConfigurationFactory", "RunConfigurationType", "ConfigurationType"]
        .iter()
        .find_map(|s| n.strip_suffix(s))
        .unwrap_or(n);
    if n.is_empty() { factory.to_string() } else { n.to_string() }
}
