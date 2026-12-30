//! 파일별 사실을 모아 Spring 구조와 호출 흐름을 만든다.

use crate::facts::*;
use crate::ids::{FileId, MethodId, QueryId, Table, TypeId};
use crate::parse::{config, mybatis, sql};
use crate::project::{FileData, FileFacts, Project};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct Index {
    pub files: Table<FileId, Arc<FileFacts>>,
    pub types: Table<TypeId, TypeNode>,
    pub methods: Table<MethodId, MethodNode>,
    pub queries: Table<QueryId, Query>,
    pub beans: Vec<Bean>,
    pub entries: Vec<Entry>,
    pub entities: Vec<Entity>,
    pub config: Vec<ConfigUse>,
    /// 메서드의 호출
    pub edges: Table<MethodId, Vec<Edge>>,
    /// 메서드를 부르는 메서드
    pub callers: Table<MethodId, Vec<MethodId>>,
    /// 쿼리를 부르는 메서드
    pub query_callers: Table<QueryId, Vec<MethodId>>,
    by_fqn: HashMap<String, TypeId>,
    /// 프로젝트 안의 타입 이름에 나오는 조각. 소스에 나오는 이름은 대부분 여기에 없어서 바로 넘어갈 수 있다
    known: HashMap<String, Known>,
    /// 부모 타입 → 구현 타입
    impls: HashMap<TypeId, Vec<TypeId>>,
    supers: Table<TypeId, Vec<RType>>,
    methods_of: Table<TypeId, Vec<MethodId>>,
    /// 메서드 이름의 번호. 이름이 같은 메서드를 찾을 때 글자 대신 견준다
    names: HashMap<String, u32>,
    name_of: Table<MethodId, u32>,
    query_by_key: HashMap<String, QueryId>,
    /// 타입 → `beans`에서의 자리
    bean_of: HashMap<TypeId, usize>,
    props: HashMap<String, String>,
    multi_module: bool,
}

/// `Outer.Inner`에서 `Outer`는 맨 앞, `Inner`는 안쪽
#[derive(Debug, Default, Clone, Copy)]
struct Known {
    inner: bool,
}

#[derive(Debug)]
pub struct TypeNode {
    pub file: FileId,
    /// 파일의 `types`에서의 자리
    pub decl: usize,
    pub fqn: String,
}

#[derive(Debug)]
pub struct MethodNode {
    pub ty: TypeId,
    /// 타입의 `methods`에서의 자리
    pub decl: usize,
    /// `패키지.타입#이름(인자 타입)`. 두 시점의 인덱스를 비교할 때 쓴다.
    pub key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Method(MethodId),
    Query(QueryId),
}

#[derive(Debug, Clone)]
pub struct Edge {
    pub to: Target,
    pub line: u32,
    /// 거짓이면 화면에 "확인 필요"로 표시한다.
    pub sure: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    MybatisXml,
    MybatisAnnotation,
    JpaQuery,
    JpaMethodName,
    JpaInherited,
    /// JPA가 아닌 Spring Data(MongoDB, Elasticsearch 등)
    SpringData,
    MybatisPlus,
    Jdbc,
    Querydsl,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Origin::MybatisXml | Origin::MybatisAnnotation => "MyBatis",
            Origin::MybatisPlus => "MyBatis-Plus",
            Origin::SpringData => "Spring Data",
            Origin::JpaQuery | Origin::JpaMethodName | Origin::JpaInherited => "JPA",
            Origin::Jdbc => "JDBC",
            Origin::Querydsl => "QueryDSL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Query {
    pub key: String,
    /// `OrderMapper.insert`
    pub name: String,
    pub origin: Origin,
    pub file: FileId,
    pub line: u32,
    pub end_line: u32,
    pub write: bool,
    pub tables: Vec<String>,
    pub sql: String,
    pub fp: u64,
    /// 정적 분석으로 확정할 수 없는 이유
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Note {
    /// 조건에 따라 SQL이 달라진다
    DynamicSql(Vec<String>),
    /// `${}` 문자열 치환. 값이 그대로 SQL이 된다
    Substitution(Vec<String>),
    /// 찾지 못한 `<include>`
    MissingInclude(Vec<String>),
    /// 문자열을 이어 붙여 만든 SQL
    BuiltString,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BeanKind {
    Controller,
    Service,
    Repository,
    Component,
    Configuration,
    Mapper,
    Method,
}

#[derive(Debug)]
pub struct Bean {
    pub name: String,
    pub kind: BeanKind,
    pub ty: TypeId,
    /// `@Bean` 메서드면 그 메서드
    pub method: Option<MethodId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Http,
    /// 여러 요청에 공통으로 걸리는 필터, 인터셉터, AOP, 예외 처리
    Common,
    Graphql,
    Message,
    Event,
    Schedule,
    Startup,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub kind: EntryKind,
    pub method: MethodId,
    /// `GET /orders/{id}`, `@Scheduled cron=…`
    pub label: String,
}

#[derive(Debug)]
pub struct Entity {
    pub ty: TypeId,
    pub name: String,
    pub table: String,
    /// 이름 규칙으로 짐작한 테이블 이름
    pub inferred: bool,
    pub jpa: bool,
}

#[derive(Debug)]
pub struct ConfigUse {
    pub key: String,
    /// `@ConfigurationProperties`처럼 앞부분만 가리키는가
    pub prefix: bool,
    pub ty: TypeId,
    /// `@Value`가 붙은 필드. 이 필드를 쓰는 메서드만 영향을 받는다.
    pub field: Option<String>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tx {
    pub read_only: bool,
    pub propagation: Option<String>,
    /// 메서드에 직접 붙었는가(아니면 클래스에서 물려받음)
    pub on_method: bool,
}

impl Tx {
    pub fn label(&self) -> String {
        let mut a = vec![];
        if self.read_only {
            a.push("readOnly".to_string());
        }
        a.extend(self.propagation.clone());
        if a.is_empty() { "@Transactional".into() } else { format!("@Transactional({})", a.join(", ")) }
    }
}

/// 프로젝트 안의 타입이면 `id`가 있다.
#[derive(Debug, Clone, Default)]
pub struct RType {
    pub name: String,
    pub id: Option<TypeId>,
    pub args: Vec<RType>,
}

impl RType {
    fn simple(&self) -> &str {
        self.name.rsplit('.').next().unwrap_or(&self.name)
    }
}

const JPA_BASE: &[&str] = &[
    "Repository",
    "CrudRepository",
    "ListCrudRepository",
    "PagingAndSortingRepository",
    "ListPagingAndSortingRepository",
    "JpaRepository",
    "JpaRepositoryImplementation",
    "MongoRepository",
    "ReactiveCrudRepository",
    "ReactiveMongoRepository",
    "R2dbcRepository",
    "CoroutineCrudRepository",
    "CoroutineSortingRepository",
    "RevisionRepository",
    "ElasticsearchRepository",
    "ReactiveElasticsearchRepository",
    "KeyValueRepository",
    "CassandraRepository",
    "Neo4jRepository",
];
const PLUS_BASE: &[&str] = &["BaseMapper", "MySqlMapper", "MPJBaseMapper"];
const SQL_TEMPLATES: &[&str] = &[
    "EntityManager",
    "JdbcTemplate",
    "NamedParameterJdbcTemplate",
    "JdbcClient",
    "JdbcOperations",
    "NamedParameterJdbcOperations",
    "DatabaseClient",
];
const HTTP: &[(&str, &str)] = &[
    ("GetMapping", "GET"),
    ("PostMapping", "POST"),
    ("PutMapping", "PUT"),
    ("DeleteMapping", "DELETE"),
    ("PatchMapping", "PATCH"),
];
const LISTENERS: &[(&str, &[&str])] = &[
    ("KafkaListener", &["topics", "topicPattern", "id"]),
    ("KafkaHandler", &[]),
    ("RabbitListener", &["queues", "bindings"]),
    ("RabbitHandler", &[]),
    ("JmsListener", &["destination"]),
    ("SqsListener", &["value", "queueNames"]),
    ("StreamListener", &["value"]),
    ("RedisListener", &["value"]),
    ("MessageMapping", &["value"]),
];

fn is_write_name(n: &str) -> bool {
    ["save", "delete", "remove", "insert", "update", "persist", "merge", "flush"].iter().any(|p| n.starts_with(p))
}

fn is_write_sql(s: &str) -> bool {
    let w = s.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    matches!(w.as_str(), "insert" | "update" | "delete" | "merge" | "replace" | "truncate" | "upsert")
}

/// `OrderItem` → `order_item` (Spring Boot 기본 이름 규칙)
fn snake(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, ch) in c.iter().enumerate() {
        if ch.is_uppercase() {
            // Spring은 소문자 뒤에 대문자가 올 때만 밑줄을 넣는다.
            if i > 0 && c[i - 1].is_lowercase() && c.get(i + 1).is_some_and(|n| n.is_lowercase()) {
                out.push('_');
            }
            out.extend(ch.to_lowercase());
        } else {
            out.push(*ch);
        }
    }
    out
}

fn bean_name(simple: &str) -> String {
    let c: Vec<char> = simple.chars().collect();
    if c.len() > 1 && c[0].is_uppercase() && c[1].is_uppercase() {
        return simple.to_string();
    }
    let mut it = simple.chars();
    it.next().map(|f| f.to_lowercase().chain(it).collect()).unwrap_or_default()
}

/// 설정 키의 느슨한 비교용 이름
pub fn relaxed(k: &str) -> String {
    k.to_ascii_lowercase().chars().filter(|c| !matches!(c, '-' | '_')).collect()
}

impl Index {
    pub fn build(p: &Project) -> Self {
        Self::from_files(p.files.clone())
    }

    pub fn from_files(files: Vec<Arc<FileFacts>>) -> Self {
        let mut ix = Index { files: files.into(), ..Default::default() };
        ix.collect();
        ix.link_types();
        ix.find_beans();
        ix.find_entities();
        ix.find_queries();
        ix.find_entries();
        ix.link_calls();
        ix.find_config();
        ix
    }

    // ── 조회 ────────────────────────────────────────────────

    pub fn src(&self, file: FileId) -> &SourceFacts {
        self.files[file].source()
    }

    pub fn ty(&self, t: TypeId) -> &TypeDecl {
        &self.src(self.types[t].file).types[self.types[t].decl]
    }

    pub fn method(&self, m: MethodId) -> &MethodDecl {
        &self.ty(self.methods[m].ty).methods[self.methods[m].decl]
    }

    pub fn type_path(&self, t: TypeId) -> &str {
        &self.files[self.types[t].file].path
    }

    pub fn method_path(&self, m: MethodId) -> &str {
        self.type_path(self.methods[m].ty)
    }

    /// 모듈이 둘 이상일 때만 모듈 이름을 돌려준다.
    pub fn module(&self, m: MethodId) -> Option<&str> {
        self.multi_module.then(|| crate::project::module_of(self.method_path(m))).filter(|m| !m.is_empty())
    }

    /// `OrderService.create`
    pub fn method_name(&self, m: MethodId) -> String {
        let t = self.methods[m].ty;
        let n = &self.method(m).name;
        let ty = self.ty(t).name.trim_end_matches(".Companion");
        if n == "<init>" { format!("{ty}()") } else { format!("{ty}.{n}") }
    }

    pub fn method_by_key(&self) -> HashMap<&str, MethodId> {
        self.methods.pairs().map(|(i, m)| (m.key.as_str(), i)).collect()
    }

    pub fn methods_in(&self, t: TypeId) -> &[MethodId] {
        &self.methods_of[t]
    }

    /// 이 메서드와, 이것이 구현하는 부모의 선언. 애너테이션이 부모에 있을 수도 있다
    pub fn declarations(&self, m: MethodId) -> Vec<MethodId> {
        let (t, d) = (self.methods[m].ty, self.method(m));
        let same = |x: &&MethodId| {
            let o = self.method(**x);
            o.name == d.name && o.params.len() == d.params.len()
        };
        let ups = self.supers[t].iter().filter_map(|s| s.id).flat_map(|u| &self.methods_of[u]);
        std::iter::once(m).chain(ups.filter(same).copied()).collect()
    }

    /// 프로젝트 안의 부모 타입
    pub fn parents(&self, t: TypeId) -> impl Iterator<Item = TypeId> + '_ {
        self.supers[t].iter().filter_map(|s| s.id)
    }

    pub fn type_by_fqn(&self, f: &str) -> Option<TypeId> {
        self.by_fqn.get(f).copied()
    }

    pub fn bean(&self, ty: TypeId) -> Option<&Bean> {
        self.bean_of.get(&ty).map(|b| &self.beans[*b])
    }

    pub fn entity(&self, ty: TypeId) -> Option<&Entity> {
        self.entities.iter().find(|e| e.ty == ty)
    }

    /// 애너테이션을 찾는다. 프로젝트가 만든 합성 애너테이션도 펼쳐 본다.
    fn ann<'a>(&'a self, anns: &'a [Annotation], file: FileId, name: &str) -> Option<&'a Annotation> {
        self.ann_depth(anns, file, name, 0)
    }

    /// 타입에 이 애너테이션이 붙었는가. 합성 애너테이션도 펼쳐 본다.
    pub fn annotated(&self, ty: TypeId, name: &str) -> bool {
        self.ann(&self.ty(ty).annotations, self.types[ty].file, name).is_some()
    }

    fn ann_depth<'a>(&'a self, anns: &'a [Annotation], file: FileId, name: &str, d: usize) -> Option<&'a Annotation> {
        anns.iter().find(|a| a.is(name)).or_else(|| {
            if d >= 3 {
                return None;
            }
            anns.iter().find_map(|a| {
                let t = self.resolve(file, "", &a.name)?;
                let decl = self.ty(t);
                (decl.kind == TypeKind::Annotation)
                    .then(|| self.ann_depth(&decl.annotations, self.types[t].file, name, d + 1))
                    .flatten()
            })
        })
    }

    // ── 1. 모으기 ───────────────────────────────────────────

    fn collect(&mut self) {
        let files = self.files.clone();
        for (file, f) in files.pairs() {
            match &f.data {
                FileData::Source(_, s) if !f.is_test => {
                    for (decl, t) in s.types.iter().enumerate() {
                        let fqn =
                            if s.package.is_empty() { t.name.clone() } else { format!("{}.{}", s.package, t.name) };
                        let ty = self.types.push(TypeNode { file, decl, fqn: fqn.clone() });
                        for (i, part) in t.name.split('.').enumerate() {
                            match self.known.get_mut(part) {
                                Some(k) => k.inner |= i > 0,
                                None => drop(self.known.insert(part.into(), Known { inner: i > 0 })),
                            }
                        }
                        let mut own = vec![];
                        for (decl, m) in t.methods.iter().enumerate() {
                            let args: Vec<_> = m
                                .params
                                .iter()
                                .map(|p| p.ty.as_ref().map(|t| t.display()).unwrap_or_default())
                                .collect();
                            let next = self.names.len() as u32;
                            let name = match self.names.get(&m.name) {
                                Some(n) => *n,
                                None => *self.names.entry(m.name.clone()).or_insert(next),
                            };
                            self.name_of.push(name);
                            let key = format!("{fqn}#{}({})", m.name, args.join(","));
                            own.push(self.methods.push(MethodNode { ty, decl, key }));
                        }
                        self.methods_of.push(own);
                        self.by_fqn.entry(fqn).or_insert(ty);
                    }
                }
                FileData::Config(c) if !f.is_test => {
                    for e in c {
                        // 프로필이 없는 값을 우선한다.
                        if e.profile.is_none() {
                            self.props.insert(relaxed(&e.key), e.value.clone());
                        } else {
                            self.props.entry(relaxed(&e.key)).or_insert_with(|| e.value.clone());
                        }
                    }
                }
                _ => {}
            }
        }
        let mut modules = self.types.iter().map(|t| crate::project::module_of(&self.files[t.file].path));
        let first = modules.next();
        self.multi_module = modules.any(|m| Some(m) != first);
        self.edges = self.methods.iter().map(|_| vec![]).collect();
        self.callers = self.methods.iter().map(|_| vec![]).collect();
    }

    // ── 2. 타입 연결 ────────────────────────────────────────

    /// 소스에 적힌 이름이 가리키는 프로젝트 안의 타입. 짐작하지 않는다.
    pub fn resolve(&self, file: FileId, outer: &str, name: &str) -> Option<TypeId> {
        let s = self.src(file);
        let (head, tail) = name.split_at(name.find('.').unwrap_or(name.len()));
        let known = self.known.get(head);
        // `String`, `List`처럼 프로젝트에 없는 이름이 대부분이다. 별명으로 가져온 이름만 소스마다 다르다.
        let named = |i: &&Import| !i.wildcard && !i.is_static && i.is(head);
        if known.is_none() && !s.imports.iter().any(|i| i.alias.is_some() && named(&i)) {
            return if tail.is_empty() { None } else { self.by_fqn.get(name).copied() };
        }
        let mut key = String::with_capacity(s.package.len() + outer.len() + name.len() + 2);
        let mut get = |parts: [&str; 3]| {
            key.clear();
            for p in parts.into_iter().filter(|p| !p.is_empty()) {
                if !key.is_empty() && !p.starts_with('.') {
                    key.push('.');
                }
                key.push_str(p);
            }
            self.by_fqn.get(&key).copied()
        };

        if known.is_some_and(|k| k.inner) {
            let mut o = outer;
            while !o.is_empty() {
                if let Some(t) = get([&s.package, o, name]) {
                    return Some(t);
                }
                o = o.rsplit_once('.').map_or("", |(p, _)| p);
            }
        }
        if let Some(i) = s.imports.iter().find(named) {
            return get([&i.path, tail, ""]);
        }
        get([&s.package, name, ""])
            .or_else(|| s.imports.iter().filter(|i| i.wildcard && !i.is_static).find_map(|i| get([&i.path, name, ""])))
            .or_else(|| if tail.is_empty() { None } else { get([name, "", ""]) })
    }

    fn rtype(&self, ty: TypeId, t: &TypeRef, subst: &HashMap<String, RType>) -> RType {
        if t.args.is_empty()
            && let Some(r) = subst.get(&t.name)
        {
            return r.clone();
        }
        RType {
            name: t.name.clone(),
            id: self.resolve(self.types[ty].file, &self.ty(ty).name, &t.name),
            args: t.args.iter().map(|a| self.rtype(ty, a, subst)).collect(),
        }
    }

    fn link_types(&mut self) {
        let mut all = Table::default();
        for t in self.types.ids() {
            let mut out: Vec<RType> = vec![];
            let mut seen = HashSet::from([t]);
            let mut work: Vec<(TypeId, HashMap<String, RType>)> = vec![(t, HashMap::new())];
            while let Some((cur, subst)) = work.pop() {
                for s in &self.ty(cur).supers {
                    let r = self.rtype(cur, s, &subst);
                    if let Some(id) = r.id
                        && seen.insert(id)
                    {
                        let sub = self.ty(id).type_params.iter().cloned().zip(r.args.iter().cloned()).collect();
                        work.push((id, sub));
                    }
                    out.push(r);
                }
            }
            all.push(out);
        }
        for (t, s) in all.pairs() {
            let d = self.ty(t);
            if d.kind == TypeKind::Interface || d.is_abstract {
                continue;
            }
            for id in s.iter().filter_map(|r| r.id) {
                self.impls.entry(id).or_default().push(t);
            }
        }
        self.supers = all;
    }

    // ── 3. Bean, 엔티티 ─────────────────────────────────────

    fn find_beans(&mut self) {
        // XML의 namespace와 같은 인터페이스는 @Mapper가 없어도(@MapperScan) 매퍼다.
        let ns: HashSet<&str> = self
            .files
            .iter()
            .filter_map(|f| match &f.data {
                FileData::Mapper(m) if !f.is_test => Some(m.namespace.as_str()),
                _ => None,
            })
            .collect();
        let mut out = vec![];
        for t in self.types.ids() {
            let d = self.ty(t);
            let file = self.types[t].file;
            if d.kind == TypeKind::Annotation {
                continue;
            }
            let has = |n: &str| self.ann(&d.annotations, file, n);
            let kinds = [
                ("RestController", BeanKind::Controller),
                ("Controller", BeanKind::Controller),
                ("ControllerAdvice", BeanKind::Component),
                ("RestControllerAdvice", BeanKind::Component),
                ("Service", BeanKind::Service),
                ("Repository", BeanKind::Repository),
                ("Configuration", BeanKind::Configuration),
                ("SpringBootApplication", BeanKind::Configuration),
                ("Mapper", BeanKind::Mapper),
                ("Component", BeanKind::Component),
                ("ConfigurationProperties", BeanKind::Component),
            ];
            let found = kinds.iter().find_map(|(n, k)| has(n).map(|a| (*k, a)));
            let is_iface = d.kind == TypeKind::Interface;
            let repo = is_iface && self.supers[t].iter().any(|s| JPA_BASE.contains(&s.simple()));
            let mapper = is_iface
                && (ns.contains(self.types[t].fqn.as_str())
                    || self.supers[t].iter().any(|s| PLUS_BASE.contains(&s.simple()) && s.id.is_none()));
            // MapStruct의 @Mapper는 Bean이 아니라 변환기다.
            let mapstruct = found.is_some_and(|(k, _)| k == BeanKind::Mapper)
                && self.src(file).imports.iter().any(|i| i.path.starts_with("org.mapstruct"));
            let (kind, name) = if repo {
                (BeanKind::Repository, None)
            } else if mapper {
                (BeanKind::Mapper, None)
            } else if let Some((k, a)) = found.filter(|_| !mapstruct) {
                if is_iface && !matches!(k, BeanKind::Mapper) {
                    continue;
                }
                let explicit = d.annotations.iter().any(|x| x.simple() == a.simple());
                (k, a.arg("value").filter(|_| explicit).and_then(|e| self.eval(t, e, 0)))
            } else {
                continue;
            };
            let simple = d.name.rsplit('.').next().unwrap_or(&d.name);
            let name = name.filter(|n| !n.is_empty()).unwrap_or_else(|| bean_name(simple));
            out.push(Bean { name, kind, ty: t, method: None });
        }
        for m in self.methods.ids() {
            let t = self.methods[m].ty;
            let d = self.method(m);
            if let Some(a) = d.annotations.iter().find(|a| a.simple() == "Bean") {
                let name = a.arg("name").or(a.arg("value")).and_then(|e| self.eval_list(t, e).into_iter().next());
                let ret = d.ret.as_ref().map(|r| self.rtype(t, r, &HashMap::new())).and_then(|r| r.id);
                out.push(Bean {
                    name: name.unwrap_or_else(|| d.name.clone()),
                    kind: BeanKind::Method,
                    ty: ret.unwrap_or(t),
                    method: Some(m),
                });
            }
        }
        for (i, b) in out.iter().enumerate() {
            if b.method.is_none() {
                self.bean_of.insert(b.ty, i);
            }
        }
        self.beans = out;
    }

    fn find_entities(&mut self) {
        let mut out = vec![];
        for t in self.types.ids() {
            let d = self.ty(t);
            let a = |n: &str| d.annotations.iter().find(|a| a.simple() == n);
            let Some(e) = a("Entity").or(a("TableName")).or(a("Table")).or(a("Document")) else { continue };
            let simple = d.name.rsplit('.').next().unwrap_or(&d.name).to_string();
            let name = e.arg("name").filter(|_| e.simple() == "Entity").and_then(|x| self.eval(t, x, 0));
            let table = a("Table")
                .and_then(|x| x.arg("name").or(x.arg("value")))
                .or_else(|| a("TableName").and_then(|x| x.arg("value")))
                .or_else(|| a("Document").and_then(|x| x.arg("value").or(x.arg("collection"))))
                .and_then(|x| self.eval(t, x, 0));
            out.push(Entity {
                ty: t,
                inferred: table.is_none(),
                jpa: e.simple() == "Entity",
                table: table.unwrap_or_else(|| snake(name.as_deref().unwrap_or(&simple))),
                name: name.unwrap_or(simple),
            });
        }
        self.entities = out;
    }

    // ── 4. 쿼리 ─────────────────────────────────────────────

    fn add_query(&mut self, q: Query) -> QueryId {
        if let Some(i) = self.query_by_key.get(&q.key) {
            return *i;
        }
        let key = q.key.clone();
        let id = self.queries.push(q);
        self.query_callers.push(vec![]);
        self.query_by_key.insert(key, id);
        id
    }

    fn edge(&mut self, from: MethodId, to: Target, line: u32, sure: bool) {
        if let Some(e) = self.edges[from].iter_mut().find(|e| e.to == to) {
            e.sure |= sure;
            return;
        }
        self.edges[from].push(Edge { to, line, sure });
        match to {
            Target::Method(m) => self.callers[m].push(from),
            Target::Query(q) => self.query_callers[q].push(from),
        }
    }

    /// JPQL의 엔티티 이름을 테이블로 바꾼다. `o.items` 같은 경로는 뺀다.
    fn entity_tables(&self, jpql: &str) -> Vec<String> {
        sql::tables(jpql)
            .into_iter()
            .filter_map(|n| match self.entities.iter().find(|e| e.name == n || self.types[e.ty].fqn == n) {
                Some(e) => Some(e.table.clone()),
                None => (!n.contains('.')).then_some(n),
            })
            .collect()
    }

    fn find_queries(&mut self) {
        let files = self.files.clone();
        // 다른 매퍼의 조각: `namespace.id`
        let mut frags: HashMap<String, &mybatis::Statement> = HashMap::new();
        for f in files.iter() {
            if let FileData::Mapper(m) = &f.data {
                for s in &m.fragments {
                    frags.insert(format!("{}.{}", m.namespace, s.id), s);
                }
            }
        }
        for (file, f) in files.pairs() {
            let FileData::Mapper(m) = &f.data else { continue };
            if f.is_test {
                continue;
            }
            let ty = self.by_fqn.get(&m.namespace).copied();
            for s in &m.statements {
                let r = m.sql(s, &|id| frags.get(id).copied());
                let mut notes = vec![];
                if !r.dynamic.is_empty() {
                    let mut d = r.dynamic.clone();
                    d.sort();
                    d.dedup();
                    notes.push(Note::DynamicSql(d));
                }
                if !r.substitutions.is_empty() {
                    notes.push(Note::Substitution(r.substitutions.clone()));
                }
                if !r.missing.is_empty() {
                    notes.push(Note::MissingInclude(r.missing.clone()));
                }
                let short = m.namespace.rsplit('.').next().unwrap_or("");
                let mut fps = vec![s.fp];
                fps.extend(&r.fragments);
                let fps: Vec<String> = fps.iter().map(u64::to_string).collect();
                let mut key = if m.namespace.is_empty() { s.id.clone() } else { format!("{}.{}", m.namespace, s.id) };
                if let Some(db) = &s.database_id {
                    key = format!("{key}@{db}");
                }
                let q = self.add_query(Query {
                    key,
                    name: if short.is_empty() { s.id.clone() } else { format!("{short}.{}", s.id) },
                    origin: Origin::MybatisXml,
                    file,
                    line: s.line,
                    end_line: s.end_line,
                    write: s.kind != "select",
                    tables: sql::tables(&r.text),
                    sql: tidy(&r.text),
                    fp: fingerprint(fps.iter().map(String::as_str)),
                    notes,
                });
                if let Some(t) = ty {
                    for m in self.methods_of[t].clone() {
                        if self.method(m).name == s.id {
                            let l = self.method(m).line;
                            self.edge(m, Target::Query(q), l, true);
                        }
                    }
                }
            }
        }
        // 애너테이션 SQL과 Spring Data 메서드
        for t in self.types.ids() {
            let entity = self.repo_entity(t);
            let is_mapper = self.bean(t).is_some_and(|b| b.kind == BeanKind::Mapper);
            if entity.is_none() && !is_mapper {
                continue;
            }
            let table = entity.as_ref().map(|(e, _)| self.table_of(e));
            for m in self.methods_of[t].clone() {
                let d = self.method(m);
                let key = format!("{}!sql", self.methods[m].key);
                let base = Query {
                    key,
                    name: self.method_name(m),
                    origin: Origin::JpaQuery,
                    file: self.types[t].file,
                    line: d.line,
                    end_line: d.end_line,
                    write: false,
                    tables: vec![],
                    sql: String::new(),
                    fp: d.fp,
                    notes: vec![],
                };
                let q = if let Some(a) = d.annotations.iter().find(|a| a.simple() == "Query") {
                    let native = a
                        .arg("nativeQuery")
                        .is_some_and(|e| *e == Expr::Ref("true".into()) || *e == Expr::Other("true".into()));
                    let (text, exact) = a
                        .arg("value")
                        .or(a.arg("nativeQuery").and(None))
                        .map(|e| self.eval_lossy(t, e))
                        .unwrap_or_default();
                    let mut tables = if native { sql::tables(&text) } else { self.entity_tables(&text) };
                    // `#{#entityName}`은 이 저장소의 엔티티다.
                    if text.contains("#entityName") || (tables.is_empty() && !text.is_empty()) {
                        tables.extend(table.clone());
                    }
                    Query {
                        write: is_write_sql(&text),
                        tables,
                        sql: tidy(&text),
                        notes: if exact { vec![] } else { vec![Note::BuiltString] },
                        ..base
                    }
                } else if let Some(a) = d
                    .annotations
                    .iter()
                    .find(|a| is_mapper && matches!(a.simple(), "Select" | "Insert" | "Update" | "Delete"))
                {
                    let (text, exact) = a.arg("value").map(|e| self.eval_lossy(t, e)).unwrap_or_default();
                    let script = text.contains("<script>");
                    let clean = if script { strip_tags(&text) } else { text };
                    let subs = sql::substitutions(&clean);
                    let mut notes = vec![];
                    if script {
                        notes.push(Note::DynamicSql(vec!["script".into()]));
                    }
                    if !subs.is_empty() {
                        notes.push(Note::Substitution(subs));
                    }
                    if !exact {
                        notes.push(Note::BuiltString);
                    }
                    Query {
                        origin: Origin::MybatisAnnotation,
                        write: a.simple() != "Select",
                        tables: sql::tables(&clean),
                        sql: tidy(&clean),
                        notes,
                        ..base
                    }
                } else if let Some(p) = d.annotations.iter().find(|a| is_mapper && a.simple().ends_with("Provider")) {
                    Query {
                        origin: Origin::MybatisAnnotation,
                        write: !p.simple().starts_with("Select"),
                        notes: vec![Note::BuiltString],
                        ..base
                    }
                } else if let (Some((_, false)), false) = (&entity, d.has_body) {
                    // 사용자 정의 조각(`…Custom`)은 구현체가 따로 있으므로 이 인터페이스에 직접 선언된 것만 본다.
                    Query {
                        origin: if self.is_jpa(&entity) { Origin::JpaMethodName } else { Origin::SpringData },
                        write: is_write_name(&d.name),
                        tables: table.clone().into_iter().collect(),
                        ..base
                    }
                } else {
                    continue;
                };
                let l = q.line;
                let q = self.add_query(q);
                self.edge(m, Target::Query(q), l, true);
            }
        }
    }

    /// Spring Data 저장소면 (엔티티, MyBatis-Plus인가)
    fn repo_entity(&self, t: TypeId) -> Option<(RType, bool)> {
        if self.ty(t).kind != TypeKind::Interface {
            return None;
        }
        self.supers[t].iter().filter(|s| s.id.is_none() && !s.args.is_empty()).find_map(|s| {
            if JPA_BASE.contains(&s.simple()) {
                Some((s.args[0].clone(), false))
            } else if PLUS_BASE.contains(&s.simple()) {
                Some((s.args[0].clone(), true))
            } else {
                None
            }
        })
    }

    /// 엔티티를 찾지 못하면(라이브러리에 있으면) JPA로 본다.
    fn is_jpa(&self, e: &Option<(RType, bool)>) -> bool {
        e.as_ref().and_then(|(e, _)| e.id).is_none_or(|t| self.entity(t).is_some_and(|e| e.jpa))
    }

    fn table_of(&self, e: &RType) -> String {
        e.id.and_then(|t| self.entity(t)).map(|e| e.table.clone()).unwrap_or_else(|| snake(e.simple()))
    }

    // ── 5. 진입점 ───────────────────────────────────────────

    fn find_entries(&mut self) {
        let mut out = vec![];
        for t in self.types.ids() {
            let d = self.ty(t);
            if d.kind == TypeKind::Annotation {
                continue;
            }
            let file = self.types[t].file;
            let bean = self.bean(t).map(|b| b.kind);
            let controller = bean == Some(BeanKind::Controller);
            // 매핑이 인터페이스에 있을 수도 있다(OpenAPI 생성 코드 등).
            let ups: Vec<TypeId> = std::iter::once(t).chain(self.supers[t].iter().filter_map(|s| s.id)).collect();
            let base = if controller {
                ups.iter()
                    .find_map(|u| {
                        self.ty(*u)
                            .annotations
                            .iter()
                            .find(|a| a.simple() == "RequestMapping")
                            .map(|a| self.paths(*u, a))
                    })
                    .unwrap_or_else(|| vec![String::new()])
            } else {
                vec![]
            };
            for &m in &self.methods_of[t] {
                let md = self.method(m);
                if controller {
                    let found = ups.iter().find_map(|u| {
                        self.methods_of[*u]
                            .iter()
                            .filter(|x| {
                                let o = self.method(**x);
                                o.name == md.name && o.params.len() == md.params.len()
                            })
                            .find_map(|x| self.mapping(*u, &self.method(*x).annotations))
                    });
                    if let Some((verbs, paths)) = found {
                        for b in &base {
                            for p in &paths {
                                for v in &verbs {
                                    out.push(Entry {
                                        kind: EntryKind::Http,
                                        method: m,
                                        label: format!("{v} {}", join(b, p)),
                                    });
                                }
                            }
                        }
                        continue;
                    }
                }
                let up = |names: &[&str]| self.supers[t].iter().any(|s| names.contains(&s.simple()));
                let common = match md.name.as_str() {
                    "doFilterInternal" | "doFilter" => up(&["OncePerRequestFilter", "GenericFilterBean", "Filter"]),
                    "filter" => up(&["WebFilter", "GlobalFilter"]),
                    "preHandle" | "postHandle" | "afterCompletion" => {
                        up(&["HandlerInterceptor", "HandlerInterceptorAdapter"])
                    }
                    _ => false,
                };
                let advice = d.annotations.iter().any(|a| a.simple() == "Aspect").then(|| {
                    md.annotations.iter().find(|a| {
                        matches!(a.simple(), "Around" | "Before" | "After" | "AfterReturning" | "AfterThrowing")
                    })
                });
                let handler = md.annotations.iter().find(|a| a.simple() == "ExceptionHandler");
                if common {
                    out.push(Entry { kind: EntryKind::Common, method: m, label: self.method_name(m) });
                }
                if let Some(a) = advice.flatten().or(handler) {
                    let what = a.arg("value").or(a.arg("pointcut")).map(|e| self.eval_list(t, e).join(", "));
                    out.push(Entry {
                        kind: EntryKind::Common,
                        method: m,
                        label: format!("@{} {}", a.simple(), what.unwrap_or_else(|| self.method_name(m))),
                    });
                }
                if bean.is_none() {
                    continue;
                }
                for (n, args) in LISTENERS {
                    if let Some(a) = self.ann(&md.annotations, file, n) {
                        let what = args
                            .iter()
                            .find_map(|k| a.arg(k))
                            .map(|e| self.eval_list(t, e).join(", "))
                            .unwrap_or_default();
                        out.push(Entry {
                            kind: EntryKind::Message,
                            method: m,
                            label: format!("@{n} {what}").trim().into(),
                        });
                    }
                }
                for n in ["QueryMapping", "MutationMapping", "SubscriptionMapping", "SchemaMapping", "BatchMapping"] {
                    if let Some(a) = self.ann(&md.annotations, file, n) {
                        let what = a.arg("value").or(a.arg("field")).or(a.arg("name")).and_then(|e| self.eval(t, e, 0));
                        out.push(Entry {
                            kind: EntryKind::Graphql,
                            method: m,
                            label: format!(
                                "{} {}",
                                n.trim_end_matches("Mapping"),
                                what.unwrap_or_else(|| md.name.clone())
                            ),
                        });
                    }
                }
                for n in ["EventListener", "TransactionalEventListener", "ApplicationModuleListener"] {
                    if md.annotations.iter().any(|a| a.simple() == n) {
                        let ev = md.params.first().and_then(|p| p.ty.as_ref()).map(|t| t.display()).unwrap_or_default();
                        out.push(Entry {
                            kind: EntryKind::Event,
                            method: m,
                            label: format!("@{n} {ev}").trim().into(),
                        });
                    }
                }
                if let Some(a) = self.ann(&md.annotations, file, "Scheduled") {
                    let what: Vec<_> = a
                        .args
                        .iter()
                        .map(|(k, e)| format!("{k}={}", self.eval(t, e, 0).unwrap_or_else(|| self.eval_lossy(t, e).0)))
                        .collect();
                    out.push(Entry {
                        kind: EntryKind::Schedule,
                        method: m,
                        label: format!("@Scheduled {}", what.join(", ")),
                    });
                }
                let runner = md.name == "run"
                    && self.supers[t].iter().any(|s| matches!(s.simple(), "CommandLineRunner" | "ApplicationRunner"));
                if runner || md.annotations.iter().any(|a| a.simple() == "PostConstruct") {
                    out.push(Entry { kind: EntryKind::Startup, method: m, label: self.method_name(m) });
                }
            }
        }
        out.sort_by(|a, b| (a.kind, path_of(&a.label), &a.label).cmp(&(b.kind, path_of(&b.label), &b.label)));
        self.entries = out;
    }

    fn mapping(&self, t: TypeId, anns: &[Annotation]) -> Option<(Vec<String>, Vec<String>)> {
        let file = self.types[t].file;
        for (n, verb) in HTTP {
            if let Some(a) = self.ann(anns, file, n) {
                return Some((vec![verb.to_string()], self.paths(t, a)));
            }
        }
        let a = self.ann(anns, file, "RequestMapping")?;
        let verbs: Vec<String> = match a.arg("method") {
            Some(Expr::List(l)) => l.iter().map(last_name).collect(),
            Some(e) => vec![last_name(e)],
            None => vec!["ANY".into()],
        };
        Some((verbs, self.paths(t, a)))
    }

    fn paths(&self, t: TypeId, a: &Annotation) -> Vec<String> {
        let v = a.arg("value").or(a.arg("path")).map(|e| self.eval_list(t, e)).unwrap_or_default();
        if v.is_empty() { vec![String::new()] } else { v }
    }

    // ── 6. 호출 연결 ────────────────────────────────────────

    fn link_calls(&mut self) {
        for m in self.methods.ids() {
            let t = self.methods[m].ty;
            let file = self.types[t].file;
            let querydsl = self.src(file).imports.iter().any(|i| i.path.starts_with("com.querydsl"));
            // 사실은 `Arc`로 나눠 쓴다. 인덱스를 고치는 동안에도 베끼지 않고 읽는다.
            let facts = self.files[file].clone();
            let calls = &facts.source().types[self.types[t].decl].methods[self.methods[m].decl].calls;
            let mut dsl: BTreeSet<String> = BTreeSet::new();
            let mut dsl_line = 0;
            for c in calls {
                // 문자열로 부르는 MyBatis/iBATIS: `selectList("order.find", …)`
                if let Some(id) =
                    c.arg0.as_ref().and_then(|e| self.eval(t, e, 0)).filter(|s| !s.contains(char::is_whitespace))
                    && let Some(q) = self.query_by_key.get(&id).copied()
                    && self.queries[q].origin == Origin::MybatisXml
                {
                    self.edge(m, Target::Query(q), c.line, true);
                    continue;
                }
                if querydsl
                    && matches!(
                        c.name.as_str(),
                        "selectFrom"
                            | "from"
                            | "update"
                            | "delete"
                            | "insert"
                            | "join"
                            | "leftJoin"
                            | "innerJoin"
                            | "rightJoin"
                    )
                    && let Some(Expr::Ref(r)) = &c.arg0
                    && let Some(table) = self.querydsl_table(m, r)
                {
                    dsl.insert(table);
                    dsl_line = if dsl_line == 0 { c.line } else { dsl_line };
                    continue;
                }
                self.link_call(m, c);
            }
            if !dsl.is_empty() {
                let d = self.method(m);
                let write =
                    calls.iter().any(|c| matches!(c.name.as_str(), "update" | "delete" | "insert") && c.arg0.is_some());
                let q = Query {
                    key: format!("{}!dsl", self.methods[m].key),
                    name: self.method_name(m),
                    origin: Origin::Querydsl,
                    file,
                    line: dsl_line,
                    end_line: d.end_line,
                    write,
                    tables: dsl.into_iter().collect(),
                    sql: String::new(),
                    fp: d.fp,
                    notes: vec![],
                };
                let q = self.add_query(q);
                self.edge(m, Target::Query(q), dsl_line, true);
            }
        }
    }

    /// `QOrder.order`, 정적 import한 `order`, 지역 변수 `o` → 테이블
    fn querydsl_table(&self, m: MethodId, r: &str) -> Option<String> {
        let t = self.methods[m].ty;
        let head = r.split('.').next().unwrap_or(r);
        let q = if head.starts_with('Q') && r.contains('.') {
            head.to_string()
        } else if let Some(l) = self.method(m).locals.iter().find(|l| l.name == head) {
            match (&l.ty, &l.init) {
                (Some(t), _) => t.simple().to_string(),
                (None, Some(Recv::Path(p))) => p.first()?.clone(),
                (None, Some(Recv::New(t))) => t.simple().to_string(),
                _ => return None,
            }
        } else if let Some(f) = self.ty(t).fields.iter().find(|f| f.name == head) {
            f.ty.as_ref()?.simple().to_string()
        } else {
            let i = self.src(self.types[t].file).imports.iter().find(|i| i.path.rsplit('.').next() == Some(head))?;
            i.path.rsplit('.').nth(1)?.to_string()
        };
        let name = q.strip_prefix('Q')?;
        self.entities.iter().find(|e| self.ty(e.ty).name == name).map(|e| e.table.clone())
    }

    fn link_call(&mut self, m: MethodId, c: &Call) {
        let Some(rt) = self.recv_type(m, &c.recv, 0) else { return };
        let Some(t) = rt.id else {
            if SQL_TEMPLATES.contains(&rt.simple())
                && let Some(e) = &c.arg0
            {
                let (text, exact) = self.eval_lossy(self.methods[m].ty, e);
                let native = rt.simple() != "EntityManager" || c.name == "createNativeQuery";
                let tables = if native { sql::tables(&text) } else { self.entity_tables(&text) };
                if !tables.is_empty() {
                    let q = Query {
                        key: format!("{}!{}", self.methods[m].key, fingerprint([text.as_str()])),
                        name: format!("{}.{}", rt.simple(), c.name),
                        origin: if rt.simple() == "EntityManager" { Origin::JpaQuery } else { Origin::Jdbc },
                        file: self.types[self.methods[m].ty].file,
                        line: c.line,
                        end_line: c.line,
                        write: is_write_sql(&text),
                        tables,
                        fp: fingerprint([text.as_str()]),
                        sql: tidy(&text),
                        notes: if exact { vec![] } else { vec![Note::BuiltString] },
                    };
                    let q = self.add_query(q);
                    self.edge(m, Target::Query(q), c.line, true);
                }
            }
            return;
        };
        let found = self.find_methods(t, &c.name, c.argc);
        if found.is_empty() {
            // `save`, `findById`처럼 물려받은 메서드
            if let Some((e, plus)) = self.repo_entity(t) {
                let d = self.ty(t);
                let q = Query {
                    key: format!("{}#{}!inherited", self.types[t].fqn, c.name),
                    name: format!("{}.{}", d.name, c.name),
                    origin: match plus {
                        true => Origin::MybatisPlus,
                        false if self.is_jpa(&Some((e.clone(), false))) => Origin::JpaInherited,
                        false => Origin::SpringData,
                    },
                    file: self.types[t].file,
                    line: d.line,
                    end_line: d.line,
                    write: is_write_name(&c.name),
                    tables: vec![self.table_of(&e)],
                    sql: String::new(),
                    fp: 0,
                    notes: vec![],
                };
                let q = self.add_query(q);
                self.edge(m, Target::Query(q), c.line, true);
            }
            return;
        }
        // 인자 수가 같은 오버로드가 여럿이면 타입을 보지 않고는 고를 수 없다.
        let ambiguous = found.len() > 1;
        for f in found {
            if self.method(f).has_body || !self.edges[f].is_empty() {
                self.edge(m, Target::Method(f), c.line, !ambiguous);
                continue;
            }
            let owner = self.methods[f].ty;
            let (name, argc) = (self.method(f).name.clone(), self.method(f).params.len());
            let mut impls: Vec<(TypeId, MethodId)> = vec![];
            for i in self.impls.get(&t).or_else(|| self.impls.get(&owner)).cloned().unwrap_or_default() {
                for x in self.find_methods(i, &name, Some(argc)) {
                    if self.method(x).has_body && !impls.iter().any(|(_, y)| *y == x) {
                        impls.push((i, x));
                    }
                }
            }
            let impls = self.narrow(m, &c.recv, impls);
            let sure = !ambiguous && impls.len() <= 1;
            if impls.is_empty() {
                self.edge(m, Target::Method(f), c.line, sure);
            }
            for (_, x) in impls {
                self.edge(m, Target::Method(x), c.line, sure);
            }
        }
    }

    /// 구현체가 여럿이면 `@Qualifier`, 필드 이름, `@Primary` 순서로 고른다. Spring의 규칙과 같다.
    fn narrow(&self, m: MethodId, r: &Recv, impls: Vec<(TypeId, MethodId)>) -> Vec<(TypeId, MethodId)> {
        if impls.len() < 2 {
            return impls;
        }
        let Recv::Path(p) = r else { return impls };
        let t = self.methods[m].ty;
        let d = self.ty(t);
        let field = d.fields.iter().find(|f| f.name == p[0]);
        let ctor_param =
            d.methods.iter().filter(|m| m.name == "<init>").flat_map(|m| &m.params).find(|x| x.name == p[0]);
        let wanted = field
            .map(|f| &f.annotations)
            .into_iter()
            .chain(ctor_param.map(|p| &p.annotations))
            .flatten()
            .find(|a| matches!(a.simple(), "Qualifier" | "Resource" | "Named"))
            .and_then(|a| a.arg("value").or(a.arg("name")))
            .and_then(|e| self.eval(t, e, 0));
        let pick = |f: &dyn Fn(TypeId) -> bool| -> Option<Vec<(TypeId, MethodId)>> {
            let v: Vec<_> = impls.iter().copied().filter(|(i, _)| f(*i)).collect();
            (v.len() == 1).then_some(v)
        };
        let named = |n: &str| pick(&|i| self.bean(i).is_some_and(|b| b.name == n));
        wanted
            .and_then(|n| named(&n))
            .or_else(|| pick(&|i| self.ty(i).annotations.iter().any(|a| a.simple() == "Primary")))
            .or_else(|| named(&p[0]))
            .unwrap_or(impls)
    }

    fn find_methods(&self, t: TypeId, name: &str, argc: Option<usize>) -> Vec<MethodId> {
        let Some(id) = self.names.get(name) else { return vec![] };
        let named = |u: TypeId| self.methods_of[u].iter().copied().filter(|m| self.name_of[*m] == *id).collect();
        for u in std::iter::once(t).chain(self.supers[t].iter().filter_map(|s| s.id)) {
            let named: Vec<MethodId> = named(u);
            if named.is_empty() {
                continue;
            }
            let Some(n) = argc else { return named };
            let exact: Vec<MethodId> = named.iter().copied().filter(|m| self.method(*m).params.len() == n).collect();
            if !exact.is_empty() {
                return exact;
            }
            // 가변 인자, Kotlin 기본값
            return named;
        }
        // Kotlin companion
        self.by_fqn.get(&format!("{}.Companion", self.types[t].fqn)).map(|c| named(*c)).unwrap_or_default()
    }

    fn recv_type(&self, m: MethodId, r: &Recv, depth: usize) -> Option<RType> {
        if depth > MAX_CHAIN {
            return None;
        }
        let t = self.methods[m].ty;
        let own = || Some(RType { name: self.ty(t).name.clone(), id: Some(t), args: vec![] });
        let none = HashMap::new();
        match r {
            Recv::Implicit | Recv::This => own(),
            Recv::Super => self.supers[t].first().cloned(),
            Recv::New(x) => Some(self.rtype(t, x, &none)),
            Recv::Path(p) => {
                let d = self.method(m);
                let head = &p[0];
                let mut cur = if let Some(x) = d.params.iter().find(|x| x.name == *head).and_then(|x| x.ty.as_ref()) {
                    self.rtype(t, x, &none)
                } else if let Some(l) = d.locals.iter().find(|l| l.name == *head) {
                    match (&l.ty, &l.init) {
                        (Some(x), _) => self.rtype(t, x, &none),
                        (None, Some(i)) => self.recv_type(m, i, depth + 1)?,
                        _ => return None,
                    }
                } else if let Some(f) = self.field_type(t, head) {
                    f
                } else {
                    // `Orders.create()`, `OrderStatus.PAID.next()`
                    for n in (1..=p.len()).rev() {
                        if let Some(id) = self.resolve(self.types[t].file, &self.ty(t).name, &p[..n].join(".")) {
                            return Some(RType { name: self.ty(id).name.clone(), id: Some(id), args: vec![] });
                        }
                    }
                    return None;
                };
                for f in &p[1..] {
                    cur = self.field_type(cur.id?, f)?;
                }
                Some(cur)
            }
            Recv::Call { recv, name, argc } => {
                let on = self.recv_type(m, recv, depth + 1)?;
                match on.id {
                    Some(id) => {
                        let x = *self.find_methods(id, name, Some(*argc)).first()?;
                        let ret = self.method(x).ret.as_ref()?;
                        Some(self.rtype(self.methods[x].ty, ret, &none))
                    }
                    // `Optional<T>.orElseThrow()` 같은 포장 풀기
                    None if matches!(
                        name.as_str(),
                        "orElseThrow" | "orElse" | "orElseGet" | "get" | "getObject" | "getIfAvailable" | "block"
                    ) =>
                    {
                        on.args.first().cloned()
                    }
                    None => None,
                }
            }
            Recv::Unknown => None,
        }
    }

    fn field_type(&self, t: TypeId, name: &str) -> Option<RType> {
        // 바깥 타입과 부모의 필드도 볼 수 있다.
        let mut owners = vec![t];
        owners.extend(self.supers[t].iter().filter_map(|s| s.id));
        let mut n = self.ty(t).name.as_str();
        while let Some((o, _)) = n.rsplit_once('.') {
            owners.extend(self.resolve(self.types[t].file, "", o));
            n = o;
        }
        for (i, o) in owners.into_iter().enumerate() {
            if let Some(f) = self.ty(o).fields.iter().find(|f| f.name == name) {
                let ty = f.ty.as_ref()?;
                // `class A extends Base<OrderRepository>`의 `T repo`
                let subst = if i > 0 {
                    self.supers[t]
                        .iter()
                        .find(|s| s.id == Some(o))
                        .map(|s| self.ty(o).type_params.iter().cloned().zip(s.args.iter().cloned()).collect())
                        .unwrap_or_default()
                } else {
                    HashMap::new()
                };
                return Some(self.rtype(o, ty, &subst));
            }
        }
        None
    }

    // ── 7. 설정 사용처 ──────────────────────────────────────

    fn find_config(&mut self) {
        let mut out = vec![];
        for t in self.types.ids() {
            let d = self.ty(t);
            let mut add = |key: &str, prefix: bool, line: u32, field: Option<&str>| {
                if !key.is_empty() {
                    out.push(ConfigUse { key: key.to_string(), prefix, ty: t, field: field.map(str::to_string), line });
                }
            };
            let mut value = |a: &Annotation, field: Option<&str>| {
                if a.simple() == "Value"
                    && let Some(e) = a.arg("value")
                {
                    for k in placeholders(&self.eval_lossy(t, e).0) {
                        add(&k, false, a.line, field);
                    }
                }
            };
            for f in &d.fields {
                f.annotations.iter().for_each(|a| value(a, Some(&f.name)));
            }
            for m in &d.methods {
                m.annotations.iter().for_each(|a| value(a, None));
                m.params.iter().for_each(|p| p.annotations.iter().for_each(|a| value(a, Some(&p.name))));
            }
            let anns = d.annotations.iter().chain(d.methods.iter().flat_map(|m| &m.annotations));
            for a in anns {
                match a.simple() {
                    "ConfigurationProperties" => {
                        if let Some(p) = a.arg("prefix").or(a.arg("value")).and_then(|e| self.eval(t, e, 0)) {
                            add(&p, true, a.line, None);
                        }
                    }
                    "ConditionalOnProperty" => {
                        let p = a
                            .arg("prefix")
                            .and_then(|e| self.eval(t, e, 0))
                            .map(|p| format!("{p}."))
                            .unwrap_or_default();
                        for n in a.arg("name").or(a.arg("value")).map(|e| self.eval_list(t, e)).unwrap_or_default() {
                            add(&format!("{p}{n}"), false, a.line, None);
                        }
                    }
                    _ => {}
                }
            }
            for c in d.methods.iter().flat_map(|m| &m.calls) {
                if matches!(c.name.as_str(), "getProperty" | "getRequiredProperty")
                    && let Some(k) = c.arg0.as_ref().and_then(|e| self.eval(t, e, 0))
                {
                    add(&k, false, c.line, None);
                }
            }
        }
        self.config = out;
    }

    pub fn config_users(&self, key: &str) -> Vec<&ConfigUse> {
        let k = relaxed(key);
        self.config
            .iter()
            .filter(|u| {
                let x = relaxed(&u.key);
                x == k || (u.prefix && k.starts_with(&x) && k[x.len()..].starts_with(['.', '[']))
            })
            .collect()
    }

    /// 이 필드를 쓰는 메서드. 필드를 모르면(생성자에서 다른 이름으로 옮기는 등) 클래스의 모든 메서드.
    pub fn field_users(&self, t: TypeId, field: Option<&str>) -> Vec<MethodId> {
        let all = &self.methods_of[t];
        let known = field.filter(|f| self.ty(t).fields.iter().any(|x| x.name == *f));
        match known {
            Some(f) => all.iter().copied().filter(|m| self.method(*m).uses.iter().any(|u| u == f)).collect(),
            None => all.clone(),
        }
    }

    /// 본문 없는 메서드를 구현한 메서드들
    pub fn implementations(&self, m: MethodId) -> Vec<MethodId> {
        let d = self.method(m);
        if d.has_body {
            return vec![];
        }
        let mut out: Vec<MethodId> = vec![];
        for i in self.impls.get(&self.methods[m].ty).into_iter().flatten() {
            for x in self.find_methods(*i, &d.name, Some(d.params.len())) {
                if self.method(x).has_body && !out.contains(&x) {
                    out.push(x);
                }
            }
        }
        out
    }

    // ── 상수 계산 ───────────────────────────────────────────

    fn eval_list(&self, t: TypeId, e: &Expr) -> Vec<String> {
        match e {
            Expr::List(l) => l.iter().flat_map(|e| self.eval_list(t, e)).collect(),
            e => vec![self.fill(&self.eval_lossy(t, e).0)],
        }
    }

    /// 정확히 계산되는 문자열만
    pub(crate) fn eval(&self, t: TypeId, e: &Expr, depth: usize) -> Option<String> {
        if depth > 6 {
            return None;
        }
        match e {
            Expr::Str(s) => Some(s.clone()),
            Expr::Concat(p) => {
                p.iter().map(|e| self.eval(t, e, depth + 1)).collect::<Option<Vec<_>>>().map(|v| v.concat())
            }
            Expr::List(l) if l.len() == 1 => self.eval(t, &l[0], depth + 1),
            Expr::Ref(r) => {
                let (owner, field) = match r.rsplit_once('.') {
                    Some((o, f)) => (self.resolve(self.types[t].file, &self.ty(t).name, o)?, f),
                    None => (t, r.as_str()),
                };
                let (o, f) = self.constant(owner, field)?;
                self.eval(o, f.init.as_ref()?, depth + 1)
            }
            _ => None,
        }
    }

    /// 계산할 수 없는 부분은 `{이름}`으로 남긴다. 두 번째 값은 전부 계산했는지 여부.
    fn eval_lossy(&self, t: TypeId, e: &Expr) -> (String, bool) {
        if let Some(s) = self.eval(t, e, 0) {
            return (s, true);
        }
        match e {
            Expr::Concat(p) | Expr::List(p) => {
                let list = matches!(e, Expr::List(_));
                let mut ok = true;
                let v: Vec<String> = p
                    .iter()
                    .map(|e| {
                        let (s, x) = self.eval_lossy(t, e);
                        ok &= x;
                        s
                    })
                    .collect();
                (v.join(if list { " " } else { "" }), ok)
            }
            Expr::Ref(r) => (format!("{{{r}}}"), false),
            Expr::Other(o) => (o.clone(), o.parse::<f64>().is_ok()),
            _ => (String::new(), false),
        }
    }

    fn constant(&self, t: TypeId, name: &str) -> Option<(TypeId, &FieldDecl)> {
        let mut owners = vec![t];
        owners.extend(self.by_fqn.get(&format!("{}.Companion", self.types[t].fqn)));
        owners.extend(self.supers[t].iter().filter_map(|s| s.id));
        let mut n = self.ty(t).name.as_str();
        while let Some((o, _)) = n.rsplit_once('.') {
            owners.extend(self.resolve(self.types[t].file, "", o));
            n = o;
        }
        for o in owners {
            if let Some(f) = self.ty(o).fields.iter().find(|f| f.name == name && f.init.is_some()) {
                return Some((o, f));
            }
        }
        // `import static a.Paths.ORDER`, Kotlin 최상위 상수
        for i in &self.src(self.types[t].file).imports {
            let owner = if i.wildcard {
                self.by_fqn.get(&i.path)
            } else if last_is(&i.path, name) {
                i.path.rsplit_once('.').and_then(|(owner, _)| self.by_fqn.get(owner))
            } else {
                None
            };
            if let Some(o) = owner
                && let Some(f) = self.ty(*o).fields.iter().find(|f| f.name == name)
            {
                return Some((*o, f));
            }
        }
        None
    }

    /// `${api.prefix}`를 설정 값으로 채운다.
    fn fill(&self, s: &str) -> String {
        if !s.contains("${") {
            return s.to_string();
        }
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find("${") {
            out.push_str(&rest[..i]);
            let Some(e) = rest[i..].find('}') else { break };
            let body = &rest[i + 2..i + e];
            let (k, def) = body.split_once(':').map(|(k, d)| (k, Some(d))).unwrap_or((body, None));
            match self.props.get(&relaxed(k)).filter(|v| !v.contains("${") && !config::is_secret(k)) {
                Some(v) => out.push_str(v),
                None => out.push_str(def.unwrap_or(&rest[i..i + e + 1])),
            }
            rest = &rest[i + e + 1..];
        }
        out.push_str(rest);
        out
    }

    // ── 트랜잭션 ────────────────────────────────────────────

    /// 이 메서드에 적용되는 트랜잭션. 자기 메서드 → 부모·인터페이스의 메서드 → 클래스 순서로 찾는다.
    pub fn tx(&self, m: MethodId) -> Option<Tx> {
        let t = self.methods[m].ty;
        let d = self.method(m);
        if d.is_private || d.name == "<init>" {
            return None;
        }
        let file = self.types[t].file;
        let make = |a: &Annotation, on_method: bool| Tx {
            read_only: a.arg("readOnly").is_some_and(|e| matches!(e, Expr::Ref(s) | Expr::Other(s) if s == "true")),
            propagation: a.arg("propagation").or(a.arg("value")).map(last_name).filter(|p| {
                matches!(p.as_str(), "REQUIRES_NEW" | "NESTED" | "SUPPORTS" | "NOT_SUPPORTED" | "MANDATORY" | "NEVER")
            }),
            on_method,
        };
        if let Some(a) = self.ann(&d.annotations, file, "Transactional") {
            return Some(make(a, true));
        }
        let ups = || self.supers[t].iter().filter_map(|s| s.id);
        for u in ups() {
            let same = self.methods_of[u].iter().map(|x| self.method(*x));
            for o in same.filter(|o| o.name == d.name && o.params.len() == d.params.len()) {
                if let Some(a) = self.ann(&o.annotations, self.types[u].file, "Transactional") {
                    return Some(make(a, true));
                }
            }
        }
        self.bean(t)?;
        std::iter::once(t)
            .chain(ups())
            .find_map(|u| self.ann(&self.ty(u).annotations, self.types[u].file, "Transactional"))
            .map(|a| make(a, false))
    }
}

fn last_name(e: &Expr) -> String {
    match e {
        Expr::Ref(s) | Expr::Other(s) | Expr::Str(s) => s.rsplit('.').next().unwrap_or(s).to_string(),
        _ => String::new(),
    }
}

fn path_of(label: &str) -> &str {
    label.split_once(' ').map(|x| x.1).unwrap_or(label)
}

fn join(a: &str, b: &str) -> String {
    let p: Vec<&str> = [a, b].iter().flat_map(|s| s.split('/')).filter(|s| !s.is_empty()).collect();
    format!("/{}", p.join("/"))
}

fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tag = rest[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match rest[i..].find('>') {
            Some(e) if tag => {
                out.push(' ');
                rest = &rest[i + e + 1..];
            }
            _ => {
                out.push('<');
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `${a.b:기본값}` → `a.b`
fn placeholders(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = s;
    while let Some(i) = rest.find("${") {
        rest = &rest[i + 2..];
        let end = rest.find(['}', ':']).unwrap_or(rest.len());
        out.push(rest[..end].trim().to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(snake("OrderItem"), "order_item");
        assert_eq!(bean_name("OrderService"), "orderService");
        assert_eq!(bean_name("URLParser"), "URLParser");
        assert_eq!(join("/a/", "b/{id}"), "/a/b/{id}");
        assert_eq!(join("", ""), "/");
        assert_eq!(placeholders("${a.b:1}/${c}"), ["a.b", "c"]);
        assert_eq!(strip_tags("<script>select <if test='a'>x</if> where a < 1</script>"), " select  x  where a < 1 ");
    }
}
