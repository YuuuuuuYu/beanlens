//! Eclipse 실행 구성(`*.launch`). 프로젝트에 공유한 파일과 작업 공간에 있는 개인 파일을 읽는다.

use super::xml::{self, El};
use super::{
    MainClass, Origin, RunConfig, RunKind, RunNote, TestSelect, files_in, java, read_small, server, split_args,
    workspace,
};
use crate::project::Project;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const LAUNCHING: &str = "org.eclipse.jdt.launching.";
const TOMCAT_LAUNCH: &str = "org.eclipse.jst.server.tomcat.core.launchConfigurationType";

pub fn read(p: &Project) -> Vec<RunConfig> {
    let dirs = project_dirs(p);
    let ws = Workspace {
        dir: workspace::of_projects(&dirs, &p.root),
        projects: dirs
            .iter()
            .filter_map(|d| {
                let x = xml::parse(&read_small(&d.join(".project"))?)?;
                Some((name_of(&x, &d.join(".project"))?, d.clone()))
            })
            .collect(),
    };
    let mut out: Vec<RunConfig> = vec![];
    // 서버의 실행 구성. 무엇을 올리는지는 따로 적혀 있어 나중에 합친다.
    let mut launches: Vec<(El, String, bool)> = vec![];
    let mut add = |f: PathBuf, shared: bool| {
        let Some(x) = read_small(&f).as_deref().and_then(xml::parse) else { return };
        if x.attr("type") == Some(TOMCAT_LAUNCH) {
            let name = f.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return launches.push((x, name, shared));
        }
        let name = f.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(c) = config(&x, &name, &ws, shared)
            && !out.iter().any(|o| o.name == c.name)
        {
            out.push(c);
        }
    };
    for d in &dirs {
        files_in(d, ".launch").into_iter().for_each(|f| add(f, true));
        // 실행 구성만 따로 모아 두는 폴더
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if (n.contains("launch") || n.contains("eclipse")) && e.file_type().is_ok_and(|t| t.is_dir()) {
                files_in(&e.path(), ".launch").into_iter().for_each(|f| add(f, true));
            }
        }
    }
    if let Some(w) = &ws.dir {
        files_in(&w.join(".metadata/.plugins/org.eclipse.debug.core/.launches"), ".launch")
            .into_iter()
            .for_each(|f| add(f, false));
    }
    out.extend(servers(&ws, &launches));
    out
}

/// 서버 보기에 등록된 톰캣 가운데 이 프로젝트가 올라가 있는 것
fn servers(ws: &Workspace, launches: &[(El, String, bool)]) -> Vec<RunConfig> {
    let mut out = vec![];
    let list = ws.dir.as_ref().map(|d| d.join(".metadata/.plugins/org.eclipse.wst.server.core/servers.xml"));
    let list = list.and_then(|f| xml::parse(&read_small(&f)?));
    let homes = ws.dir.as_deref().map(server::eclipse_runtimes).unwrap_or_default();
    let build = |id: &str, runtime: Option<&str>, conf: Option<PathBuf>, projects: &[String]| {
        let mut notes = vec![];
        let launch = launches.iter().find(|(x, n, _)| value(x, "server-id").unwrap_or(n) == id).map(|l| &l.0);
        let vm = launch.and_then(|x| value(x, &format!("{LAUNCHING}VM_ARGUMENTS"))).unwrap_or("");
        let vm = split_args(&ws.expand(vm, None, &mut notes), !cfg!(windows));
        let given = |k: &str| vm.iter().find_map(|a| a.strip_prefix(k)).map(PathBuf::from);
        let home = homes.iter().find(|(n, _)| Some(n.as_str()) == runtime).map(|(_, h)| h.clone());
        let home = home.or_else(|| given("-Dcatalina.home="));
        // Eclipse가 스스로 넣는 것들. 폴더는 여기서 새로 정한다.
        const OWN: [&str; 5] =
            ["-Dcatalina.home=", "-Dcatalina.base=", "-Dwtp.deploy=", "-Djava.endorsed.dirs=", "-Dwtp.configured"];
        let vm = vm.iter().filter(|a| !OWN.iter().any(|o| a.starts_with(o))).cloned().collect();
        let java = launch.and_then(|x| java::container(value(x, &format!("{LAUNCHING}JRE_CONTAINER"))?).flatten());
        notes.extend(java.map(RunNote::NamedJdk));
        let mut env = launch.map(|x| map(x, "org.eclipse.debug.core.environmentVariables")).unwrap_or_default();
        env.iter_mut().for_each(|(_, v)| *v = ws.value(v, None));
        let xml = conf.as_ref().and_then(|c| read_small(&c.join("server.xml"))).as_deref().and_then(xml::parse);
        let apps = projects.iter().map(|n| app(ws, n, xml.as_ref())).collect();
        RunConfig {
            name: id.to_string(),
            origin: Origin::Eclipse,
            kind: RunKind::Server(server::Server {
                named: Some(runtime.unwrap_or(id).to_string()),
                home,
                conf: conf.filter(|c| c.join("server.xml").is_file()),
                vm,
                apps,
                ..Default::default()
            }),
            env,
            cwd: None,
            notes,
        }
    };
    for s in list.iter().flat_map(|x| x.all("server")) {
        let Some(id) = s.attr("id").filter(|_| s.attr("server-type").is_some_and(|t| t.contains("tomcat"))) else {
            continue;
        };
        // `<list key="modules" value0="shop::org.eclipse.jst.jee.server:shop::jst.web::3.1"/>`
        let modules = s.all("list").filter(|l| l.attr("key") == Some("modules")).flat_map(|l| &l.attrs);
        let mine: Vec<String> = modules
            .filter(|(k, _)| k.starts_with("value"))
            .filter_map(|(_, v)| v.split("::").next())
            .filter(|n| ws.project(n).is_some())
            .map(str::to_string)
            .collect();
        if !mine.is_empty() {
            out.push(build(id, s.attr("runtime-id"), s.attr("configuration-id").and_then(|c| ws.path(c)), &mine));
        }
    }
    // 작업 공간을 찾지 못했어도 프로젝트에 공유한 구성은 쓸 수 있다.
    for (x, name, _) in launches.iter().filter(|l| l.2) {
        let id = value(x, "server-id").unwrap_or(name);
        if !out.iter().any(|c| c.name == id) {
            out.push(build(id, None, None, &[]));
        }
    }
    out
}

/// 주소는 서버의 `server.xml`에 있고, 아직 올린 적이 없으면 프로젝트의 설정에 있다.
fn app(ws: &Workspace, name: &str, server_xml: Option<&El>) -> server::App {
    let dir = ws.project(name).cloned();
    let mut all = vec![];
    server_xml.into_iter().for_each(|x| x.find("Context", &mut all));
    let deployed = all.iter().find(|c| {
        c.attr("docBase") == Some(name) || c.attr("source").is_some_and(|s| s.rsplit(':').next() == Some(name))
    });
    let own = || {
        let x = xml::parse(&read_small(&dir.as_ref()?.join(".settings/org.eclipse.wst.common.component"))?)?;
        let mut v = vec![];
        x.find("property", &mut v);
        v.iter().find(|p| p.attr("name") == Some("context-root"))?.attr("value").map(str::to_string)
    };
    let path = deployed.and_then(|c| c.attr("path")).map(str::to_string).or_else(own);
    server::App {
        name: name.to_string(),
        path: server::context(path.as_deref().unwrap_or(name)),
        source: dir,
        ..Default::default()
    }
}

pub fn project_dirs(p: &Project) -> BTreeSet<PathBuf> {
    let mut dirs = BTreeSet::from([p.root.clone()]);
    for m in p.modules() {
        let mut d = p.root.join(m);
        while d != p.root && d.starts_with(&p.root) {
            dirs.insert(d.clone());
            d.pop();
        }
    }
    dirs
}

/// `.project`의 `<name>`은 글자라서 나무에 남지 않는다. 다시 찾아 읽는다.
fn name_of(x: &El, file: &Path) -> Option<String> {
    x.all("name").next()?;
    let s = read_small(file)?;
    let a = s.find("<name>")? + 6;
    Some(s[a..].split("</name>").next()?.trim().to_string())
}

struct Workspace {
    dir: Option<PathBuf>,
    /// Eclipse 프로젝트 이름과 폴더
    projects: Vec<(String, PathBuf)>,
}

impl Workspace {
    fn project(&self, name: &str) -> Option<&PathBuf> {
        self.projects.iter().find(|(n, _)| n == name).map(|(_, d)| d)
    }

    /// `/프로젝트/하위/경로`
    fn path(&self, p: &str) -> Option<PathBuf> {
        let p = p.trim_start_matches('/');
        let (name, rest) = p.split_once('/').unwrap_or((p, ""));
        let d = match self.project(name) {
            Some(d) => d.clone(),
            None => self.dir.as_ref()?.join(name),
        };
        Some(if rest.is_empty() { d } else { d.join(rest) })
    }

    /// 비밀번호일 수도 있는 값. 모르는 변수가 있어도 화면에 적지 않는다.
    fn value(&self, s: &str, project: Option<&PathBuf>) -> String {
        self.expand(s, project, &mut vec![])
    }

    /// `${workspace_loc:/order}` 같은 변수를 푼다. 모르는 것은 그대로 두고 알린다.
    fn expand(&self, s: &str, project: Option<&PathBuf>, notes: &mut Vec<RunNote>) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(a) = rest.find("${") {
            let Some(len) = rest[a..].find('}') else { break };
            let body = &rest[a + 2..a + len];
            let (name, arg) = body.split_once(':').unwrap_or((body, ""));
            let v = match (name, arg) {
                ("workspace_loc", "") => self.dir.clone(),
                ("project_loc", "") => project.cloned(),
                ("workspace_loc" | "project_loc" | "resource_loc" | "container_loc", p) => self.path(p),
                ("env_var", n) => std::env::var_os(n).map(PathBuf::from),
                ("system_property", "user.home") => Some(super::intellij::home().into()),
                _ => None,
            };
            out.push_str(&rest[..a]);
            match v {
                Some(v) => out.push_str(&v.to_string_lossy()),
                None => {
                    notes.push(RunNote::UnknownVariable(body.to_string()));
                    out.push_str(&rest[a..=a + len]);
                }
            }
            rest = &rest[a + len + 1..];
        }
        out.push_str(rest);
        out
    }
}

fn value<'a>(x: &'a El, key: &str) -> Option<&'a str> {
    x.children.iter().find(|c| c.attr("key") == Some(key))?.attr("value").filter(|v| !v.trim().is_empty())
}

fn entries<'a>(x: &'a El, key: &str) -> Vec<&'a El> {
    x.children.iter().filter(|c| c.attr("key") == Some(key)).flat_map(|c| &c.children).collect()
}

fn map(x: &El, key: &str) -> Vec<(String, String)> {
    entries(x, key)
        .into_iter()
        .filter_map(|e| Some((e.attr("key")?.to_string(), e.attr("value").unwrap_or("").to_string())))
        .collect()
}

fn list(x: &El, key: &str) -> Vec<String> {
    entries(x, key).into_iter().filter_map(|e| e.attr("value")).map(str::to_string).collect()
}

fn config(x: &El, name: &str, ws: &Workspace, shared: bool) -> Option<RunConfig> {
    if x.name != "launchConfiguration" {
        return None;
    }
    let ty = x.attr("type")?;
    let l = |k: &str| value(x, &format!("{LAUNCHING}{k}"));
    let project = l("PROJECT_ATTR").and_then(|p| ws.project(p));
    let workdir = l("WORKING_DIRECTORY").or_else(|| value(x, "working_dir"));
    // 작업 공간에는 다른 프로젝트의 구성도 섞여 있다. 이 프로젝트의 것만 고른다.
    if !shared && project.is_none() {
        let mine = ws.projects.iter().any(|(n, d)| {
            workdir.is_some_and(|w| {
                w.contains(&format!(":/{n}}}")) || w.contains(&format!(":/{n}/")) || Path::new(w).starts_with(d)
            })
        });
        if !mine {
            return None;
        }
    }
    let mut notes = vec![];
    let args = |s: Option<&str>, notes: &mut Vec<RunNote>| {
        split_args(&ws.expand(s.unwrap_or(""), project, notes), !cfg!(windows))
    };
    let mut env = map(x, "org.eclipse.debug.core.environmentVariables");
    env.iter_mut().for_each(|(_, v)| *v = ws.value(v, project));
    // Eclipse는 작업 폴더를 비워 두면 그 프로젝트의 폴더에서 실행한다.
    // 상대 경로는 작업 공간에서 센다: `order/work`
    let folder = |w: String| if Path::new(&w).is_absolute() { Some(w.into()) } else { ws.path(&w) };
    let mut cwd = workdir.and_then(|w| folder(ws.expand(w, project, &mut notes))).or_else(|| project.cloned());
    let kind = match ty {
        "org.eclipse.jdt.launching.localJavaApplication" | "org.springframework.ide.eclipse.boot.launch" => {
            let boot = ty.contains("springframework");
            let mut m = MainClass { class: l("MAIN_TYPE")?.to_string(), boot, ..Default::default() };
            if let Some(p) = value(x, "spring.boot.profile") {
                m.vm.push(format!("-Dspring.profiles.active={}", ws.expand(p, project, &mut notes)));
            }
            if value(x, "spring.boot.debug.enable") == Some("true") {
                m.vm.push("-Ddebug".into());
            }
            // `spring.boot.prop.이름:번호` = 켜짐(1/0) + 값
            for c in &x.children {
                let Some(k) = c.attr("key").and_then(|k| k.strip_prefix("spring.boot.prop.")) else { continue };
                let k = k.rsplit_once(':').map(|(k, _)| k).unwrap_or(k);
                if let Some(v) = c.attr("value").and_then(|v| v.strip_prefix('1')) {
                    m.args.push(format!("--{k}={}", ws.value(v, project)));
                }
            }
            m.vm.extend(args(l("VM_ARGUMENTS"), &mut notes));
            m.args.extend(args(l("PROGRAM_ARGUMENTS"), &mut notes));
            // 이 구성에만 따로 고른 JRE
            if let Some(Some(j)) = l("JRE_CONTAINER").map(|c| java::container(c).flatten()) {
                notes.push(RunNote::NamedJdk(j));
            }
            RunKind::Main(m)
        }
        "org.eclipse.jdt.junit.launchconfig" => {
            let class = l("MAIN_TYPE").unwrap_or("").to_string();
            let method = value(x, "org.eclipse.jdt.junit.TESTNAME").unwrap_or("");
            let container = value(x, "org.eclipse.jdt.junit.CONTAINER").unwrap_or("");
            let select = if class.is_empty() {
                // `=order/src\/test\/java<com.shop.order`
                TestSelect::Package(container.rsplit_once('<').map(|x| x.1).unwrap_or("").to_string())
            } else if method.is_empty() {
                TestSelect::Class(vec![class])
            } else {
                TestSelect::Method { class, method: method.split('(').next().unwrap_or(method).to_string() }
            };
            RunKind::Test { select, vm: args(l("VM_ARGUMENTS"), &mut notes) }
        }
        "org.eclipse.buildship.core.launch.runconfiguration" => {
            let mut tasks = list(x, "tasks");
            for a in list(x, "arguments") {
                tasks.push(ws.expand(&a, project, &mut notes));
            }
            if value(x, "offline_mode") == Some("true") {
                tasks.push("--offline".into());
            }
            if !list(x, "jvm_arguments").is_empty() {
                notes.push(RunNote::BuildToolVmOptions);
            }
            RunKind::Gradle { tasks }
        }
        "org.eclipse.m2e.Maven2LaunchConfigurationType" => {
            let mut goals = split_args(&ws.expand(value(x, "M2_GOALS")?, project, &mut notes), true);
            if let Some(p) = value(x, "M2_PROFILES") {
                goals.push(format!("-P{}", p.split_whitespace().collect::<Vec<_>>().join(",")));
            }
            goals.extend(list(x, "M2_PROPERTIES").into_iter().map(|p| format!("-D{}", ws.value(&p, project))));
            for (k, a) in [
                ("M2_OFFLINE", "-o"),
                ("M2_SKIP_TESTS", "-DskipTests"),
                ("M2_UPDATE_SNAPSHOTS", "-U"),
                ("M2_NON_RECURSIVE", "-N"),
            ] {
                if value(x, k) == Some("true") {
                    goals.push(a.into());
                }
            }
            if l("VM_ARGUMENTS").is_some() {
                notes.push(RunNote::BuildToolVmOptions);
            }
            RunKind::Maven { goals }
        }
        "org.eclipse.jdt.launching.remoteJavaApplication" => {
            let m = map(x, &format!("{LAUNCHING}CONNECT_MAP"));
            let get = |k: &str| m.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
            // 연결을 기다리는 방식에는 host가 없다.
            match (get("hostname"), get("port").and_then(|p| p.parse().ok())) {
                (Some(host), Some(port)) => {
                    cwd = None;
                    env.clear();
                    RunKind::Attach { host, port }
                }
                _ => RunKind::Unsupported("Remote Java Application (listen)".into()),
            }
        }
        other => RunKind::Unsupported(other.rsplit('.').next().unwrap_or(other).to_string()),
    };
    Some(RunConfig { name: name.to_string(), origin: Origin::Eclipse, kind, env, cwd, notes })
}
