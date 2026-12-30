//! API 호출. 코드에서 요청의 초안을 만들고, 컴퓨터에 있는 `curl`로 보낸다.
//!
//! 요청은 IntelliJ의 `.http` 파일과 같은 모양의 글이다. 사용자가 고친 글을 그대로 읽어 보낸다.

use crate::facts::{Annotation, Expr, TypeKind, TypeRef};
use crate::ids::TypeId;
use crate::index::{Entry, Index};
use crate::project::{FileData, FileFacts, Project, module_of};
use crate::run::{RunConfig, RunKind};
use crate::text::Lang;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ── 초안 ────────────────────────────────────────────────────

/// 고른 API의 요청 초안. 실제 데이터를 건드릴 수 있는 경로 값은 채우지 않고 `{id}`로 남긴다.
pub fn draft(l: Lang, p: &Project, ix: &Index, e: &Entry, run: Option<&RunConfig>) -> String {
    let (verb, path) = e.label.split_once(' ').unwrap_or(("GET", &e.label));
    let decls = ix.declarations(e.method);
    let owner = ix.methods[e.method].ty;
    let (mut query, mut headers, mut form, mut optional) = (vec![], vec![], vec![], vec![]);
    let (mut body, mut files) = (None, false);
    let snake = snake_case(p);
    let mut shape = Shape { ix, snake, open: vec![] };

    for (i, x) in ix.method(e.method).params.iter().enumerate() {
        // 애너테이션은 인터페이스에만 있을 수도 있다.
        let anns: Vec<&Annotation> =
            decls.iter().filter_map(|d| ix.method(*d).params.get(i)).flat_map(|p| &p.annotations).collect();
        let ann = |n: &str| anns.iter().find(|a| a.simple() == n).copied();
        let named = |a: &Annotation| {
            a.arg("value").or(a.arg("name")).and_then(|v| ix.eval(owner, v, 0)).unwrap_or_else(|| x.name.clone())
        };
        let default = |a: &Annotation| a.arg("defaultValue").and_then(|v| ix.eval(owner, v, 0));
        let needless = |a: &Annotation| {
            matches!(a.arg("required"), Some(Expr::Other(v)) if v == "false")
                || x.ty.as_ref().is_some_and(|t| t.simple() == "Optional")
        };
        let ty = x.ty.clone().unwrap_or_default();
        if ann("PathVariable").is_some() || ann("AuthenticationPrincipal").is_some() {
            continue;
        }
        if matches!(ty.simple(), "MultipartFile" | "FilePart" | "Part") || ann("RequestPart").is_some() {
            files = true;
        } else if ann("RequestBody").is_some() {
            body = Some(shape.json(owner, &ty, 0));
        } else if let Some(a) = ann("RequestHeader") {
            if needless(a) {
                optional.push(named(a));
            } else {
                headers.push(format!("{}: {}", named(a), default(a).unwrap_or_else(|| plain(&ty))));
            }
        } else if let Some(a) = ann("RequestParam") {
            match default(a) {
                None if needless(a) => optional.push(named(a)),
                v => query.push((named(a), v.unwrap_or_else(|| plain(&ty)))),
            }
        } else if ty.simple() == "Pageable" {
            optional.extend(["page", "size", "sort"].map(String::from));
        } else if anns.iter().any(|a| a.simple() != "ModelAttribute" && a.simple() != "Valid") {
            // 이 도구가 모르는 방식으로 채워지는 인자
        } else if let Some(t) = shape.own(owner, &ty) {
            let to = if matches!(verb, "POST" | "PUT" | "PATCH") { &mut form } else { &mut query };
            for (n, ty, _) in shape.fields(t, &HashMap::new()) {
                // 객체를 담는 필드는 값 하나로 적을 수 없다.
                let one = scalar(&ty).is_some() || ty.args.first().is_some_and(|a| scalar(a).is_some());
                if one && !to.iter().any(|x| x.0 == n) {
                    to.push((n, plain(&ty)));
                }
            }
        } else if scalar(&ty).is_some() {
            query.push((x.name.clone(), plain(&ty)));
        }
    }

    let verb = match verb {
        "ANY" if body.is_some() || !form.is_empty() => "POST",
        "ANY" => "GET",
        v => v,
    };
    let pairs = |v: &[(String, String)]| v.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let mut out = String::new();
    if files {
        out.push_str(l.pick("# 파일을 보내는 부분은 만들지 못합니다\n", "# File parts are not supported\n"));
    }
    if !optional.is_empty() {
        out.push_str(&format!("# {}: {}\n", l.pick("없어도 되는 값", "Optional"), optional.join(", ")));
    }
    out.push_str(&format!("{verb} {}{}", base_url(p, ix.method_path(e.method), run), clean_path(path)));
    if !query.is_empty() {
        out.push_str(&format!("?{}", pairs(&query)));
    }
    out.push('\n');
    headers.iter().for_each(|h| out.push_str(&format!("{h}\n")));
    if let Some(b) = body {
        out.push_str(&format!("Content-Type: application/json\n\n{b}\n"));
    } else if !form.is_empty() {
        out.push_str(&format!("Content-Type: application/x-www-form-urlencoded\n\n{}\n", pairs(&form)));
    }
    out
}

/// `{id:\d+}` → `{id}`
fn clean_path(p: &str) -> String {
    let mut out = String::new();
    let (mut depth, mut skip) = (0, false);
    for c in p.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ':' if depth == 1 => skip = true,
            _ => {}
        }
        if depth == 0 {
            skip = false;
        }
        if !skip {
            out.push(c);
        }
    }
    if out.starts_with('/') { out } else { format!("/{out}") }
}

/// 따옴표 없이 쓰는 예시 값
fn plain(t: &TypeRef) -> String {
    match t.simple() {
        "Optional" | "List" | "Set" | "Collection" => t.args.first().map(plain).unwrap_or_default(),
        _ => scalar(t).map(|v| v.trim_matches('"').to_string()).unwrap_or_default(),
    }
}

/// 값 하나로 적는 타입의 JSON 예시
fn scalar(t: &TypeRef) -> Option<&'static str> {
    Some(match t.simple() {
        "String" | "CharSequence" | "char" | "Character" | "Char" => "\"\"",
        "boolean" | "Boolean" => "false",
        "int" | "Integer" | "Int" | "long" | "Long" | "short" | "Short" | "byte" | "Byte" | "double" | "Double"
        | "float" | "Float" | "BigDecimal" | "BigInteger" => "0",
        "LocalDate" => "\"2026-01-01\"",
        "LocalTime" => "\"09:00:00\"",
        "LocalDateTime" => "\"2026-01-01T09:00:00\"",
        "Instant" | "OffsetDateTime" | "ZonedDateTime" | "Date" => "\"2026-01-01T00:00:00Z\"",
        "UUID" => "\"00000000-0000-0000-0000-000000000000\"",
        _ => return None,
    })
}

/// DTO의 모양을 JSON으로 적는다.
struct Shape<'a> {
    ix: &'a Index,
    snake: bool,
    /// 지금 펼치고 있는 타입. 자기를 다시 담는 타입에서 멈추기 위한 것
    open: Vec<TypeId>,
}

impl Shape<'_> {
    fn own(&self, at: TypeId, t: &TypeRef) -> Option<TypeId> {
        let ix = self.ix;
        ix.resolve(ix.types[at].file, &ix.ty(at).name, &t.name)
    }

    /// JSON에 나타나는 필드: 이름, 타입, 그 타입의 이름을 찾을 곳. `T`에서 왔으면 넘긴 쪽이라 `None`이다
    fn fields(&self, t: TypeId, subst: &HashMap<String, TypeRef>) -> Vec<(String, TypeRef, Option<TypeId>)> {
        let ix = self.ix;
        let mut owners: Vec<TypeId> = ix.parents(t).filter(|u| ix.ty(*u).kind == TypeKind::Class).collect();
        owners.reverse();
        owners.push(t);
        let mut out: Vec<(String, TypeRef, Option<TypeId>)> = vec![];
        for o in owners {
            let snake = self.snake
                || ix
                    .ty(o)
                    .annotations
                    .iter()
                    .any(|a| a.simple() == "JsonNaming" && format!("{a:?}").contains("Snake"));
            for f in ix.ty(o).fields.iter().filter(|f| !f.is_static) {
                let ann = |n: &str| f.annotations.iter().find(|a| a.simple() == n);
                if ann("JsonIgnore").is_some() {
                    continue;
                }
                let renamed = ann("JsonProperty").and_then(|a| ix.eval(o, a.arg("value")?, 0));
                let name = renamed.unwrap_or_else(|| if snake { to_snake(&f.name) } else { f.name.clone() });
                let ty = f.ty.clone().unwrap_or_default();
                let full = replace(&ty, subst);
                if !out.iter().any(|x| x.0 == name) {
                    let from = (full == ty).then_some(o);
                    out.push((name, full, from));
                }
            }
        }
        out
    }

    fn json(&mut self, at: TypeId, t: &TypeRef, depth: usize) -> String {
        let pad = |n: usize| "  ".repeat(n);
        if let Some(id) = self.own(at, t) {
            let d = self.ix.ty(id);
            if d.kind == TypeKind::Enum {
                return d.fields.iter().find(|f| f.ty.is_none()).map_or("null".into(), |f| format!("\"{}\"", f.name));
            }
            if self.open.contains(&id) || self.open.len() > 5 {
                return "null".into();
            }
            // 감싼 타입의 인자를 필드까지 넘긴다: `Page<Order>`의 `T`
            let args: HashMap<String, TypeRef> = d.type_params.iter().cloned().zip(t.args.iter().cloned()).collect();
            let fields = self.fields(id, &args);
            if fields.is_empty() {
                return "{}".into();
            }
            self.open.push(id);
            let body: Vec<String> = fields
                .iter()
                .map(|(n, ty, o)| {
                    let v = self.json(o.unwrap_or(at), ty, depth + 1);
                    format!("{}\"{n}\": {v}", pad(depth + 1))
                })
                .collect();
            self.open.pop();
            return format!("{{\n{}\n{}}}", body.join(",\n"), pad(depth));
        }
        match (t.simple(), t.args.first()) {
            ("Optional", Some(a)) => self.json(at, a, depth),
            ("Map" | "HashMap" | "MutableMap" | "LinkedHashMap" | "JsonNode" | "ObjectNode", _) => "{}".into(),
            (
                "List" | "Set" | "Collection" | "ArrayList" | "Iterable" | "Array" | "MutableList" | "MutableSet",
                Some(a),
            ) => match self.json(at, a, depth) {
                v if v == "null" => "[]".into(),
                v => format!("[{v}]"),
            },
            _ => scalar(t).unwrap_or("null").into(),
        }
    }
}

/// `List<T>`의 `T`까지 바꾼다.
fn replace(t: &TypeRef, subst: &HashMap<String, TypeRef>) -> TypeRef {
    match subst.get(&t.name).filter(|_| t.args.is_empty()) {
        Some(x) => x.clone(),
        None => TypeRef { name: t.name.clone(), args: t.args.iter().map(|a| replace(a, subst)).collect() },
    }
}

fn to_snake(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

// ── 주소 ────────────────────────────────────────────────────

/// 설정 파일에서 읽은 값. 실행 구성에 적힌 것이 이기고, 그다음은 고른 프로필, 그다음은 기본 파일이다.
struct Settings<'a> {
    p: &'a Project,
    /// 설정을 읽을 모듈. 없으면 모두 본다
    module: Option<&'a str>,
    given: Vec<(String, String)>,
    profiles: Vec<String>,
}

impl<'a> Settings<'a> {
    fn new(p: &'a Project, module: &'a str, run: Option<&RunConfig>) -> Self {
        let mut given: Vec<(String, String)> = vec![];
        if let Some(c) = run {
            let env = |k: &str| k.to_ascii_lowercase().replace('_', ".");
            if let RunKind::Main(m) = &c.kind {
                // 앞에 있는 것이 이긴다: 인자, JVM 속성, 환경 변수
                let split = |v: &[String], lead: &str| -> Vec<(String, String)> {
                    let one = |a: &String| a.strip_prefix(lead)?.split_once('=').map(|(k, v)| (k.into(), v.into()));
                    v.iter().filter_map(one).collect()
                };
                given.extend(split(&m.args, "--"));
                given.extend(split(&m.vm, "-D"));
            }
            given.extend(c.env.iter().map(|(k, v)| (env(k), v.clone())));
        }
        // 이 API의 모듈에 설정이 없으면 실행하는 모듈의 것을 쓴다.
        let has = |m: &&str| {
            let own = |f: &&Arc<FileFacts>| !f.is_test && module_of(&f.path) == *m;
            p.files.iter().filter(own).any(|f| matches!(&f.data, FileData::Config(c) if !c.is_empty()))
        };
        let main = run.and_then(|c| match &c.kind {
            RunKind::Main(m) => crate::run::locate(p, &m.class).map(|f| f.module),
            _ => None,
        });
        let module = [Some(module), main].into_iter().flatten().find(has);
        let mut s = Self { p, module, given, profiles: vec![] };
        if let Some(v) = s.get("spring.profiles.active") {
            s.profiles = v.split(',').map(|x| x.trim().to_string()).collect();
        }
        s
    }

    fn get(&self, key: &str) -> Option<String> {
        let norm = crate::index::relaxed;
        let want = norm(key);
        if let Some((_, v)) = self.given.iter().find(|(k, _)| norm(k) == want) {
            return Some(v.clone());
        }
        let mut best: Option<(usize, &str)> = None;
        let near = |f: &&Arc<FileFacts>| !f.is_test && self.module.is_none_or(|m| module_of(&f.path) == m);
        for f in self.p.files.iter().filter(near) {
            let FileData::Config(all) = &f.data else { continue };
            for e in all.iter().filter(|e| norm(&e.key) == want) {
                let rank = match &e.profile {
                    Some(p) => match self.profiles.iter().position(|x| x == p) {
                        Some(i) => 1 + i,
                        None => continue,
                    },
                    None => 0,
                };
                if best.is_none_or(|b| rank > b.0) {
                    best = Some((rank, &e.value));
                }
            }
        }
        best.and_then(|(_, v)| self.fill(v))
    }

    /// `${PORT:8080}` → `8080`
    fn fill(&self, v: &str) -> Option<String> {
        let Some(inner) = v.trim().strip_prefix("${").and_then(|x| x.strip_suffix('}')) else {
            return Some(v.trim().to_string());
        };
        let (name, default) = inner.split_once(':').map_or((inner, None), |(a, b)| (a, Some(b)));
        let given = self.given.iter().find(|(k, _)| crate::index::relaxed(k) == crate::index::relaxed(name));
        given.map(|(_, v)| v.clone()).or_else(|| default.map(str::to_string))
    }
}

fn snake_case(p: &Project) -> bool {
    Settings::new(p, "", None).get("spring.jackson.property-naming-strategy").is_some_and(|v| v.contains("SNAKE"))
}

fn slash(p: Option<String>) -> String {
    let p = p.unwrap_or_default();
    let p = p.trim_matches('/');
    if p.is_empty() { String::new() } else { format!("/{p}") }
}

fn origin(s: &Settings, port_key: &str) -> String {
    let tls = s.get("server.ssl.enabled").as_deref() != Some("false")
        && ["server.ssl.key-store", "server.ssl.certificate", "server.ssl.bundle"].iter().any(|k| s.get(k).is_some());
    let port = s
        .get(port_key)
        .or_else(|| s.get("server.port"))
        .filter(|p| p.parse::<u16>().is_ok_and(|n| n > 0))
        .unwrap_or_else(|| "8080".into());
    format!("{}://localhost:{port}", if tls { "https" } else { "http" })
}

fn base_url(p: &Project, path: &str, run: Option<&RunConfig>) -> String {
    let s = Settings::new(p, module_of(path), run);
    let context = s.get("server.servlet.context-path").or_else(|| s.get("spring.webflux.base-path"));
    format!("{}{}{}", origin(&s, "server.port"), slash(context), slash(s.get("spring.mvc.servlet.path")))
}

/// Actuator가 의존성에 있을 때 자주 보는 주소
pub fn actuator(p: &Project, path: &str, run: Option<&RunConfig>) -> Vec<(&'static str, String)> {
    let has = p.files.iter().any(|f| {
        matches!(&f.data, FileData::Build(b) if b.deps.keys().any(|d| d.ends_with(":spring-boot-starter-actuator")))
    });
    if !has {
        return vec![];
    }
    let s = Settings::new(p, module_of(path), run);
    // 관리 포트가 따로 있으면 서버의 앞 경로가 붙지 않는다.
    let own_port = s.get("management.server.port").is_some_and(|m| Some(m) != s.get("server.port"));
    let context = if own_port { s.get("management.server.base-path") } else { s.get("server.servlet.context-path") };
    let base = s.get("management.endpoints.web.base-path").unwrap_or_else(|| "/actuator".into());
    let head = format!("{}{}{}", origin(&s, "management.server.port"), slash(context), slash(Some(base)));
    ["health", "info", "mappings", "beans", "conditions", "configprops", "env", "loggers", "metrics"]
        .into_iter()
        .map(|n| (n, format!("GET {head}/{n}\n")))
        .collect()
}

// ── 글 → 요청 ───────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadRequest {
    Empty,
    /// `http://`나 `https://`로 시작하지 않는다
    Url(String),
    /// 채우지 않은 `{id}`
    Unfilled(String),
    /// `이름: 값`이 아닌 줄
    Header(String),
}

impl BadRequest {
    pub fn text(&self, l: Lang) -> String {
        match self {
            BadRequest::Empty => l.pick("보낼 주소가 없습니다", "There is no address to send to").into(),
            BadRequest::Url(u) => format!(
                "{}: {u}",
                l.pick(
                    "주소는 http://나 https://로 시작해야 합니다",
                    "The address must start with http:// or https://"
                )
            ),
            BadRequest::Unfilled(n) => {
                format!("{}: {n}", l.pick("주소에서 채우지 않은 값이 있습니다", "Fill in this part of the address"))
            }
            BadRequest::Header(h) => format!(
                "{}: {h}",
                l.pick(
                    "헤더는 '이름: 값'으로 적습니다. 본문은 빈 줄 다음에 적으세요",
                    "Headers look like 'Name: value'. Put the body after an empty line"
                )
            ),
        }
    }
}

const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

pub fn parse(text: &str) -> Result<Request, BadRequest> {
    let comment = |l: &str| l.starts_with('#') || l.starts_with("//");
    let mut lines = text.lines().skip_while(|l| l.trim().is_empty() || comment(l.trim()));
    let first = lines.next().ok_or(BadRequest::Empty)?.trim();
    let (method, url) = match first.split_once(char::is_whitespace) {
        Some((m, u)) if METHODS.contains(&m.to_ascii_uppercase().as_str()) => (m.to_ascii_uppercase(), u.trim()),
        _ => ("GET".into(), first),
    };
    let url = url.strip_suffix(" HTTP/1.1").or_else(|| url.strip_suffix(" HTTP/2")).unwrap_or(url).trim();
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"));
    let Some(rest) = rest.filter(|r| !r.is_empty()) else { return Err(BadRequest::Url(url.into())) };
    // 물음표 뒤의 중괄호는 JSON 같은 진짜 값일 수 있다.
    let path = rest.split('?').next().unwrap_or("");
    if let Some(a) = path.find('{') {
        let end = path[a..].find('}').map_or(path.len(), |e| a + e + 1);
        return Err(BadRequest::Unfilled(path[a..end].into()));
    }
    let mut headers = vec![];
    for l in lines.by_ref() {
        let l = l.trim();
        if l.is_empty() {
            break;
        }
        if comment(l) {
            continue;
        }
        let token =
            |k: &str| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c));
        let (k, v) = l.split_once(':').filter(|(k, _)| token(k)).ok_or_else(|| BadRequest::Header(l.into()))?;
        headers.push((k.to_string(), v.trim().to_string()));
    }
    let body = lines.collect::<Vec<_>>().join("\n").trim().to_string();
    Ok(Request { method, url: encode(url), headers, body })
}

/// 주소에 그대로 쓸 수 없는 글자만 바꾼다. 이미 바꿔 적은 `%20`은 그대로 둔다.
fn encode(u: &str) -> String {
    let mut out = String::new();
    for b in u.bytes() {
        if b.is_ascii_graphic() && !b"\"<>\\^`{|}".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Request {
    /// 이 컴퓨터가 아닌 곳이면 그 이름
    pub fn remote_host(&self) -> Option<&str> {
        let rest = self.url.split_once("://")?.1;
        let host = rest.split(['/', '?', '#']).next()?;
        let host = host.rsplit('@').next()?;
        let name = match host.strip_prefix('[') {
            Some(v6) => v6.split(']').next()?,
            None => host.split(':').next()?,
        };
        let v4 = |n: &str| n.parse::<std::net::Ipv4Addr>().is_ok_and(|a| a.is_loopback() || a.is_unspecified());
        let local = name.eq_ignore_ascii_case("localhost") || v4(name) || name == "::1";
        (!local).then_some(name)
    }

    /// curl의 설정. 표준 입력으로 넘기므로 토큰이 프로세스 목록에 보이지 않는다.
    fn config(&self) -> String {
        let q = |s: &str| {
            let mut o = String::from("\"");
            for c in s.chars() {
                match c {
                    '\\' => o.push_str("\\\\"),
                    '"' => o.push_str("\\\""),
                    '\n' => o.push_str("\\n"),
                    '\r' => o.push_str("\\r"),
                    '\t' => o.push_str("\\t"),
                    c => o.push(c),
                }
            }
            o + "\""
        };
        let mut c = vec![
            "silent".to_string(),
            "show-error".into(),
            "include".into(),
            "globoff".into(),
            "path-as-is".into(),
            "suppress-connect-headers".into(),
            "no-buffer".into(),
            // 파일이나 다른 방식의 주소로 바뀌지 않게 한다.
            "proto = \"=http,https\"".into(),
            // 이 컴퓨터로 보내는 것까지 회사 프록시를 거치면 닿지 않는다.
            "noproxy = \"localhost,127.0.0.1,::1\"".into(),
            format!("url = {}", q(&self.url)),
        ];
        if self.remote_host().is_none() {
            // 개발용 인증서는 스스로 서명한 것이 보통이다. 밖으로 나가는 요청에는 쓰지 않는다.
            c.push("insecure".into());
        }
        if self.method == "HEAD" {
            c.push("head".into());
        } else {
            c.push(format!("request = {}", q(&self.method)));
        }
        for (k, v) in &self.headers {
            c.push(format!("header = {}", q(&if v.is_empty() { format!("{k};") } else { format!("{k}: {v}") })));
        }
        if !self.body.is_empty() {
            if !self.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
                let json = self.body.starts_with(['{', '[']);
                let ty = if json { "application/json" } else { "text/plain" };
                c.push(format!("header = {}", q(&format!("Content-Type: {ty}; charset=UTF-8"))));
            }
            // `data`와 달리 `@`로 시작해도 파일로 읽지 않는다.
            c.push(format!("data-raw = {}", q(&self.body)));
        }
        c.join("\n") + "\n"
    }
}

// ── 보내기 ──────────────────────────────────────────────────

/// 응답은 이만큼만 읽는다.
const MAX_BODY: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub took: Duration,
    /// 너무 크거나 도중에 멈춰 뒤가 잘렸다
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    NoCurl,
    /// 연결을 받아 주는 프로그램이 없다
    Refused,
    /// 응답이 오기 전에 멈췄다
    Cancelled,
    Other(String),
}

impl SendError {
    pub fn text(&self, l: Lang) -> String {
        match self {
            SendError::NoCurl => l
                .pick(
                    "curl이 없어 보낼 수 없습니다. 설치한 뒤 다시 시도하세요",
                    "curl is needed to send requests. Install it and try again",
                )
                .into(),
            SendError::Refused => l
                .pick(
                    "그 주소에서 듣는 프로그램이 없습니다. 먼저 실행했는지, 포트가 맞는지 확인하세요",
                    "Nothing is listening there. Check that the program is running and the port is right",
                )
                .into(),
            SendError::Cancelled => l.pick("보내기를 멈췄습니다", "Cancelled").into(),
            SendError::Other(e) => e.clone(),
        }
    }
}

/// 보내는 중인 요청. 버리면 멈춘다.
pub struct Sending(Arc<Mutex<(Child, bool)>>);

impl Sending {
    pub fn cancel(&self) {
        let mut c = self.0.lock().unwrap_or_else(|e| e.into_inner());
        c.1 = true;
        let _ = c.0.kill();
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// 요청을 보낸다. 중단점에서 멈춰 있을 수 있으므로 시간 제한이 없다. `done`은 다른 스레드에서 불린다.
pub fn send(
    r: &Request,
    done: impl FnOnce(Result<Response, SendError>) + Send + 'static,
) -> Result<Sending, SendError> {
    let start = Instant::now();
    let mut c = Command::new("curl");
    // 사용자의 `.curlrc`가 결과의 모양을 바꾸지 않게 한다. 맨 앞에 있어야 한다.
    c.args(["-q", "--config", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    let mut child = c.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => SendError::NoCurl,
        _ => SendError::Other(e.to_string()),
    })?;
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let shared = Arc::new(Mutex::new((child, false)));
    let mine = shared.clone();
    let config = r.config();
    std::thread::spawn(move || {
        if let Some(mut i) = stdin {
            let _ = i.write_all(config.as_bytes());
        }
        let errors = std::thread::spawn(move || {
            let mut s = vec![];
            let _ = stderr.map(|e| e.take(8 * 1024).read_to_end(&mut s));
            String::from_utf8_lossy(&s).trim().to_string()
        });
        let mut raw = vec![];
        let _ = stdout.map(|o| o.take(MAX_BODY).read_to_end(&mut raw));
        let took = start.elapsed();
        let full = raw.len() as u64 >= MAX_BODY;
        let (status, cancelled) = {
            let mut c = mine.lock().unwrap_or_else(|e| e.into_inner());
            if full {
                let _ = c.0.kill();
            }
            (c.0.wait(), c.1)
        };
        let error = errors.join().unwrap_or_default();
        let code = status.ok().and_then(|s| s.code());
        done(match response(&raw) {
            Some(x) => Ok(Response { took, cut: full || code != Some(0), ..x }),
            None if cancelled => Err(SendError::Cancelled),
            None if code == Some(7) => Err(SendError::Refused),
            None => Err(SendError::Other(match error.split_once(") ") {
                // `curl: (6) Could not resolve host: …`
                Some((a, b)) if a.starts_with("curl: (") => b.to_string(),
                _ if error.is_empty() => format!("curl {}", code.unwrap_or(-1)),
                _ => error,
            })),
        });
    });
    Ok(Sending(shared))
}

/// 머리글과 본문을 나눈다. `100 Continue` 같은 중간 응답은 건너뛴다.
fn response(raw: &[u8]) -> Option<Response> {
    let mut rest = raw;
    loop {
        let end = rest.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = String::from_utf8_lossy(&rest[..end]).into_owned();
        let mut lines = head.lines();
        let status: u16 = lines.next()?.strip_prefix("HTTP/")?.split_whitespace().nth(1)?.parse().ok()?;
        rest = &rest[end + 4..];
        if status < 200 && status != 101 {
            continue;
        }
        let headers = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect();
        return Some(Response { status, headers, body: rest.to_vec(), ..Default::default() });
    }
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// 사람이 읽을 본문. 글이 아니면 `None`
    pub fn text(&self) -> Option<String> {
        if self.body.iter().take(8000).any(|b| *b == 0) {
            return None;
        }
        let s = String::from_utf8_lossy(&self.body);
        let json = self.header("content-type").is_some_and(|t| t.contains("json"));
        Some(if json { pretty(&s) } else { s.into_owned() })
    }

    pub fn is_json(&self) -> bool {
        self.header("content-type").is_some_and(|t| t.contains("json"))
    }
}

/// 값과 순서를 건드리지 않고 줄만 나눈다. 숫자의 자릿수와 키의 순서가 그대로 남는다.
fn pretty(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    let mut it = s.chars().peekable();
    let line = |out: &mut String, d: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(d.min(64)));
    };
    while let Some(c) = it.next() {
        if quoted {
            out.push(c);
            (quoted, escaped) = (escaped || c != '"', !escaped && c == '\\');
            continue;
        }
        match c {
            '"' => {
                quoted = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                while it.peek().is_some_and(|n| n.is_whitespace()) {
                    it.next();
                }
                if it.peek().is_some_and(|n| *n == '}' || *n == ']') {
                    out.extend(it.next());
                } else {
                    depth += 1;
                    line(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                line(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::parse_file;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::mpsc::channel;

    fn project(files: &[(&str, &str)]) -> (Project, Index) {
        let files: Vec<_> = files.iter().map(|(p, s)| Arc::new(parse_file(p, s))).collect();
        (Project { root: PathBuf::new(), files: files.clone(), ..Default::default() }, Index::from_files(files))
    }

    fn of(p: &(Project, Index), label: &str, run: Option<&RunConfig>) -> String {
        let e = p.1.entries.iter().find(|e| e.label == label);
        let all: Vec<_> = p.1.entries.iter().map(|e| &e.label).collect();
        draft(Lang::En, &p.0, &p.1, e.unwrap_or_else(|| panic!("{label}: {all:?}")), run)
    }

    const J: &str = "api/src/main/java/a/";

    fn sample() -> (Project, Index) {
        project(&[
            (
                &format!("{J}C.java"),
                r#"package a;
import org.springframework.web.bind.annotation.*;
@RestController @RequestMapping("/orders")
class C implements Api {
    static final String KEY = "X-Shop";
    @PostMapping("/{id:\\d+}/items")
    Object add(@PathVariable long id, @RequestHeader(KEY) String shop, @RequestBody Req<Item> req) { return null; }
    @GetMapping
    Object list(@RequestParam(defaultValue = "20") int limit, @RequestParam("q") String query,
                @RequestParam(required = false) String sort, Pageable page, Principal who) { return null; }
    @RequestMapping("/form")
    Object form(Search s) { return null; }
    @PutMapping("/form") Object put(@Valid Search s, String extra) { return null; }
    public Object up(Item item) { return null; }
    @PostMapping("/file") Object file(MultipartFile f) { return null; }
}"#,
            ),
            (
                &format!("{J}Api.java"),
                "package a;\nimport org.springframework.web.bind.annotation.*;\ninterface Api { @PatchMapping(\"/up\") Object up(@RequestBody Item item); }",
            ),
            (
                &format!("{J}Req.java"),
                "package a;\nrecord Req<T>(T data, List<T> more, Optional<Long> memo, Map<String, T> m) {}",
            ),
            (
                &format!("{J}Item.java"),
                r#"package a;
class Item extends Base {
    static final long serialVersionUID = 1L;
    private String name; private BigDecimal price; private Kind kind; private Item parent;
    @JsonProperty("made_at") private LocalDate madeAt; @JsonIgnore private String secret; private Unknown x;
}"#,
            ),
            (&format!("{J}Base.java"), "package a;\nabstract class Base { protected Long id; }"),
            (&format!("{J}Kind.java"), "package a;\nenum Kind { BOOK, FOOD; }"),
            (&format!("{J}Search.java"), "package a;\nclass Search { String word; int page; Item item; }"),
            (
                "api/src/main/resources/application.yml",
                "server:\n  port: ${PORT:9000}\n  servlet:\n    context-path: /shop/\n",
            ),
            ("api/src/main/resources/application-dev.yml", "server:\n  port: 9100\n"),
            ("other/src/main/resources/application.yml", "server:\n  port: 1\nspring:\n  profiles:\n    active: x\n"),
            ("other/src/main/resources/application-x.yml", "server:\n  port: 2\n"),
            ("other/src/main/java/b/M.java", "package b;\nclass M { public static void main(String[] a) {} }"),
            ("none/src/main/java/b/N.java", "package b;\nclass N {}"),
            ("build.gradle", "dependencies { implementation 'org.springframework.boot:spring-boot-starter-actuator' }"),
        ])
    }

    #[test]
    fn drafts_come_from_the_code() {
        let p = sample();
        assert_eq!(
            of(&p, "POST /orders/{id:\\d+}/items", None),
            r#"POST http://localhost:9000/shop/orders/{id}/items
X-Shop: 
Content-Type: application/json

{
  "data": {
    "id": 0,
    "name": "",
    "price": 0,
    "kind": "BOOK",
    "parent": null,
    "made_at": "2026-01-01",
    "x": null
  },
  "more": [{
    "id": 0,
    "name": "",
    "price": 0,
    "kind": "BOOK",
    "parent": null,
    "made_at": "2026-01-01",
    "x": null
  }],
  "memo": 0,
  "m": {}
}
"#
        );
        assert_eq!(
            of(&p, "GET /orders", None),
            "# Optional: sort, page, size, sort\nGET http://localhost:9000/shop/orders?limit=20&q=\n"
        );
        assert_eq!(of(&p, "ANY /orders/form", None), "GET http://localhost:9000/shop/orders/form?word=&page=0\n");
        assert!(
            of(&p, "PUT /orders/form", None)
                .ends_with("/form?extra=\nContent-Type: application/x-www-form-urlencoded\n\nword=&page=0\n")
        );
        assert!(of(&p, "PATCH /orders/up", None).contains("\"kind\": \"BOOK\""));
        assert!(of(&p, "POST /orders/file", None).starts_with("# File parts"));
    }

    #[test]
    fn the_address_follows_the_run_configuration() {
        let p = sample();
        let run = |args: &[&str], env: &[(&str, &str)]| RunConfig {
            name: String::new(),
            origin: crate::run::Origin::IntelliJ,
            kind: RunKind::Main(crate::run::MainClass {
                args: args.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            }),
            env: env.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
            cwd: None,
            notes: vec![],
        };
        let at = |c: RunConfig| {
            let t = of(&p, "ANY /orders/form", Some(&c));
            t.split("/shop").next().unwrap().trim_start_matches("GET ").to_string()
        };
        assert_eq!(at(run(&["--spring.profiles.active=dev"], &[])), "http://localhost:9100");
        assert_eq!(at(run(&["--server.port=7000"], &[("SERVER_PORT", "7001")])), "http://localhost:7000");
        assert_eq!(at(run(&[], &[("SERVER_PORT", "7001")])), "http://localhost:7001");
        assert_eq!(at(run(&[], &[("PORT", "7002")])), "http://localhost:7002");
        assert_eq!(at(run(&["--server.port=0"], &[])), "http://localhost:8080");
        assert_eq!(base_url(&p.0, "other/src/x", None), "http://localhost:2");
        let mut main = run(&[], &[]);
        if let RunKind::Main(m) = &mut main.kind {
            m.class = "b.M".into();
        }
        assert_eq!(base_url(&p.0, "none/src/x", Some(&main)), "http://localhost:2");
        let a = actuator(&p.0, "api/src/x", None);
        assert_eq!(a[0], ("health", "GET http://localhost:9000/shop/actuator/health\n".into()));
        assert!(actuator(&project(&[]).0, "", None).is_empty());
    }

    #[test]
    fn kotlin_drafts() {
        let p = project(&[
            (
                "src/main/kotlin/a/C.kt",
                "package a\nimport org.springframework.web.bind.annotation.*\n@RestController\nclass C(val s: S) {\n  @PostMapping(\"/a\")\n  fun a(@RequestBody r: R, @RequestParam n: Int?): R = r\n}\ndata class R(val userName: String, val tags: List<String>, val kind: K)\nenum class K { A, B }\n",
            ),
            ("src/main/resources/application.properties", "spring.jackson.property-naming-strategy=SNAKE_CASE\n"),
        ]);
        assert_eq!(
            of(&p, "POST /a", None),
            "POST http://localhost:8080/a?n=0\nContent-Type: application/json\n\n{\n  \"user_name\": \"\",\n  \"tags\": [\"\"],\n  \"kind\": \"A\"\n}\n"
        );
    }

    #[test]
    fn reads_what_the_user_typed() {
        let r =
            parse("# x\n\npost http://a.com:80/주문?q=a b&f=%20 HTTP/1.1\nX-A:  1 \n# y\nX-B:\n\n{\n\n  1}\n").unwrap();
        assert_eq!((r.method.as_str(), r.url.as_str()), ("POST", "http://a.com:80/%EC%A3%BC%EB%AC%B8?q=a%20b&f=%20"));
        assert_eq!(r.headers, [("X-A".into(), "1".into()), ("X-B".into(), String::new())]);
        assert_eq!(r.body, "{\n\n  1}");
        assert_eq!(parse("http://localhost").unwrap().method, "GET");
        assert_eq!(parse(" \n# a"), Err(BadRequest::Empty));
        assert_eq!(parse("GET file:///etc/passwd"), Err(BadRequest::Url("file:///etc/passwd".into())));
        assert_eq!(parse("GET http://a/x/{id}/y"), Err(BadRequest::Unfilled("{id}".into())));
        assert_eq!(parse("GET http://a\n{\"a\":1}"), Err(BadRequest::Header("{\"a\":1}".into())));
        let host = |u: &str| parse(u).unwrap().remote_host().map(str::to_string);
        for u in ["http://localhost:1/a", "http://127.0.0.1", "https://[::1]:80/", "http://0.0.0.0/"] {
            assert_eq!(host(u), None, "{u}");
        }
        assert_eq!(host("https://localhost@evil.com/").as_deref(), Some("evil.com"));
        assert_eq!(host("http://api.shop.com:80/a").as_deref(), Some("api.shop.com"));
        assert_eq!(host("http://localhost.evil.com").as_deref(), Some("localhost.evil.com"));
    }

    #[test]
    fn nothing_typed_becomes_a_curl_option_or_a_file() {
        let r = parse("POST http://localhost/\nA: \"x\\\n\n@/etc/passwd\"\nurl = \"http://evil\"").unwrap();
        let c = r.config();
        assert!(c.contains("header = \"A: \\\"x\\\\\"\n"));
        assert!(c.contains("data-raw = \"@/etc/passwd\\\"\\nurl = \\\"http://evil\\\"\""));
        assert_eq!(c.lines().filter(|l| l.starts_with("url")).count(), 1);
        assert!(c.contains("insecure") && !parse("https://a.com").unwrap().config().contains("insecure"));
    }

    #[test]
    fn json_keeps_its_values() {
        assert_eq!(
            pretty(r#"{"b":1.0,"a":[1,2],"c":{},"d":[ ],"e":"{\"x\":[,]}"}"#),
            "{\n  \"b\": 1.0,\n  \"a\": [\n    1,\n    2\n  ],\n  \"c\": {},\n  \"d\": [],\n  \"e\": \"{\\\"x\\\":[,]}\"\n}"
        );
        assert_eq!(pretty("]]"), "\n]\n]");
    }

    /// 요청 하나를 받아 그대로 돌려주는 서버. `reply`가 없으면 답하지 않는다.
    fn serve(reply: Option<&'static str>) -> (u16, std::sync::mpsc::Receiver<String>) {
        let s = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = s.local_addr().unwrap().port();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let (mut c, _) = s.accept().unwrap();
            let mut r = BufReader::new(c.try_clone().unwrap());
            let (mut all, mut len) = (String::new(), 0);
            loop {
                let mut l = String::new();
                r.read_line(&mut l).unwrap();
                if let Some(n) = l.to_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap();
                }
                all.push_str(&l);
                if l == "\r\n" {
                    break;
                }
            }
            let mut b = vec![0; len];
            r.read_exact(&mut b).unwrap();
            all.push_str(&String::from_utf8_lossy(&b));
            tx.send(all).unwrap();
            match reply {
                Some(a) => c.write_all(a.as_bytes()).unwrap(),
                None => std::thread::sleep(Duration::from_secs(30)),
            }
        });
        (port, rx)
    }

    fn go(text: &str) -> (Sending, std::sync::mpsc::Receiver<Result<Response, SendError>>) {
        let (tx, rx) = channel();
        (send(&parse(text).unwrap(), move |r| drop(tx.send(r))).unwrap(), rx)
    }

    const WAIT: Duration = Duration::from_secs(20);

    #[test]
    fn sends_and_reads_the_answer() {
        let (port, got) = serve(Some(
            "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nX-A: b\r\nContent-Length: 17\r\n\r\n{\"a\":\"주문\",\"b\":1}",
        ));
        let (_s, rx) = go(&format!("PUT http://localhost:{port}/a?b=1\nX-Token: abc\n\n{{\"이름\": \"a\\nb\"}}"));
        let r = rx.recv_timeout(WAIT).unwrap().unwrap();
        assert_eq!((r.status, r.header("x-a")), (201, Some("b")));
        assert!(r.text().unwrap().starts_with("{\n  \"a\": \"주문\""), "{:?}", r.text());
        let sent = got.recv().unwrap();
        assert!(sent.starts_with("PUT /a?b=1 HTTP/1.1\r\n") && sent.contains("X-Token: abc\r\n"), "{sent}");
        assert!(sent.ends_with("{\"이름\": \"a\\nb\"}"), "{sent}");
    }

    #[test]
    fn a_waiting_request_can_be_cancelled() {
        let (port, got) = serve(None);
        let (s, rx) = go(&format!("GET http://localhost:{port}/"));
        got.recv_timeout(WAIT).unwrap();
        s.cancel();
        assert_eq!(rx.recv_timeout(WAIT).unwrap(), Err(SendError::Cancelled));
    }

    #[test]
    fn says_when_nothing_listens() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (_s, rx) = go(&format!("GET http://127.0.0.1:{port}/"));
        assert_eq!(rx.recv_timeout(WAIT).unwrap(), Err(SendError::Refused));
    }
}
