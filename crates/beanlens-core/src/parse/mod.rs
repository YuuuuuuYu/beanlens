pub mod config;
pub mod java;
pub mod kotlin;
pub mod lines;
pub mod mybatis;
pub mod sql;

use crate::facts::fingerprint;
use tree_sitter::Node;

pub(crate) fn text<'a>(n: Node, src: &'a str) -> &'a str {
    src.get(n.byte_range()).unwrap_or("")
}

pub(crate) fn line(n: Node) -> u32 {
    n.start_position().row as u32 + 1
}

pub(crate) fn end_line(n: Node) -> u32 {
    n.end_position().row as u32 + 1
}

/// 괄호 같은 기호와 주석을 뺀 자식
pub(crate) fn kids<'a>(n: Node<'a>) -> impl Iterator<Item = Node<'a>> + use<'a> {
    let mut c = n.walk();
    let mut more = c.goto_first_child();
    std::iter::from_fn(move || {
        while more {
            let x = c.node();
            more = c.goto_next_sibling();
            if is_code(x) {
                return Some(x);
            }
        }
        None
    })
}

pub(crate) fn children(n: Node) -> Vec<Node> {
    kids(n).collect()
}

/// `n`과 그 아래의 모든 노드를 위에서 아래로. 재귀하지 않으므로 아무리 깊은 코드에서도 스택이 넘치지 않는다.
pub(crate) fn below<'a>(n: Node<'a>) -> impl Iterator<Item = Node<'a>> + use<'a> {
    let mut c = n.walk();
    let mut next = Some(n);
    std::iter::from_fn(move || {
        let now = next.take()?;
        let mut inside = c.goto_first_child();
        loop {
            while !inside && !c.goto_next_sibling() {
                if !c.goto_parent() {
                    return Some(now);
                }
            }
            if is_code(c.node()) {
                next = Some(c.node());
                return Some(now);
            }
            inside = false;
        }
    })
}

pub(crate) fn child_of_kind<'a>(n: Node<'a>, kinds: &[&str]) -> Option<Node<'a>> {
    kids(n).find(|c| kinds.contains(&c.kind()))
}

/// `a + b + c`의 항. 나무에는 `(a + b) + c`로 겹쳐 있어, 길게 이어 붙인 SQL은 항의 수만큼 깊어진다.
pub(crate) fn sum<'a>(mut n: Node<'a>, kind: &str) -> Vec<Node<'a>> {
    let mut v = vec![];
    while n.kind() == kind && has_token(n, "+") {
        let mut terms = kids(n);
        let Some(first) = terms.next() else { break };
        let mut rest: Vec<Node> = terms.collect();
        rest.reverse();
        v.append(&mut rest);
        n = first;
    }
    v.push(n);
    v.reverse();
    v
}

/// 식을 있는 그대로 담는다. 읽지 못했다는 표시로만 쓰므로 앞부분이면 된다.
pub(crate) fn other(n: Node, src: &str) -> crate::facts::Expr {
    crate::facts::Expr::Other(text(n, src).chars().take(200).collect())
}

pub(crate) fn has_token(n: Node, token: &str) -> bool {
    let mut c = n.walk();
    n.children(&mut c).any(|c| c.kind() == token)
}

fn is_code(n: Node) -> bool {
    n.is_named() && !is_comment(n)
}

fn is_comment(n: Node) -> bool {
    n.kind().contains("comment")
}

/// 주석과 공백을 뺀 토큰. `skip`이 참인 하위 노드는 통째로 건너뛴다.
pub(crate) fn tokens<'a>(n: Node, src: &'a str, skip: &dyn Fn(Node) -> bool, out: &mut Vec<&'a str>) {
    let mut c = n.walk();
    loop {
        let n = c.node();
        let stop = is_comment(n) || skip(n);
        // 문자열은 안의 공백도 의미가 있으므로 통째로 넣는다.
        if !stop && !n.kind().contains("string_literal") && c.goto_first_child() {
            continue;
        }
        if !stop {
            let t = text(n, src).trim();
            // 세미콜론과 끝 쉼표는 Kotlin 보정과 서식 차이로 생길 수 있다.
            if !t.is_empty() && t != ";" {
                out.push(t);
            }
        }
        while !c.goto_next_sibling() {
            if !c.goto_parent() {
                return;
            }
        }
    }
}

pub(crate) fn node_fp(n: Node, src: &str) -> u64 {
    node_fp_skip(n, src, &|_| false)
}

pub(crate) fn node_fp_skip(n: Node, src: &str, skip: &dyn Fn(Node) -> bool) -> u64 {
    let mut v = vec![];
    tokens(n, src, skip, &mut v);
    fingerprint(v)
}

/// 메서드에 나오는 이름들. 타입을 다 읽은 뒤 [`keep_fields`]로 필드만 남긴다.
pub(crate) fn names(n: Node, src: &str) -> Vec<String> {
    let mut v = vec![];
    tokens(n, src, &|_| false, &mut v);
    v.retain(|t| t.starts_with(|c: char| c.is_alphabetic() || c == '_'));
    v.sort();
    v.dedup();
    v.into_iter().map(str::to_string).collect()
}

pub(crate) fn keep_fields(t: &mut crate::facts::TypeDecl) {
    let fields: std::collections::HashSet<&str> = t.fields.iter().map(|f| f.name.as_str()).collect();
    for m in &mut t.methods {
        m.uses.retain(|n| fields.contains(n.as_str()));
        m.uses.shrink_to_fit();
    }
}

/// Java/Kotlin 문자열의 이스케이프를 푼다.
pub(crate) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('u') => {
                let hex: String = it.by_ref().take(4).collect();
                if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(c)
                }
            }
            Some(c) => out.push(c),
            None => {}
        }
    }
    out
}
