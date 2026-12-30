//! 두 시점을 비교해 바뀐 것을 Spring 단위로 정리한다.
//!
//! 약속: 바뀐 파일은 [`Change`]나 [`OtherFile`] 어딘가에 반드시 한 번 이상 나온다.

use crate::facts::*;
use crate::flow::reaching;
use crate::git::{self, ChangedFile, FileStatus};
use crate::ids::{MethodId, QueryId, TypeId};
use crate::index::*;
use crate::parse::config::{self, ConfigEntry};
use crate::project::{FileData, FileFacts, Project, is_test, kind_of, parse_file};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Added,
    Removed,
    Changed,
    /// 자신은 그대로지만 부르는 것이 바뀌었다
    Affected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Method,
    Query,
    /// 클래스 선언과 필드
    Type,
    Entity,
    Config,
    Dependency,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Detail {
    Signature {
        before: String,
        after: String,
    },
    Tx {
        before: Option<String>,
        after: Option<String>,
    },
    Tables {
        before: Vec<String>,
        after: Vec<String>,
    },
    Table {
        before: String,
        after: String,
    },
    FieldAdded {
        name: String,
    },
    FieldRemoved {
        name: String,
    },
    FieldChanged {
        name: String,
        before: String,
        after: String,
    },
    /// 애너테이션이나 상속이 바뀜
    Declaration,
    Value {
        profile: Option<String>,
        before: Option<String>,
        after: Option<String>,
    },
    Sql {
        before: String,
        after: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct Change {
    pub kind: ChangeKind,
    pub status: Status,
    /// `OrderService.create`, `spring.datasource.url`
    pub title: String,
    pub file: String,
    /// 지워졌으면 기준점의 줄
    pub line: u32,
    pub end_line: u32,
    /// 기준점의 줄 범위
    pub base_lines: Option<(u32, u32)>,
    pub details: Vec<Detail>,
    /// 새 인덱스에서의 위치
    #[serde(skip)]
    pub target: Option<Target>,
    #[serde(skip)]
    pub ty: Option<TypeId>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Impact {
    pub status: Status,
    pub kind: EntryKind,
    pub label: String,
    /// 경로가 바뀌었으면 이전 이름
    pub before: Option<String>,
    pub module: Option<String>,
    pub handler: String,
    pub file: String,
    pub line: u32,
    /// `Review::changes` 번호
    pub reasons: Vec<usize>,
    /// 새 인덱스의 메서드. 지워진 진입점이면 없다.
    #[serde(skip)]
    pub method: Option<MethodId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OtherReason {
    FormatOnly,
    Test,
    Other,
}

#[derive(Debug, Clone, Serialize)]
pub struct OtherFile {
    pub path: String,
    pub status: FileStatus,
    pub reason: OtherReason,
}

/// 사람이 한 번 더 볼 만한 곳. 틀렸다는 뜻이 아니다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Hint {
    /// 같은 클래스 안에서 부르면 `@Transactional`이 적용되지 않는다
    SelfInvocation {
        caller: String,
        callee: String,
    },
    /// 읽기 전용 트랜잭션 안에서 쓰기 쿼리에 닿는다
    WriteInReadOnly {
        method: String,
        queries: Vec<String>,
    },
    /// `${}`는 값이 그대로 SQL이 된다
    Substitution {
        query: String,
        names: Vec<String>,
    },
    NoWhere {
        query: String,
    },
    TxRemoved {
        method: String,
        query: String,
    },
    SecretInConfig {
        key: String,
    },
    /// 파일 일부를 읽지 못해 빠진 것이 있을 수 있다
    PartialFile {
        path: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct HintAt {
    pub hint: Hint,
    pub file: String,
    pub line: u32,
}

#[derive(Debug, Default, Serialize)]
pub struct Review {
    /// 비교한 커밋
    pub base: String,
    pub impacts: Vec<Impact>,
    pub changes: Vec<Change>,
    /// 진입점을 찾지 못한 변경
    pub unreached: Vec<usize>,
    pub hints: Vec<HintAt>,
    pub others: Vec<OtherFile>,
    /// 바뀐 파일의 기준점 내용
    #[serde(skip)]
    pub base_src: HashMap<String, String>,
    /// 기준점의 인덱스. 바뀐 파일을 이어서 고치는 동안에는 그대로다
    #[serde(skip)]
    old: Arc<Index>,
}

/// 작업 폴더를 기준점과 비교한다. `before`는 앞서 비교한 결과. 기준점 쪽이 그대로면 다시 만들지 않는다.
pub fn review(p: &Project, new: &Index, rev: &str, before: Option<&Review>) -> Result<Review, git::Error> {
    let base = git::base(&p.root, rev)?;
    let files = git::changed(&p.root, &base)?;
    let ask: Vec<String> = files
        .iter()
        .filter(|f| f.status != FileStatus::Added && kind_of(&f.path).is_some())
        .map(|f| f.path.clone())
        .collect();
    let src = git::contents(&p.root, &base, &ask)?;
    Ok(compare_after(new, base, &files, src, before))
}

pub fn compare(new: &Index, base: String, files: &[ChangedFile], base_src: HashMap<String, String>) -> Review {
    compare_after(new, base, files, base_src, None)
}

fn compare_after(
    new: &Index,
    base: String,
    files: &[ChangedFile],
    base_src: HashMap<String, String>,
    before: Option<&Review>,
) -> Review {
    let touched: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    // 바뀌지 않은 파일의 사실은 그대로 공유한다.
    let mut old_files: Vec<Arc<FileFacts>> =
        new.files.iter().filter(|f| !touched.contains(f.path.as_str())).cloned().collect();
    let known = |p: &str, s: &str| {
        let b = before.filter(|b| b.base_src.get(p).is_some_and(|x| x == s))?;
        let at = b.old.files.as_slice().binary_search_by(|f| f.path.as_str().cmp(p)).ok()?;
        Some(b.old.files.as_slice()[at].clone())
    };
    old_files.extend(base_src.iter().map(|(p, s)| known(p, s).unwrap_or_else(|| Arc::new(parse_file(p, s)))));
    old_files.sort_by(|a, b| a.path.cmp(&b.path));
    // 모두 같은 사실을 가리키면 인덱스도 같다.
    let same = |b: &&Review| {
        b.old.files.len() == old_files.len() && b.old.files.iter().zip(&old_files).all(|(a, b)| Arc::ptr_eq(a, b))
    };
    let old = match before.filter(same) {
        Some(b) => b.old.clone(),
        None => Arc::new(Index::from_files(old_files)),
    };

    let mut c = Compare { old: &old, new, touched, changes: vec![], old_target: HashMap::new() };
    c.methods();
    c.queries();
    c.types();
    c.config();
    c.dependencies();
    let (impacts, unreached) = c.impacts();
    let hints = c.hints();
    let seen: HashSet<&str> = c.changes.iter().map(|c| c.file.as_str()).collect();
    let others = files
        .iter()
        .filter(|f| !seen.contains(f.path.as_str()))
        .map(|f| OtherFile { path: f.path.clone(), status: f.status, reason: c.other_reason(f) })
        .collect();
    Review { base, impacts, changes: c.changes, unreached, hints, others, base_src, old: old.clone() }
}

struct Compare<'a> {
    old: &'a Index,
    new: &'a Index,
    touched: HashSet<&'a str>,
    changes: Vec<Change>,
    /// 지워진 것을 되짚기 위한 옛 인덱스에서의 위치
    old_target: HashMap<usize, Target>,
}

fn signature(ix: &Index, m: MethodId) -> String {
    let d = ix.method(m);
    let p: Vec<_> = d.params.iter().map(|p| p.ty.as_ref().map(|t| t.display()).unwrap_or_default()).collect();
    let r = d.ret.as_ref().map(|t| format!(": {}", t.display())).unwrap_or_default();
    format!("({}){r}", p.join(", "))
}

fn field_text(f: &FieldDecl) -> String {
    let a: Vec<String> = f.annotations.iter().map(|a| format!("@{}", a.simple())).collect();
    let t = f.ty.as_ref().map(|t| t.display()).unwrap_or_default();
    [a.join(" "), t].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ")
}

impl Compare<'_> {
    fn is_touched(&self, ix: &Index, t: TypeId) -> bool {
        self.touched.contains(ix.type_path(t))
    }

    /// 본문이 없고 쿼리가 딸린 메서드(매퍼, 저장소)는 쿼리 쪽에서 다룬다.
    fn is_query_method(ix: &Index, m: MethodId) -> bool {
        !ix.method(m).has_body && ix.edges[m].iter().any(|e| matches!(e.to, Target::Query(_)))
    }

    fn method_change(&self, status: Status, old: Option<MethodId>, new: Option<MethodId>) -> Change {
        let (ix, m) = match new {
            Some(m) => (self.new, m),
            None => (self.old, old.expect("둘 중 하나는 있다")),
        };
        let d = ix.method(m);
        Change {
            kind: ChangeKind::Method,
            status,
            title: ix.method_name(m),
            file: ix.method_path(m).to_string(),
            line: d.line,
            end_line: d.end_line,
            base_lines: old.map(|o| (self.old.method(o).line, self.old.method(o).end_line)),
            details: vec![],
            target: new.map(Target::Method),
            ty: Some(ix.methods[m].ty),
        }
    }

    fn methods(&mut self) {
        let (ok, nk) = (self.old.method_by_key(), self.new.method_by_key());
        let mut added: Vec<MethodId> = vec![];
        let mut removed: Vec<MethodId> = vec![];
        let mut pairs: Vec<(MethodId, MethodId)> = vec![];
        for (k, &n) in &nk {
            match ok.get(k) {
                Some(&o) => pairs.push((o, n)),
                None if self.is_touched(self.new, self.new.methods[n].ty) => added.push(n),
                None => {}
            }
        }
        removed.extend(ok.iter().filter(|(k, _)| !nk.contains_key(*k)).map(|(_, o)| *o));
        added.sort();
        removed.sort();
        // 인자가 바뀌면 키가 달라진다. 같은 이름이 하나씩이면 같은 메서드의 변경으로 본다.
        let name = |ix: &Index, m: MethodId| format!("{}#{}", ix.types[ix.methods[m].ty].fqn, ix.method(m).name);
        for o in removed.clone() {
            let n = name(self.old, o);
            let same: Vec<MethodId> = added.iter().copied().filter(|a| name(self.new, *a) == n).collect();
            if same.len() == 1 && removed.iter().filter(|r| name(self.old, **r) == n).count() == 1 {
                pairs.push((o, same[0]));
                added.retain(|a| *a != same[0]);
                removed.retain(|r| *r != o);
            }
        }
        pairs.sort_by_key(|p| p.1);
        for (o, n) in pairs {
            if Self::is_query_method(self.new, n) && Self::is_query_method(self.old, o) {
                continue;
            }
            let (a, b) = (self.old.method(o), self.new.method(n));
            let (ta, tb) = (self.old.tx(o), self.new.tx(n));
            if a.fp == b.fp && ta == tb {
                continue;
            }
            let mut c = self.method_change(Status::Changed, Some(o), Some(n));
            let (sa, sb) = (signature(self.old, o), signature(self.new, n));
            if sa != sb {
                c.details.push(Detail::Signature { before: sa, after: sb });
            }
            if ta != tb {
                c.details.push(Detail::Tx { before: ta.map(|t| t.label()), after: tb.map(|t| t.label()) });
            }
            self.changes.push(c);
        }
        for n in added {
            // 값 객체의 메서드까지 늘어놓으면 정작 볼 것이 묻힌다. 타입 변경으로 충분하다.
            let t = self.new.methods[n].ty;
            let new_type = self.old.type_by_fqn(&self.new.types[t].fqn).is_none();
            if Self::is_query_method(self.new, n) || (new_type && self.new.bean(t).is_none()) {
                continue;
            }
            let c = self.method_change(Status::Added, None, Some(n));
            self.changes.push(c);
        }
        for o in removed {
            let t = self.old.methods[o].ty;
            let gone = self.new.type_by_fqn(&self.old.types[t].fqn).is_none();
            if Self::is_query_method(self.old, o) || (gone && self.old.bean(t).is_none()) {
                continue;
            }
            let mut c = self.method_change(Status::Removed, Some(o), None);
            c.ty = None;
            self.old_target.insert(self.changes.len(), Target::Method(o));
            self.changes.push(c);
        }
    }

    fn queries(&mut self) {
        let own = |q: &Query| {
            matches!(
                q.origin,
                Origin::MybatisXml
                    | Origin::MybatisAnnotation
                    | Origin::JpaQuery
                    | Origin::JpaMethodName
                    | Origin::SpringData
            ) && !q.key.ends_with("!inherited")
                && (q.origin != Origin::JpaQuery || q.key.ends_with("!sql"))
        };
        let map = |ix: &Index| -> BTreeMap<String, QueryId> {
            ix.queries.pairs().filter(|(_, q)| own(q)).map(|(i, q)| (q.key.clone(), i)).collect()
        };
        let (o, n) = (map(self.old), map(self.new));
        let file = |ix: &Index, q: QueryId| ix.files[ix.queries[q].file].path.clone();
        let mk = |ix: &Index, i: QueryId, status, details, base_lines, target| {
            let q = &ix.queries[i];
            Change {
                kind: ChangeKind::Query,
                status,
                title: q.name.clone(),
                file: file(ix, i),
                line: q.line,
                end_line: q.end_line,
                base_lines,
                details,
                target,
                ty: None,
            }
        };
        for (k, &i) in &n {
            let q = &self.new.queries[i];
            match o.get(k) {
                None => self.changes.push(mk(self.new, i, Status::Added, vec![], None, Some(Target::Query(i)))),
                Some(&j) => {
                    let p = &self.old.queries[j];
                    // 쿼리는 그대로인데 테이블만 달라졌다면 원인은 엔티티 변경이고, 그쪽에서 보여준다.
                    if p.fp == q.fp {
                        continue;
                    }
                    let mut d = vec![];
                    if p.tables != q.tables {
                        d.push(Detail::Tables { before: p.tables.clone(), after: q.tables.clone() });
                    }
                    if p.sql != q.sql {
                        d.push(Detail::Sql { before: p.sql.clone(), after: q.sql.clone() });
                    }
                    self.changes.push(mk(
                        self.new,
                        i,
                        Status::Changed,
                        d,
                        Some((p.line, p.end_line)),
                        Some(Target::Query(i)),
                    ));
                }
            }
        }
        for (_, &i) in o.iter().filter(|(k, _)| !n.contains_key(*k)) {
            let q = &self.old.queries[i];
            let c = mk(self.old, i, Status::Removed, vec![], Some((q.line, q.end_line)), None);
            self.old_target.insert(self.changes.len(), Target::Query(i));
            self.changes.push(c);
        }
    }

    fn types(&mut self) {
        let fq = |ix: &Index| -> BTreeMap<String, TypeId> {
            ix.types
                .ids()
                .filter(|t| self.touched.contains(ix.type_path(*t)))
                .map(|t| (ix.types[t].fqn.clone(), t))
                .collect()
        };
        let (o, n) = (fq(self.old), fq(self.new));
        let mk = |ix: &Index, t: TypeId, status, details, base_lines| {
            let d = ix.ty(t);
            Change {
                kind: if ix.entity(t).is_some() { ChangeKind::Entity } else { ChangeKind::Type },
                status,
                title: d.name.clone(),
                file: ix.type_path(t).to_string(),
                line: d.line,
                end_line: d.end_line,
                base_lines,
                details,
                target: None,
                ty: Some(t),
            }
        };
        let mut out = vec![];
        for (k, &t) in &n {
            let Some(&p) = o.get(k) else {
                out.push(mk(self.new, t, Status::Added, vec![], None));
                continue;
            };
            let (a, b) = (self.old.ty(p), self.new.ty(t));
            let mut d = vec![];
            if a.header_fp != b.header_fp {
                d.push(Detail::Declaration);
            }
            if let (Some(x), Some(y)) = (self.old.entity(p), self.new.entity(t))
                && x.table != y.table
            {
                d.push(Detail::Table { before: x.table.clone(), after: y.table.clone() });
            }
            for f in &b.fields {
                match a.fields.iter().find(|x| x.name == f.name) {
                    None => d.push(Detail::FieldAdded { name: f.name.clone() }),
                    Some(x) if x.fp != f.fp => d.push(Detail::FieldChanged {
                        name: f.name.clone(),
                        before: field_text(x),
                        after: field_text(f),
                    }),
                    _ => {}
                }
            }
            for f in a.fields.iter().filter(|f| !b.fields.iter().any(|x| x.name == f.name)) {
                d.push(Detail::FieldRemoved { name: f.name.clone() });
            }
            if !d.is_empty() {
                out.push(mk(self.new, t, Status::Changed, d, Some((a.line, a.end_line))));
            }
        }
        for (_, &t) in o.iter().filter(|(k, _)| !n.contains_key(*k)) {
            let d = self.old.ty(t);
            let mut c = mk(self.old, t, Status::Removed, vec![], Some((d.line, d.end_line)));
            c.ty = None;
            out.push(c);
        }
        self.changes.extend(out);
    }

    fn config(&mut self) {
        type Key = (String, Option<String>, String);
        let read = |ix: &Index| -> BTreeMap<Key, ConfigEntry> {
            ix.files
                .iter()
                .filter(|f| self.touched.contains(f.path.as_str()) && !f.is_test)
                .filter_map(|f| match &f.data {
                    FileData::Config(c) => Some((f, c)),
                    _ => None,
                })
                .flat_map(|(f, c)| c.iter().map(|e| ((f.path.clone(), e.profile.clone(), e.key.clone()), e.clone())))
                .collect()
        };
        let (o, n) = (read(self.old), read(self.new));
        let keys: BTreeSet<&Key> = o.keys().chain(n.keys()).collect();
        let mut out = vec![];
        for k in keys {
            let (a, b) = (o.get(k), n.get(k));
            if a.map(|e| &e.value) == b.map(|e| &e.value) {
                continue;
            }
            let show = |e: Option<&ConfigEntry>| e.map(|e| config::display_value(&e.key, &e.value));
            let line = b.or(a).map(|e| e.line).unwrap_or(1);
            out.push(Change {
                kind: ChangeKind::Config,
                status: match (a, b) {
                    (None, _) => Status::Added,
                    (_, None) => Status::Removed,
                    _ => Status::Changed,
                },
                title: k.2.clone(),
                file: k.0.clone(),
                line,
                end_line: line,
                base_lines: a.map(|e| (e.line, e.line)),
                details: vec![Detail::Value { profile: k.1.clone(), before: show(a), after: show(b) }],
                target: None,
                ty: None,
            });
        }
        self.changes.extend(out);
    }

    fn dependencies(&mut self) {
        let read = |ix: &Index| -> BTreeMap<(String, String), String> {
            ix.files
                .iter()
                .filter(|f| self.touched.contains(f.path.as_str()))
                .filter_map(|f| match &f.data {
                    FileData::Build(b) => Some((f, b)),
                    _ => None,
                })
                .flat_map(|(f, b)| b.deps.iter().map(|(k, v)| ((f.path.clone(), k.clone()), v.clone())))
                .collect()
        };
        let (o, n) = (read(self.old), read(self.new));
        let keys: BTreeSet<_> = o.keys().chain(n.keys()).cloned().collect();
        for k in keys {
            let (a, b) = (o.get(&k), n.get(&k));
            if a == b {
                continue;
            }
            // 버전이 없는 의존성은 빈 값 대신 이름만 보여준다.
            let show = |v: Option<&String>| v.filter(|v| !v.is_empty()).map(|v| config::display_value(&k.1, v));
            self.changes.push(Change {
                kind: ChangeKind::Dependency,
                status: match (a, b) {
                    (None, _) => Status::Added,
                    (_, None) => Status::Removed,
                    _ => Status::Changed,
                },
                title: k.1.clone(),
                file: k.0.clone(),
                line: 1,
                end_line: 1,
                base_lines: None,
                details: vec![Detail::Value { profile: None, before: show(a), after: show(b) }],
                target: None,
                ty: None,
            });
        }
    }

    /// 요청·응답에 실려 나가는 타입들
    fn payload(ix: &Index, m: MethodId) -> HashSet<TypeId> {
        let t = ix.methods[m].ty;
        let d = ix.method(m);
        let mut seen = HashSet::new();
        let mut work: Vec<(TypeId, &TypeRef)> =
            d.params.iter().filter_map(|p| p.ty.as_ref()).chain(d.ret.as_ref()).map(|r| (t, r)).collect();
        while let Some((from, r)) = work.pop() {
            work.extend(r.args.iter().map(|a| (from, a)));
            if let Some(id) = ix.resolve(ix.types[from].file, &ix.ty(from).name, &r.name)
                && ix.bean(id).is_none()
                && seen.insert(id)
            {
                let x = ix.ty(id);
                work.extend(x.fields.iter().filter(|f| !f.is_static).filter_map(|f| f.ty.as_ref()).map(|f| (id, f)));
                work.extend(x.supers.iter().map(|s| (id, s)));
            }
        }
        seen
    }

    fn impacts(&mut self) -> (Vec<Impact>, Vec<usize>) {
        let key = |ix: &Index, e: &Entry| (ix.module(e.method).map(str::to_string), e.label.clone());
        let old_keys: HashMap<_, usize> =
            self.old.entries.iter().enumerate().map(|(i, e)| (key(self.old, e), i)).collect();
        let new_keys: HashMap<_, usize> =
            self.new.entries.iter().enumerate().map(|(i, e)| (key(self.new, e), i)).collect();

        // 변경마다 닿는 메서드(새 인덱스, 옛 인덱스)
        let mut hit_new: Vec<HashSet<MethodId>> = vec![];
        let mut hit_old: Vec<HashSet<MethodId>> = vec![];
        for (i, c) in self.changes.iter().enumerate() {
            let mut t: Vec<Target> = c.target.into_iter().collect();
            if let (Some(ty), Status::Changed) = (c.ty, c.status) {
                match c.kind {
                    ChangeKind::Entity => {
                        let table = &self.new.entity(ty).expect("엔티티").table;
                        t.extend(
                            self.new
                                .queries
                                .ids()
                                .filter(|q| self.new.queries[*q].tables.iter().any(|x| x.eq_ignore_ascii_case(table)))
                                .map(Target::Query),
                        );
                    }
                    ChangeKind::Type if self.new.bean(ty).is_some() => {
                        for d in &c.details {
                            match d {
                                Detail::Declaration => {
                                    t.extend(self.new.methods_in(ty).iter().map(|m| Target::Method(*m)))
                                }
                                Detail::FieldChanged { name, .. } | Detail::FieldAdded { name } => {
                                    t.extend(self.new.field_users(ty, Some(name)).into_iter().map(Target::Method))
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            if c.kind == ChangeKind::Config {
                for u in self.new.config_users(&c.title) {
                    t.extend(self.new.field_users(u.ty, u.field.as_deref()).into_iter().map(Target::Method));
                }
            }
            // 호출은 구현체로 이어지므로 인터페이스의 변경은 구현체를 거쳐 찾는다.
            if let Some(Target::Method(m)) = c.target {
                t.extend(self.new.implementations(m).into_iter().map(Target::Method));
            }
            hit_new.push(reaching(self.new, &t));
            hit_old.push(self.old_target.get(&i).map(|t| reaching(self.old, &[*t])).unwrap_or_default());
        }

        let mut out: Vec<Impact> = vec![];
        let mut reached: HashSet<usize> = HashSet::new();
        for e in &self.new.entries {
            let k = key(self.new, e);
            let old = old_keys.get(&k).map(|i| &self.old.entries[*i]);
            let pay = Self::payload(self.new, e.method);
            let reasons: Vec<usize> = (0..self.changes.len())
                .filter(|i| {
                    let c = &self.changes[*i];
                    hit_new[*i].contains(&e.method)
                        || old.is_some_and(|o| hit_old[*i].contains(&o.method))
                        || (matches!(c.kind, ChangeKind::Type | ChangeKind::Entity)
                            && c.status != Status::Removed
                            && c.ty.is_some_and(|t| pay.contains(&t)))
                })
                .collect();
            let own = reasons.iter().any(|i| self.changes[*i].target == Some(Target::Method(e.method)));
            let status = match old {
                None => Status::Added,
                Some(_) if own => Status::Changed,
                Some(_) => Status::Affected,
            };
            if old.is_some() && reasons.is_empty() {
                continue;
            }
            reached.extend(&reasons);
            let d = self.new.method(e.method);
            out.push(Impact {
                status,
                kind: e.kind,
                label: e.label.clone(),
                before: None,
                module: k.0,
                handler: self.new.method_name(e.method),
                file: self.new.method_path(e.method).to_string(),
                line: d.line,
                reasons,
                method: Some(e.method),
            });
        }
        let mut gone: Vec<&Entry> =
            self.old.entries.iter().filter(|e| !new_keys.contains_key(&key(self.old, e))).collect();
        // 같은 메서드의 경로만 바뀌었으면 추가+삭제가 아니라 변경이다.
        for i in out.iter_mut().filter(|i| i.status == Status::Added) {
            let mk = &self.new.methods[i.method.expect("새 진입점")].key;
            let same: Vec<usize> = (0..gone.len()).filter(|g| self.old.methods[gone[*g].method].key == *mk).collect();
            if same.len() == 1 {
                let g = gone.remove(same[0]);
                i.status = Status::Changed;
                i.before = Some(g.label.clone());
            }
        }
        for e in gone {
            let reasons: Vec<usize> = (0..self.changes.len())
                .filter(|i| hit_old[*i].contains(&e.method) || self.changes[*i].title == self.old.method_name(e.method))
                .collect();
            reached.extend(&reasons);
            out.push(Impact {
                status: Status::Removed,
                kind: e.kind,
                label: e.label.clone(),
                before: None,
                module: self.old.module(e.method).map(str::to_string),
                handler: self.old.method_name(e.method),
                file: self.old.method_path(e.method).to_string(),
                line: self.old.method(e.method).line,
                reasons,
                method: None,
            });
        }
        // 직접 바뀐 것부터, 그 안에서는 종류와 이름 순서
        let rank = |s: Status| match s {
            Status::Added | Status::Changed | Status::Removed => 0,
            Status::Affected => 1,
        };
        out.sort_by(|a, b| {
            (rank(a.status), a.kind, &a.module, &a.label).cmp(&(rank(b.status), b.kind, &b.module, &b.label))
        });
        let unreached = (0..self.changes.len())
            .filter(|i| {
                !reached.contains(i)
                    && matches!(
                        self.changes[*i].kind,
                        ChangeKind::Method | ChangeKind::Query | ChangeKind::Type | ChangeKind::Entity
                    )
            })
            .collect();
        (out, unreached)
    }

    fn hints(&self) -> Vec<HintAt> {
        let mut out: Vec<HintAt> = vec![];
        let mut add = |hint: Hint, file: &str, line: u32| {
            if !out.iter().any(|h| h.hint == hint) {
                out.push(HintAt { hint, file: file.to_string(), line });
            }
        };
        let ix = self.new;
        let changed: HashSet<Target> = self.changes.iter().filter_map(|c| c.target).collect();

        for c in &self.changes {
            match c.target {
                Some(Target::Query(q)) => {
                    let x = &ix.queries[q];
                    let before = self.old.queries.iter().find(|o| o.key == x.key);
                    for n in &x.notes {
                        if let Note::Substitution(s) = n
                            && !before.is_some_and(|b| b.notes.contains(n))
                        {
                            add(Hint::Substitution { query: x.name.clone(), names: s.clone() }, &c.file, c.line);
                        }
                    }
                    let l = x.sql.to_ascii_lowercase();
                    let verb = l.split_whitespace().next().unwrap_or("");
                    let had = before.is_some_and(|b| !b.sql.to_ascii_lowercase().contains(" where "));
                    if matches!(verb, "update" | "delete") && !format!("{l} ").contains(" where ") && !had {
                        add(Hint::NoWhere { query: x.name.clone() }, &c.file, c.line);
                    }
                }
                Some(Target::Method(m)) => {
                    let lost = c.details.iter().any(|d| matches!(d, Detail::Tx { before: Some(_), after: None }));
                    if lost && let Some(q) = self.first_write(m) {
                        add(
                            Hint::TxRemoved { method: c.title.clone(), query: ix.queries[q].name.clone() },
                            &c.file,
                            c.line,
                        );
                    }
                }
                None => {}
            }
            if let (ChangeKind::Config, Some(Detail::Value { after: Some(v), .. })) = (c.kind, c.details.first())
                && config::is_secret(&c.title)
                && v.contains('•')
            {
                add(Hint::SecretInConfig { key: c.title.clone() }, &c.file, c.line);
            }
        }

        for m in ix.methods.ids() {
            let tx = ix.tx(m);
            for e in &ix.edges[m] {
                let Target::Method(callee) = e.to else { continue };
                if !changed.contains(&Target::Method(m)) && !changed.contains(&e.to) {
                    continue;
                }
                let same = ix.methods[callee].ty == ix.methods[m].ty && callee != m;
                let Some(ct) = ix.tx(callee).filter(|t| same && t.on_method) else { continue };
                // 부르는 쪽에 이미 같은 성격의 트랜잭션이 있으면 문제가 되지 않는다.
                let matters = match &tx {
                    None => true,
                    Some(t) => ct.propagation.as_deref() == Some("REQUIRES_NEW") || (t.read_only && !ct.read_only),
                };
                if matters {
                    add(
                        Hint::SelfInvocation { caller: ix.method_name(m), callee: ix.method_name(callee) },
                        ix.method_path(m),
                        e.line,
                    );
                }
            }
        }

        // 읽기 전용 트랜잭션 → 쓰기. 그 사이에 바뀐 것이 있을 때만 알린다.
        let affected = reaching(ix, &changed.iter().copied().collect::<Vec<_>>());
        for m in affected {
            if !ix.tx(m).is_some_and(|t| t.read_only) {
                continue;
            }
            let mut seen = HashSet::from([m]);
            let mut work = vec![(m, changed.contains(&Target::Method(m)))];
            let mut writes: Vec<String> = vec![];
            while let Some((x, dirty)) = work.pop() {
                for e in &ix.edges[x] {
                    let dirty = dirty || changed.contains(&e.to);
                    match e.to {
                        Target::Query(q) if ix.queries[q].write && dirty => {
                            if !writes.contains(&ix.queries[q].name) {
                                writes.push(ix.queries[q].name.clone());
                            }
                        }
                        Target::Method(c) => {
                            let new_tx = ix.tx(c).is_some_and(|t| t.propagation.as_deref() == Some("REQUIRES_NEW"))
                                && ix.methods[c].ty != ix.methods[x].ty;
                            if !new_tx && seen.insert(c) {
                                work.push((c, dirty));
                            }
                        }
                        _ => {}
                    }
                }
            }
            if !writes.is_empty() {
                writes.sort();
                let h = Hint::WriteInReadOnly { method: ix.method_name(m), queries: writes };
                add(h, ix.method_path(m), ix.method(m).line);
            }
        }

        for f in ix.files.iter().filter(|f| self.touched.contains(f.path.as_str())) {
            let partial = match &f.data {
                FileData::Source(_, s) => s.partial,
                FileData::Mapper(m) => m.partial,
                _ => false,
            };
            if partial {
                add(Hint::PartialFile { path: f.path.clone() }, &f.path, 1);
            }
        }
        out.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        out
    }

    fn first_write(&self, m: MethodId) -> Option<QueryId> {
        let mut seen = HashSet::from([m]);
        let mut work = vec![m];
        while let Some(x) = work.pop() {
            for e in &self.new.edges[x] {
                match e.to {
                    Target::Query(q) if self.new.queries[q].write => return Some(q),
                    Target::Method(c) if seen.insert(c) => work.push(c),
                    _ => {}
                }
            }
        }
        None
    }

    fn other_reason(&self, f: &ChangedFile) -> OtherReason {
        let get = |ix: &Index| ix.files.iter().find(|x| x.path == f.path).cloned();
        if let (FileStatus::Modified, Some(a), Some(b)) = (f.status, get(self.old), get(self.new)) {
            let same = match (&a.data, &b.data) {
                (FileData::Source(_, x), FileData::Source(_, y)) => x.fp == y.fp && !x.partial && !y.partial,
                (FileData::Mapper(x), FileData::Mapper(y)) => x.fp == y.fp && !x.partial && !y.partial,
                (FileData::Config(x), FileData::Config(y)) => {
                    let v = |c: &[ConfigEntry]| {
                        c.iter().map(|e| (e.key.clone(), e.value.clone(), e.profile.clone())).collect::<Vec<_>>()
                    };
                    v(x) == v(y)
                }
                _ => false,
            };
            if same {
                return OtherReason::FormatOnly;
            }
        }
        if is_test(&f.path) { OtherReason::Test } else { OtherReason::Other }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_base_side_is_built_once_while_the_same_files_are_edited() {
        let file = |p: &str, s: &str| Arc::new(parse_file(p, s));
        let a = |body: &str| format!("package a;\n@Service class A {{ B b; void go() {{ {body} }} }}");
        let (pa, pb) = ("src/main/java/a/A.java", "src/main/java/a/B.java");
        let b = file(pb, "package a;\n@Service class B { void run() {} void stop() {} }");
        let modified = |p: &str| ChangedFile { path: p.into(), status: FileStatus::Modified };
        let base = || HashMap::from([(pa.to_string(), a("b.run();"))]);
        let titles = |r: &Review| r.changes.iter().map(|c| c.title.clone()).collect::<Vec<_>>();

        let ix = Index::from_files(vec![file(pa, &a("b.stop();")), b.clone()]);
        let first = compare_after(&ix, "x".into(), &[modified(pa)], base(), None);
        let ix = Index::from_files(vec![file(pa, &a("b.run(); b.stop();")), b.clone()]);
        let next = compare_after(&ix, "x".into(), &[modified(pa)], base(), Some(&first));
        assert!(Arc::ptr_eq(&first.old, &next.old));
        assert_eq!(titles(&next), titles(&compare(&ix, "x".into(), &[modified(pa)], base())));

        // 다른 파일이 바뀌거나 기준점이 달라지면 새로 만든다.
        let c = file(pb, "package a;\n@Service class B { void run() {} }");
        let ix = Index::from_files(vec![file(pa, &a("b.run();")), c]);
        assert!(!Arc::ptr_eq(&next.old, &compare_after(&ix, "x".into(), &[], HashMap::new(), Some(&next)).old));
        let ix = Index::from_files(vec![file(pa, &a("")), b]);
        let moved = HashMap::from([(pa.to_string(), a("b.stop();"))]);
        assert!(!Arc::ptr_eq(&next.old, &compare_after(&ix, "y".into(), &[modified(pa)], moved, Some(&next)).old));
    }
}
