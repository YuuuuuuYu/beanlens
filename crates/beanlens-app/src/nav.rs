//! 왼쪽 목록에 보여줄 내용. 화면 코드와 떨어져 있어 그대로 테스트한다.

use beanlens_core::flow::{FlowNode, flow, reaching};
use beanlens_core::git::FileStatus;
use beanlens_core::index::{BeanKind, EntryKind, Index, Query, Target};
use beanlens_core::project::Project;
use beanlens_core::review::{ChangeKind, Review, Status};
use beanlens_core::text::{self, Lang};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goto {
    pub path: String,
    pub line: u32,
    pub end_line: u32,
    /// 지금은 없는 코드. 기준점의 내용을 보여준다
    pub removed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Section,
    Entry,
    /// 흐름 안의 메서드
    Method,
    /// 흐름 안의 쿼리
    Query,
    Change,
    Hint,
    Dir,
    File,
}

/// 무엇인지 한눈에 알아보게 하는 그림과 색을 고르는 기준
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mark {
    #[default]
    None,
    Entry(EntryKind),
    Controller,
    Service,
    Repository,
    Component,
    Query,
    Table,
    Entity,
    Config,
    Code,
    Warning,
    Changed,
    Affected,
    Unreached,
    Folder,
    File,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub id: String,
    pub kind: Kind,
    pub mark: Mark,
    /// 쿼리면 SQL 전체
    pub sql: Option<String>,
    /// `POST`처럼 앞에 짧게 붙는 말
    pub lead: String,
    pub label: String,
    /// 옆에 흐리게 붙는 설명
    pub note: String,
    pub status: Option<Status>,
    /// 확정할 수 없는 연결
    pub unsure: bool,
    pub goto: Option<Goto>,
    /// 소스 위에 펼쳐 보여줄 설명
    pub details: Vec<String>,
    pub children: Vec<Node>,
    pub open: bool,
    /// 자식을 아직 만들지 않았다
    pub lazy: bool,
    /// 흐름 안에서의 깊이. 흐름은 접히지 않게 한 줄로 펴서 담는다
    pub level: usize,
}

impl Node {
    fn new(id: impl Into<String>, kind: Kind, label: impl Into<String>) -> Self {
        Node {
            id: id.into(),
            kind,
            mark: match kind {
                Kind::Query => Mark::Query,
                Kind::Hint => Mark::Warning,
                Kind::Dir => Mark::Folder,
                Kind::File => Mark::File,
                Kind::Section | Kind::Entry | Kind::Method | Kind::Change => Mark::None,
            },
            sql: None,
            lead: String::new(),
            label: label.into(),
            note: String::new(),
            status: None,
            unsure: false,
            goto: None,
            details: vec![],
            children: vec![],
            open: false,
            lazy: false,
            level: 0,
        }
    }

    fn section(id: &str, mark: Mark, label: &str, children: Vec<Node>) -> Option<Node> {
        (!children.is_empty()).then(|| Node {
            mark,
            note: children.len().to_string(),
            open: true,
            children,
            ..Node::new(id, Kind::Section, label)
        })
    }

    #[cfg(test)]
    pub fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Node)) {
        f(self);
        self.children.iter().for_each(|c| c.walk(f));
    }
}

/// 메서드가 맡은 층
fn layer(ix: &Index, m: usize) -> Mark {
    match ix.bean(ix.methods[m].ty).map(|b| b.kind) {
        Some(BeanKind::Controller) => Mark::Controller,
        Some(BeanKind::Service) => Mark::Service,
        Some(BeanKind::Repository | BeanKind::Mapper) => Mark::Repository,
        _ => Mark::Component,
    }
}

fn split_label(label: &str) -> (String, String) {
    match label.split_once(' ') {
        Some((a, b)) if a.chars().all(|c| c.is_ascii_uppercase()) => (a.into(), b.into()),
        _ => (String::new(), label.into()),
    }
}

fn at(path: &str, line: u32, end: u32) -> Option<Goto> {
    Some(Goto { path: path.into(), line, end_line: end, removed: false })
}

fn query_details(l: Lang, ix: &Index, q: usize) -> Vec<String> {
    let q = &ix.queries[q];
    let mut d = vec![text::query(l, q)];
    d.extend(q.notes.iter().map(|n| text::note(l, n)));
    d
}

/// 흐름을 위에서 아래로 편다. 줄을 눌러 소스를 볼 때 아래가 접히지 않는다.
fn flatten(mut n: Node, level: usize, out: &mut Vec<Node>) {
    let children = std::mem::take(&mut n.children);
    n.level = level;
    out.push(n);
    children.into_iter().for_each(|c| flatten(c, level + 1, out));
}

fn sql_of(q: &Query) -> Option<String> {
    Some(q.sql.trim().to_string()).filter(|s| !s.is_empty())
}

/// 목록에서는 테이블 이름이 가장 먼저 보이게 한다.
fn query_note(l: Lang, ix: &Index, q: usize) -> String {
    let q = &ix.queries[q];
    let rw = if q.write { l.pick("쓰기", "write") } else { l.pick("읽기", "read") };
    let t = if q.tables.is_empty() { "?".into() } else { q.tables.join(", ") };
    format!("{t}  {} {rw}", q.origin.label())
}

fn flow_node(l: Lang, ix: &Index, n: &FlowNode, id: &str, marks: &HashMap<Target, usize>, r: Option<&Review>) -> Node {
    let merged = n.merged_query(ix);
    let id = match n.target {
        Target::Method(m) => format!("{id}/m{m}"),
        Target::Query(q) => format!("{id}/q{q}"),
    };
    let change = marks.get(&n.target).or_else(|| merged.and_then(|q| marks.get(&Target::Query(q))));
    let change = change.zip(r).map(|(c, r)| &r.changes[*c]);
    let mut out = match n.target {
        Target::Method(m) => {
            let d = ix.method(m);
            let mut x = Node {
                goto: at(ix.method_path(m), d.line, d.end_line),
                mark: if merged.is_some() { Mark::Query } else { layer(ix, m) },
                ..Node::new(&id, if merged.is_some() { Kind::Query } else { Kind::Method }, ix.method_name(m))
            };
            let tx = ix.tx(m).map(|t| t.label());
            if let Some(q) = merged {
                x.note = query_note(l, ix, q);
                x.details = query_details(l, ix, q);
                // XML에 적힌 쿼리는 SQL이 있는 곳으로 간다.
                let y = &ix.queries[q];
                x.goto = at(&ix.files[y.file].path, y.line, y.end_line);
                x.sql = sql_of(y);
            } else if let Some(t) = &tx {
                x.note = t.clone();
            }
            x.details.extend(tx);
            x
        }
        Target::Query(q) => {
            let y = &ix.queries[q];
            Node {
                note: query_note(l, ix, q),
                details: query_details(l, ix, q),
                goto: at(&ix.files[y.file].path, y.line, y.end_line),
                sql: sql_of(y),
                ..Node::new(&id, Kind::Query, y.name.clone())
            }
        }
    };
    if n.repeated {
        out.note = format!("{} {}", out.note, l.pick("(위에 있음)", "(shown above)")).trim().into();
    }
    if !n.sure {
        out.unsure = true;
        out.details.push(
            l.pick(
                "구현체나 오버로드가 여럿이라 확인이 필요합니다",
                "Several implementations or overloads match; check which one",
            )
            .into(),
        );
    }
    if let Some(c) = change {
        out.status = Some(c.status);
        out.details.extend(c.details.iter().map(|d| text::detail(l, d)));
    }
    if merged.is_none() {
        out.children = n.children.iter().map(|c| flow_node(l, ix, c, &id, marks, r)).collect();
    }
    out.open = true;
    out
}

fn change_node(l: Lang, r: &Review, i: usize, id: &str) -> Node {
    let c = &r.changes[i];
    let removed = c.status == Status::Removed;
    let details: Vec<String> = c.details.iter().map(|d| text::detail(l, d)).collect();
    Node {
        lead: text::change_kind(l, c.kind).into(),
        note: details.join(" / "),
        status: Some(c.status),
        mark: match c.kind {
            ChangeKind::Entity => Mark::Entity,
            ChangeKind::Config | ChangeKind::Dependency => Mark::Config,
            ChangeKind::Query => Mark::Query,
            ChangeKind::Method | ChangeKind::Type => Mark::Code,
        },
        goto: Some(Goto { path: c.file.clone(), line: c.line, end_line: c.end_line, removed }),
        details,
        ..Node::new(format!("{id}/c{i}"), Kind::Change, c.title.clone())
    }
}

/// 변경: 확인할 곳 → 진입점별 흐름 → 진입점을 찾지 못한 변경 → 나머지
pub fn changes(l: Lang, ix: &Index, r: &Review) -> Vec<Node> {
    let marks: HashMap<Target, usize> =
        r.changes.iter().enumerate().filter_map(|(i, c)| c.target.map(|t| (t, i))).collect();
    let hints = r
        .hints
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let t = text::hint(l, &h.hint);
            // 어디인지가 먼저 보여야 같은 종류의 항목을 구분할 수 있다.
            let (note, label) = t.split_once(": ").unwrap_or(("", &t));
            let label = label.split(" → ").next().unwrap_or(label);
            let label = label.rsplit('/').next().unwrap_or(label).to_string();
            let note = note.to_string();
            Node {
                note,
                goto: at(&h.file, h.line, h.line),
                details: vec![t],
                ..Node::new(format!("hint{i}"), Kind::Hint, label)
            }
        })
        .collect();
    let multi = r.impacts.iter().any(|i| i.module.is_some());
    let entry = |n: usize| {
        let i = &r.impacts[n];
        let id = format!("impact:{}:{}", i.module.as_deref().unwrap_or(""), i.label);
        let (lead, label) = split_label(&i.label);
        let mut x =
            Node { lead, status: Some(i.status), mark: Mark::Entry(i.kind), ..Node::new(&id, Kind::Entry, label) };
        x.note = match &i.before {
            Some(b) => format!("← {}", split_label(b).1),
            None => i.module.clone().filter(|_| multi).unwrap_or_default(),
        };
        x.goto = Some(Goto { path: i.file.clone(), line: i.line, end_line: i.line, removed: i.method.is_none() });
        if let Some(m) = i.method {
            let f = flow(ix, m, &|t| marks.contains_key(&t));
            x.goto = at(ix.method_path(m), ix.method(m).line, ix.method(m).end_line);
            flatten(flow_node(l, ix, &f, &id, &marks, Some(r)), 1, &mut x.children);
        }
        let rest = i.reasons.iter().filter(|c| r.changes[**c].target.is_none());
        x.children.extend(rest.map(|c| change_node(l, r, *c, &id)));
        // 직접 바뀐 것만 펼쳐 둔다.
        x.open = i.status != Status::Affected && r.impacts.len() <= 12;
        x
    };
    let part =
        |f: &dyn Fn(Status) -> bool| (0..r.impacts.len()).filter(|n| f(r.impacts[*n].status)).map(entry).collect();
    let of = |k: &[ChangeKind]| -> Vec<Node> {
        (0..r.changes.len()).filter(|i| k.contains(&r.changes[*i].kind)).map(|i| change_node(l, r, i, "rest")).collect()
    };
    let others = r
        .others
        .iter()
        .map(|o| Node {
            lead: text::other_reason(l, o.reason).into(),
            status: Some(file_status(o.status)),
            mark: Mark::File,
            goto: Some(Goto { path: o.path.clone(), line: 1, end_line: 1, removed: o.status == FileStatus::Deleted }),
            note: o.path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default(),
            ..Node::new(format!("other:{}", o.path), Kind::Change, o.path.rsplit('/').next().unwrap_or(&o.path))
        })
        .collect();
    [
        Node::section("s:hints", Mark::Warning, l.pick("확인할 곳", "To check"), hints),
        Node::section(
            "s:changed",
            Mark::Changed,
            l.pick("바뀐 진입점", "Changed entry points"),
            part(&|s| s != Status::Affected),
        ),
        Node::section(
            "s:affected",
            Mark::Affected,
            l.pick("영향받는 진입점", "Affected entry points"),
            part(&|s| s == Status::Affected),
        ),
        Node::section(
            "s:unreached",
            Mark::Unreached,
            l.pick("진입점을 찾지 못한 변경", "No entry point found"),
            r.unreached.iter().map(|i| change_node(l, r, *i, "unreached")).collect(),
        ),
        Node::section("s:entity", Mark::Entity, l.pick("엔티티", "Entities"), of(&[ChangeKind::Entity])),
        Node::section(
            "s:config",
            Mark::Config,
            l.pick("설정과 의존성", "Config and dependencies"),
            of(&[ChangeKind::Config, ChangeKind::Dependency]),
        ),
        Node::section("s:others", Mark::File, l.pick("그 밖의 파일", "Other files"), others),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn file_status(s: FileStatus) -> Status {
    match s {
        FileStatus::Added => Status::Added,
        FileStatus::Modified => Status::Changed,
        FileStatus::Deleted => Status::Removed,
    }
}

/// 구조: 모든 진입점과 테이블. 흐름은 펼친 것(`open`)만 만든다.
pub fn structure(l: Lang, ix: &Index, open: &HashSet<String>) -> Vec<Node> {
    let none = HashMap::new();
    let mut groups: BTreeMap<(EntryKind, String), Vec<Node>> = BTreeMap::new();
    for (n, e) in ix.entries.iter().enumerate() {
        let module = ix.module(e.method).unwrap_or("").to_string();
        let id = format!("entry{n}:{}", e.label);
        let (lead, label) = split_label(&e.label);
        let mut x = Node { lead, lazy: true, mark: Mark::Entry(e.kind), ..Node::new(&id, Kind::Entry, label) };
        x.goto = at(ix.method_path(e.method), ix.method(e.method).line, ix.method(e.method).end_line);
        x.details = vec![ix.method_name(e.method)];
        if open.contains(&id) {
            x.lazy = false;
            flatten(flow_node(l, ix, &flow(ix, e.method, &|_| false), &id, &none, None), 1, &mut x.children);
        }
        groups.entry((e.kind, module)).or_default().push(x);
    }
    let mut out: Vec<Node> = groups
        .into_iter()
        .filter_map(|((k, m), v)| {
            let name = text::entry_kind(l, k);
            let label = if m.is_empty() { name.to_string() } else { format!("{name}  {m}") };
            Node::section(&format!("g:{k:?}:{m}"), Mark::Entry(k), &label, v)
        })
        .collect();

    let mut tables: BTreeMap<String, (String, Vec<usize>)> = BTreeMap::new();
    for (i, q) in ix.queries.iter().enumerate() {
        for t in &q.tables {
            tables.entry(t.to_lowercase()).or_insert_with(|| (t.clone(), vec![])).1.push(i);
        }
    }
    let tables = tables
        .into_values()
        .map(|(t, qs)| {
            let id = format!("table:{}", t.to_lowercase());
            let w = qs.iter().filter(|q| ix.queries[**q].write).count();
            let mut x = Node {
                note: format!("{} {}  {} {w}", l.pick("읽기", "read"), qs.len() - w, l.pick("쓰기", "write")),
                lazy: true,
                mark: Mark::Table,
                ..Node::new(&id, Kind::Dir, t)
            };
            if open.contains(&id) {
                x.lazy = false;
                x.children = qs.iter().map(|q| table_query(l, ix, *q, &id)).collect();
            }
            x
        })
        .collect();
    out.extend(Node::section("s:tables", Mark::Table, l.pick("테이블", "Tables"), tables));
    out
}

fn table_query(l: Lang, ix: &Index, q: usize, id: &str) -> Node {
    let y = &ix.queries[q];
    let id = format!("{id}/q{q}");
    let hit = reaching(ix, &[Target::Query(q)]);
    let children = ix
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| hit.contains(&e.method))
        .map(|(n, e)| {
            let (lead, label) = split_label(&e.label);
            Node {
                lead,
                mark: Mark::Entry(e.kind),
                goto: at(ix.method_path(e.method), ix.method(e.method).line, ix.method(e.method).end_line),
                ..Node::new(format!("{id}/e{n}"), Kind::Entry, label)
            }
        })
        .collect();
    Node {
        note: query_note(l, ix, q),
        details: query_details(l, ix, q),
        goto: at(&ix.files[y.file].path, y.line, y.end_line),
        sql: sql_of(y),
        children,
        ..Node::new(&id, Kind::Query, y.name.clone())
    }
}

/// 파일: 읽은 파일만 폴더 구조로. 가운데가 한 갈래인 폴더는 한 줄로 합친다.
pub fn files(p: &Project, r: Option<&Review>) -> Vec<Node> {
    #[derive(Default)]
    struct Dir {
        dirs: BTreeMap<String, Dir>,
        files: Vec<(String, String)>,
    }
    let mut root = Dir::default();
    let mut paths: Vec<&str> = p.files.iter().map(|f| f.path.as_str()).collect();
    let mut status: HashMap<&str, Status> = HashMap::new();
    if let Some(r) = r {
        status.extend(r.others.iter().map(|o| (o.path.as_str(), file_status(o.status))));
        for c in &r.changes {
            status.entry(&c.file).or_insert(Status::Changed);
        }
        paths.extend(r.others.iter().filter(|o| o.status != FileStatus::Deleted).map(|o| o.path.as_str()));
    }
    paths.sort();
    paths.dedup();
    for path in paths {
        let mut d = &mut root;
        let mut parts: Vec<&str> = path.split('/').collect();
        let name = parts.pop().unwrap_or(path);
        for x in parts {
            d = d.dirs.entry(x.to_string()).or_default();
        }
        d.files.push((name.to_string(), path.to_string()));
    }
    fn build(d: &Dir, at_path: &str, status: &HashMap<&str, Status>) -> Vec<Node> {
        let mut out = vec![];
        for (name, mut c) in &d.dirs {
            let mut label = name.clone();
            while c.files.is_empty() && c.dirs.len() == 1 {
                let (n, next) = c.dirs.iter().next().expect("하나 있음");
                label = format!("{label}/{n}");
                c = next;
            }
            let path = format!("{at_path}{label}/");
            let children = build(c, &path, status);
            out.push(Node { children, ..Node::new(format!("dir:{path}"), Kind::Dir, label) });
        }
        for (name, path) in &d.files {
            out.push(Node {
                status: status.get(path.as_str()).copied(),
                goto: Some(Goto { path: path.clone(), line: 1, end_line: 1, removed: false }),
                ..Node::new(format!("file:{path}"), Kind::File, name.clone())
            });
        }
        out
    }
    build(&root, "", &status)
}

/// 검색어에 맞는 줄과 그 조상만 남긴다. 맞는 줄의 아래는 그대로 둔다.
pub fn filter(nodes: Vec<Node>, q: &str) -> Vec<Node> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return nodes;
    }
    fn hit(n: &Node, q: &str) -> bool {
        let t = format!("{} {} {}", n.lead, n.label, n.note).to_lowercase();
        n.kind != Kind::Section && q.split_whitespace().all(|w| t.contains(w))
    }
    fn go(n: Node, q: &str) -> Option<Node> {
        if hit(&n, q) {
            return Some(n);
        }
        // 흐름은 일부만 남기면 앞뒤를 알 수 없으므로 통째로 남기고 펼친다.
        if n.kind == Kind::Entry && n.children.iter().any(|c| hit(c, q)) {
            return Some(Node { open: true, ..n });
        }
        let children: Vec<Node> = n.children.into_iter().filter_map(|c| go(c, q)).collect();
        (!children.is_empty()).then_some(Node { children, open: true, ..n })
    }
    nodes
        .into_iter()
        .filter_map(|n| go(n, &q))
        .map(|mut n| {
            if n.kind == Kind::Section {
                n.note = n.children.len().to_string();
            }
            n
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use beanlens_core::git::ChangedFile;
    use beanlens_core::review::compare;
    use std::path::Path;

    fn project() -> Project {
        Project::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../beanlens-core/tests/fixtures/shop")).unwrap()
    }

    fn dump(n: &[Node]) -> Vec<String> {
        fn go(n: &Node, d: usize, out: &mut Vec<String>) {
            let s = n.status.map(|s| format!(" <{s:?}>")).unwrap_or_default();
            let t = [n.lead.as_str(), &n.label].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
            out.push(format!("{}{t}{s}", "  ".repeat(d + n.level.saturating_sub(1))));
            n.children.iter().for_each(|c| go(c, d + 1, out));
        }
        let mut out = vec![];
        n.iter().for_each(|x| go(x, 0, &mut out));
        out
    }

    /// 기준점에서는 문자열 하나가 달랐던 것으로 본다.
    fn reviewed() -> (Index, Review) {
        let p = project();
        let f = "src/main/java/com/shop/order/OrderServiceImpl.java";
        let now = std::fs::read_to_string(p.root.join(f)).unwrap();
        let old = now.replace("\"CREATED\"", "\"OLD\"");
        let ix = Index::build(&p);
        let c = [ChangedFile { path: f.into(), status: FileStatus::Modified }];
        let r = compare(&ix, "base".into(), &c, HashMap::from([(f.to_string(), old)]));
        (ix, r)
    }

    #[test]
    fn changes_show_flow_with_marks() {
        let (ix, r) = reviewed();
        let n = changes(Lang::Ko, &ix, &r);
        let d = dump(&n);
        assert_eq!(d[0], "영향받는 진입점");
        assert_eq!(d[1], "  POST /api/v1/orders <Affected>");
        assert_eq!(d[3], "      OrderServiceImpl.create <Changed>");
        // 번호가 겹치면 목록에서 엉뚱한 줄이 선택된다.
        let mut ids = vec![];
        n.iter().for_each(|x| x.walk(&mut |n| ids.push(n.id.clone())));
        let all = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all);
    }

    #[test]
    fn structure_is_built_on_demand() {
        let ix = Index::build(&project());
        let n = structure(Lang::Ko, &ix, &HashSet::new());
        assert!(n[0].children.iter().all(|c| c.lazy && c.children.is_empty()));
        let id = n[0].children[0].id.clone();
        let n = structure(Lang::Ko, &ix, &HashSet::from([id, "table:order_history".into()]));
        assert_eq!(n[0].children[0].children[0].label, "OrderController.create");
        // 흐름은 한 줄로 펴져 있다.
        assert!(n[0].children[0].children.iter().all(|c| c.children.is_empty()));
        let t = n.iter().find(|s| s.id == "s:tables").unwrap();
        let h = t.children.iter().find(|t| t.label == "order_history").unwrap();
        assert_eq!(h.children.len(), 3);
        assert!(h.children.iter().any(|q| q.children.iter().any(|e| e.lead == "POST")));
    }

    #[test]
    fn mapper_opens_xml() {
        let ix = Index::build(&project());
        let id = structure(Lang::Ko, &ix, &HashSet::new())[0].children[0].id.clone();
        let n = structure(Lang::Ko, &ix, &HashSet::from([id]));
        let mut found = None;
        n[0].walk(&mut |x| {
            if x.label == "OrderHistoryMapper.insertHistory" {
                found = x.goto.clone();
            }
        });
        assert_eq!(found.unwrap().path, "src/main/resources/mapper/OrderHistoryMapper.xml");
    }

    #[test]
    fn files_join_single_folders() {
        let n = files(&project(), None);
        assert_eq!(n[0].label, "src/main");
        assert!(n.iter().any(|x| x.label == "build.gradle.kts"));
        assert_eq!(n[0].children[0].label, "java/com/shop");
    }

    #[test]
    fn filter_keeps_parents() {
        let ix = Index::build(&project());
        let n = filter(structure(Lang::Ko, &ix, &HashSet::new()), "delete ORDERS");
        assert_eq!(dump(&n), ["API", "  DELETE /api/v1/orders/{id}"]);
        assert_eq!(n[0].note, "1");
        let (ix, r) = reviewed();
        let n = filter(changes(Lang::Ko, &ix, &r), "sms_outbox");
        assert!(dump(&n).iter().any(|l| l.contains("OrderController.create")), "흐름 전체가 남아야 한다");
        assert!(filter(files(&project(), None), "없는파일").is_empty());
    }
}
