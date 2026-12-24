//! 한 메서드에서 시작해 쿼리와 테이블까지 이어지는 흐름.

use crate::index::{BeanKind, Index, Origin, Target};
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct FlowNode {
    pub target: Target,
    pub sure: bool,
    /// 부르는 쪽의 줄
    pub line: u32,
    /// 위에서 이미 펼친 메서드라 아래를 생략했다
    pub repeated: bool,
    pub children: Vec<FlowNode>,
}

const MAX_NODES: usize = 3000;

/// `keep`에 해당하는 노드는 보여줄 이유가 없어 보여도 남긴다(바뀐 메서드 등).
pub fn flow(ix: &Index, method: usize, keep: &dyn Fn(Target) -> bool) -> FlowNode {
    let mut seen = HashSet::from([method]);
    let mut budget = MAX_NODES;
    let children = expand(ix, method, keep, &mut seen, &mut budget);
    FlowNode { target: Target::Method(method), sure: true, line: ix.method(method).line, repeated: false, children }
}

fn expand(
    ix: &Index,
    m: usize,
    keep: &dyn Fn(Target) -> bool,
    seen: &mut HashSet<usize>,
    budget: &mut usize,
) -> Vec<FlowNode> {
    let mut out = vec![];
    for e in &ix.edges[m] {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        let mut n = FlowNode { target: e.to, sure: e.sure, line: e.line, repeated: false, children: vec![] };
        if let Target::Method(c) = e.to {
            if seen.insert(c) {
                n.children = expand(ix, c, keep, seen, budget);
            } else {
                n.repeated = !ix.edges[c].is_empty();
            }
            // 값 객체의 메서드나 아무 데도 이어지지 않는 도우미는 흐름을 읽는 데 방해가 된다.
            let same_class = ix.methods[c].ty == ix.methods[m].ty;
            let bean = ix.bean(ix.methods[c].ty).is_some() && !same_class;
            if n.children.is_empty() && !bean && !keep(e.to) {
                continue;
            }
        }
        out.push(n);
    }
    out
}

impl FlowNode {
    /// 매퍼/저장소 메서드와 그 쿼리는 한 줄로 합쳐 보여준다. 합칠 수 있으면 쿼리 번호를 돌려준다.
    pub fn merged_query(&self, ix: &Index) -> Option<usize> {
        let Target::Method(m) = self.target else { return None };
        let [FlowNode { target: Target::Query(q), .. }] = self.children.as_slice() else { return None };
        let mapper = !ix.method(m).has_body
            && ix.bean(ix.methods[m].ty).is_some_and(|b| matches!(b.kind, BeanKind::Mapper | BeanKind::Repository));
        // QueryDSL처럼 메서드 본문이 곧 쿼리인 경우
        let same = ix.queries[*q].origin == Origin::Querydsl;
        (mapper || same).then_some(*q)
    }

    pub fn walk(&self, f: &mut dyn FnMut(&FlowNode)) {
        f(self);
        self.children.iter().for_each(|c| c.walk(f));
    }

    pub fn tables(&self, ix: &Index) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        self.walk(&mut |n| {
            if let Target::Query(q) = n.target {
                for t in &ix.queries[q].tables {
                    if !out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                        out.push(t.clone());
                    }
                }
            }
        });
        out
    }
}

/// `targets`에 닿는 모든 메서드(자기 자신 포함)
pub fn reaching(ix: &Index, targets: &[Target]) -> HashSet<usize> {
    let mut seen = HashSet::new();
    let mut work = vec![];
    for t in targets {
        match t {
            Target::Method(m) => work.push(*m),
            Target::Query(q) => work.extend(&ix.query_callers[*q]),
        }
    }
    while let Some(m) = work.pop() {
        if seen.insert(m) {
            work.extend(&ix.callers[m]);
        }
    }
    seen
}
