//! IntelliJ 실행 구성. 공유한 파일과 개인 파일(`workspace.xml`)을 모두 읽는다.

use super::xml::{self, El};
use super::{MainClass, Origin, RunConfig, RunKind, RunNote, TestSelect, files_in, read_small, split_args};
use std::path::{Path, PathBuf};

/// 경로 변수만 푼 글
pub fn plain(s: &str, root: &Path) -> String {
    Vars { root, notes: vec![] }.expand(s)
}

/// 구성과, IDE에서 골라 둔 구성의 (종류, 이름)
pub fn read(root: &Path) -> (Vec<RunConfig>, Option<(String, String)>) {
    let mut out: Vec<RunConfig> = vec![];
    let mut files = files_in(&root.join(".idea/runConfigurations"), ".xml");
    files.extend(files_in(&root.join(".run"), ".run.xml"));
    for f in files {
        if let Some(c) = read_small(&f).as_deref().and_then(xml::parse) {
            out.extend(c.all("configuration").filter_map(|c| config(c, root)));
        }
    }
    let mut selected = None;
    if let Some(w) = read_small(&root.join(".idea/workspace.xml")).as_deref().and_then(xml::parse) {
        for m in w.all("component").filter(|c| c.attr("name") == Some("RunManager")) {
            selected = m.attr("selected").and_then(|s| s.split_once('.')).map(|(k, n)| (k.into(), n.into()));
            for c in m.all("configuration").filter_map(|c| config(c, root)) {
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
                _ => {
                    self.notes.push(RunNote::UnknownVariable(name.to_string()));
                    out.push_str(&format!("${name}$"));
                }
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

    fn args(&mut self, s: Option<&str>) -> Vec<String> {
        split_args(&self.expand(s.unwrap_or("")), false)
    }
}

/// 실행할 때 모듈 폴더로 바꿀 자리
pub const MODULE: &str = "\u{1}module\u{1}";

pub fn home() -> String {
    ["HOME", "USERPROFILE"].iter().find_map(|k| std::env::var(k).ok()).unwrap_or_default()
}

fn config(c: &El, root: &Path) -> Option<RunConfig> {
    // 새 구성을 만들 때 쓰는 틀은 실행 대상이 아니다.
    if c.attr("default") == Some("true") {
        return None;
    }
    let ty = c.attr("type")?;
    let mut v = Vars { root, notes: vec![] };
    let mut env: Vec<(String, String)> = c
        .all("envs")
        .flat_map(|e| e.all("env"))
        .filter_map(|e| Some((e.attr("name")?.to_string(), e.attr("value").unwrap_or("").to_string())))
        .collect();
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
                m.vm.push(format!("-Dspring.profiles.active={p}"));
            }
            for x in found(c, "additionalParameter") {
                if let (Some(k), true) = (x.option("name"), x.option("enabled") != Some("false")) {
                    m.vm.push(format!("-D{k}={}", x.option("value").unwrap_or("")));
                }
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
            let mut tasks = s.list("taskNames");
            tasks.extend(v.args(s.option("scriptParameters")));
            build_tool_vm(v.args(s.option("vmOptions")), &mut tasks, &mut v.notes);
            env.extend(s.map("env"));
            cwd = s.option("externalProjectPath").and_then(|d| v.folder(d));
            RunKind::Gradle { tasks }
        }
        "MavenRunConfiguration" => {
            let p = found(c, "MavenRunnerParameters");
            let p = p.first()?;
            let mut goals = p.list("goals");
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
                goals.extend(["-f".into(), f.to_string()]);
            }
            for r in found(c, "MavenRunnerSettings") {
                goals.extend(r.map("mavenProperties").into_iter().map(|(k, x)| format!("-D{k}={x}")));
                if r.option("skipTests") == Some("true") {
                    goals.push("-DskipTests".into());
                }
                build_tool_vm(v.args(r.option("vmOptions")), &mut goals, &mut v.notes);
                env.extend(r.map("environmentProperties"));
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
