//! 코드 정리. 확실한 것만 한다: 블록 들여쓰기, 줄 끝 공백, 파일 끝 줄바꿈, import 순서.
//!
//! 줄을 나누거나 합치지 않는다. 정리한 뒤 공백을 뺀 내용이 달라지면 결과를 버린다.

use crate::facts::Lang;
use crate::parse::kotlin;
use crate::project::read_lossy;
use crate::run::{Origin, RunConfig, RunKind};
use crate::style::{self, Style};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use tree_sitter::{Node, Parser, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failed {
    /// 구문 오류가 있어 블록을 믿을 수 없다
    Syntax,
    /// 정리한 결과가 원래 코드와 달라졌다. 이 도구의 버그이므로 버린다
    Changed,
}

/// 파일 하나를 프로젝트 설정에 맞게 정리한다. `rows`(1부터)가 없으면 파일 전체.
pub fn file(root: &Path, path: &str, src: &str, rows: Option<&[RangeInclusive<u32>]>) -> Result<String, Failed> {
    let lang = match path.rsplit('.').next() {
        Some("java") => Some(Lang::Java),
        Some("kt" | "kts") => Some(Lang::Kotlin),
        _ => None,
    };
    tidy(lang, src, &style::style(root, path, src), rows)
}

/// `old`와 견주어 새로 생기거나 바뀐 줄(1부터). 아주 많이 다르면 가운데를 통째로 바뀐 것으로 본다.
pub fn changed_rows(old: &str, new: &str) -> Vec<RangeInclusive<u32>> {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let same = common(a, b).unwrap_or_default();
    let mut out: Vec<RangeInclusive<u32>> = vec![];
    for r in (0..b.len()).filter(|r| same.binary_search(r).is_err()) {
        let n = (head + r) as u32 + 1;
        match out.last_mut() {
            Some(l) if *l.end() + 1 == n => *l = *l.start()..=n,
            _ => out.push(n..=n),
        }
    }
    out
}

/// 두 글에 순서대로 함께 있는 줄의 `b` 쪽 번호 (Myers). 너무 많이 다르면 `None`.
fn common(a: &[&str], b: &[&str]) -> Option<Vec<usize>> {
    const MAX: isize = 1500;
    let (n, m) = (a.len() as isize, b.len() as isize);
    let limit = (n + m).min(MAX);
    let mut v = vec![0isize; 2 * limit as usize + 3];
    let mut trace = vec![];
    let at = |k: isize| (k + limit + 1) as usize;
    for d in 0..=limit {
        trace.push(v.clone());
        for k in (-d..=d).step_by(2) {
            let down = k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]);
            let mut x = if down { v[at(k + 1)] } else { v[at(k - 1)] + 1 };
            while x < n && x - k < m && a[x as usize] == b[(x - k) as usize] {
                x += 1;
            }
            v[at(k)] = x;
            if x >= n && x - k >= m {
                // 지나온 길을 거꾸로 따라가며 같은 줄을 모은다.
                let (mut x, mut y, mut out) = (n, m, vec![]);
                for d in (0..=d).rev() {
                    let v = &trace[d as usize];
                    let k = x - y;
                    let down = k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]);
                    let pk = if down { k + 1 } else { k - 1 };
                    let px = if d == 0 { 0 } else { v[at(pk)] };
                    let py = if d == 0 { 0 } else { px - pk };
                    while x > px && y > py {
                        (x, y) = (x - 1, y - 1);
                        out.push(y as usize);
                    }
                    (x, y) = (px, py);
                }
                out.sort_unstable();
                return Some(out);
            }
        }
    }
    None
}

/// `lang`이 없으면 줄 끝 공백과 파일 끝 줄바꿈만 다룬다.
pub fn tidy(lang: Option<Lang>, src: &str, st: &Style, rows: Option<&[RangeInclusive<u32>]>) -> Result<String, Failed> {
    let mut src = src.to_string();
    if lang == Some(Lang::Java)
        && let Some(order) = &st.imports
        && let Some(s) = imports(&src, order, rows)
    {
        src = s;
    }
    let ends: Vec<(&str, &str)> = src.split_inclusive('\n').map(split_end).collect();
    let scope = rows.map(|v| scope(v, &ends));
    let on = |r: usize| scope.as_ref().is_none_or(|s| s[r]);
    let mut plan = Plan::new(ends.len());
    if let Some(l) = lang {
        let tree = parse(l, &src).filter(|t| !t.root_node().has_error()).ok_or(Failed::Syntax)?;
        plan.walk(tree.root_node(), &src, 0);
    }
    let text: Vec<&str> = ends.iter().map(|e| e.0).collect();
    let mut out = String::with_capacity(src.len());
    let mut shift = vec![0isize; text.len()];
    let mut width: Vec<usize> = text.iter().map(|l| columns(l, st.indent.size)).collect();
    for (r, (line, end)) in ends.iter().enumerate() {
        let body = line.trim_start();
        if plan.frozen[r] || !on(r) || (lang.is_none() && !body.is_empty()) {
            out.push_str(if plan.frozen[r] || !on(r) { line } else { line.trim_end() });
        } else if !body.is_empty() {
            let old = width[r];
            let new = match &plan.rules[r] {
                Some(rule) => rule.target(old, &width, st),
                // 이어지는 줄은 첫 줄이 움직인 만큼만 움직인다.
                None => plan.anchor[r].map_or(old, |a| old.saturating_add_signed(shift[a])),
            };
            shift[r] = new as isize - old as isize;
            width[r] = new;
            let lead = &line[..line.len() - body.len()];
            // 들여쓰기 글자가 설정과 하나도 맞지 않으면 바꾼다.
            let wrong =
                !lead.is_empty() && !lead.contains(if st.indent.tabs { '\t' } else { ' ' }) && new >= st.indent.size;
            if new != old || wrong {
                let tabs = if st.indent.tabs { new / st.indent.size } else { 0 };
                out.push_str(&"\t".repeat(tabs));
                out.push_str(&" ".repeat(new - tabs * st.indent.size));
            } else {
                out.push_str(lead);
            }
            out.push_str(if st.trim { body.trim_end() } else { body });
        }
        out.push_str(end);
    }
    let last = ends.len().saturating_sub(1);
    if st.final_newline && !out.is_empty() && !out.ends_with('\n') && on(last) {
        out.push_str(if src.contains("\r\n") { "\r\n" } else { "\n" });
    }
    if same_code(&src, &out) { Ok(out) } else { Err(Failed::Changed) }
}

fn parse(l: Lang, src: &str) -> Option<Tree> {
    if l == Lang::Kotlin {
        return kotlin::tree(src);
    }
    let mut p = Parser::new();
    p.set_language(&tree_sitter_java::LANGUAGE.into()).ok()?;
    p.parse(src, None)
}

/// 다룰 줄. 닫는 괄호만 있는 줄은 모두 비슷해서 diff가 옆 줄과 바꿔 짝짓는다. 바뀐 줄에 붙은 것은 함께 본다.
fn scope(rows: &[RangeInclusive<u32>], lines: &[(&str, &str)]) -> Vec<bool> {
    let mut on = vec![false; lines.len()];
    let closes = |r: usize| {
        let t = lines[r].0.trim();
        !t.is_empty() && t.chars().all(|c| "}); ,".contains(c))
    };
    for x in rows {
        let (a, b) = ((*x.start() as usize).max(1) - 1, (*x.end() as usize).min(lines.len()));
        (a..b).for_each(|r| on[r] = true);
        (b..lines.len()).take_while(|r| closes(*r)).for_each(|r| on[r] = true);
        (0..a.min(lines.len())).rev().take_while(|r| closes(*r)).for_each(|r| on[r] = true);
    }
    on
}

fn split_end(l: &str) -> (&str, &str) {
    let t = l.strip_suffix('\n').map(|t| t.strip_suffix('\r').unwrap_or(t)).unwrap_or(l);
    (t, &l[t.len()..])
}

fn columns(l: &str, tab: usize) -> usize {
    l.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .fold(0, |n, c| if c == '\t' { (n / tab + 1) * tab } else { n + 1 })
}

fn same_code(a: &str, b: &str) -> bool {
    a.chars().filter(|c| !c.is_whitespace()).eq(b.chars().filter(|c| !c.is_whitespace()))
}

/// 괄호와 주석까지 모두
fn children(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.children(&mut c).collect()
}

/// 식이 들어 있는 문장이나 선언의 첫 줄
fn statement(mut n: Node) -> usize {
    while let Some(p) = n.parent().filter(|p| {
        !matches!(p.kind(), "statements" | "block" | "source_file" | "program" | "switch_block_statement_group")
            && !p.kind().ends_with("_body")
    }) {
        n = p;
    }
    n.start_position().row
}

/// 줄의 첫 글자에서 시작하는가
fn leads(n: Node, src: &str) -> bool {
    let first = src[..n.start_byte()].rfind('\n').map_or(0, |i| i + 1);
    src[first..n.start_byte()].trim().is_empty()
}

/// 줄 하나의 들여쓰기 규칙
#[derive(Debug, Clone)]
struct Rule {
    /// 기준이 되는 줄. 첫째가 우선이고, 나머지와 이미 맞으면 그대로 둔다
    bases: Vec<usize>,
    levels: Level,
    /// `//`로 막아 둔 코드는 맨 앞에 두기도 한다
    may_be_flush: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Level {
    Exact(usize),
    /// `case`는 설정에 따라 다르다. 설정이 없으면 둘 다 받아들인다
    Case,
    Either(usize, usize),
    /// 블록 주석의 ` *` 줄. 여는 `/`보다 한 칸 안쪽
    Star,
}

impl Rule {
    fn target(&self, old: usize, width: &[usize], st: &Style) -> usize {
        let size = st.indent.size;
        let (first, second) = match (self.levels, st.indent_case) {
            (Level::Exact(n), _) => (n, None),
            (Level::Either(a, b), _) => (a, Some(b)),
            (Level::Case, Some(yes)) => (yes as usize, None),
            (Level::Case, None) => (1, Some(0)),
            (Level::Star, _) => (0, None),
        };
        if self.levels == Level::Star {
            return width[self.bases[0]] + 1;
        }
        if self.may_be_flush && old == 0 {
            return 0;
        }
        let base = |b: &usize| width.get(*b).copied().unwrap_or(0);
        if self.bases.is_empty() {
            return first * size;
        }
        let fits = |b: &usize| old == base(b) + first * size || second.is_some_and(|s| old == base(b) + s * size);
        if self.bases.iter().any(fits) { old } else { base(&self.bases[0]) + first * size }
    }
}

struct Plan {
    rules: Vec<Option<Rule>>,
    /// 이어지는 줄이 따라가는 첫 줄
    anchor: Vec<Option<usize>>,
    /// 여러 줄 문자열의 안쪽
    frozen: Vec<bool>,
    /// 그 줄의 첫 글자를 이미 다른 규칙이 가져갔는가는 `rules`로 안다
    lines: usize,
}

impl Plan {
    fn new(lines: usize) -> Self {
        Self { rules: vec![None; lines], anchor: vec![None; lines], frozen: vec![false; lines], lines }
    }

    /// 노드가 줄의 첫 글자에서 시작할 때만 규칙을 단다.
    fn set(&mut self, n: Node, src: &str, bases: &[usize], levels: Level) {
        let row = n.start_position().row;
        let leads_line = leads(n, src);
        if leads_line
            && row < self.lines
            && let Some(first) = self.trailing_comment(n, src)
        {
            self.anchor[row] = Some(first);
            return;
        }
        if row < self.lines && leads_line {
            // 기준은 자기보다 위에 있는 줄이어야 한다.
            let mut b: Vec<usize> = bases.iter().copied().filter(|b| *b < row).collect();
            b.dedup();
            if b.is_empty() && !bases.is_empty() {
                return;
            }
            let may_be_flush = n.kind().contains("comment") && !src[n.byte_range()].starts_with("/**");
            self.rules[row] = Some(Rule { bases: b, levels, may_be_flush });
        }
        let below = row + 1..=n.end_position().row.min(self.lines.saturating_sub(1));
        for r in below.clone() {
            self.anchor[r] = Some(row);
        }
        // 모든 줄이 `*`로 시작할 때만 나란히 맞춘다. 아니면 안에 코드나 그림이 있을 수 있다.
        let text = &src[n.byte_range()];
        if leads_line && text.starts_with("/*") && text.lines().skip(1).all(|l| l.trim_start().starts_with('*')) {
            for r in below {
                self.rules[r] = Some(Rule { bases: vec![row], levels: Level::Star, may_be_flush: false });
            }
        }
    }

    /// 줄 끝 주석을 다음 줄에 이어 썼으면 그 주석이 시작된 줄
    fn trailing_comment(&self, n: Node, src: &str) -> Option<usize> {
        let p = n.prev_sibling().filter(|p| n.kind().contains("comment") && p.kind() == n.kind())?;
        let above = p.start_position().row;
        if above + 1 != n.start_position().row {
            return None;
        }
        let first = if !leads(p, src) {
            above
        } else if self.rules[above].is_none() {
            self.anchor[above]?
        } else {
            return None;
        };
        // 문장과 같은 칸에서 시작하면 새 주석이다.
        let code = src.lines().nth(first)?;
        (n.start_position().column > code.len() - code.trim_start().len()).then_some(first)
    }

    fn walk(&mut self, n: Node, src: &str, depth: usize) {
        // 아주 깊은 식에서도 스택이 넘치지 않게 한다.
        if depth > 400 {
            return;
        }
        let kind = n.kind();
        let row = n.start_position().row;
        if kind == "text_block" || kind.contains("string_literal") {
            for r in row + 1..=n.end_position().row.min(self.lines.saturating_sub(1)) {
                self.frozen[r] = true;
            }
            // 여는 따옴표 뒤의 공백도 문자열일 수 있다.
            if n.end_position().row > row {
                self.frozen[row] = true;
            }
        }
        let kids = children(n);
        match kind {
            "program" | "source_file" => {
                let mut before = None;
                for c in &kids {
                    if !self.accessor(*c, &mut before) {
                        self.set(*c, src, &[], Level::Exact(0));
                    }
                }
            }
            "switch_block_statement_group" => {
                for c in kids.iter().filter(|c| c.is_named() && c.kind() != "switch_label") {
                    // 다음 `case`를 설명하는 주석은 앞 묶음의 끝에 붙는다.
                    let l = if c.kind().contains("comment") { Level::Either(1, 0) } else { Level::Exact(1) };
                    self.set(*c, src, &[row], l);
                }
            }
            "import_list" => kids.iter().for_each(|c| self.set(*c, src, &[], Level::Exact(0))),
            // Kotlin은 `(` 뒤에서 줄을 바꾸면 한 단계만 들인다. Java는 도구마다 달라 정하지 않는다.
            "value_arguments" | "function_value_parameters" | "class_parameters" | "primary_constructor" => {
                let open = kids.iter().find(|c| c.kind() == "(").map(|c| c.end_byte());
                if open.is_some_and(|o| src[o..].lines().next().is_some_and(|l| l.trim().is_empty())) {
                    for c in &kids {
                        let after = src[c.end_byte()..].trim_start_matches([' ', '\t']);
                        if c.is_named() || !after.starts_with('.') {
                            self.set(*c, src, &[row, statement(n)], Level::Exact(c.is_named() as usize));
                        }
                    }
                }
            }
            _ => {}
        }
        self.block(n, &kids, src);
        self.annotated(n, &kids, src);
        self.unbraced(n, src);
        for c in kids {
            self.walk(c, src, depth + 1);
        }
    }

    /// Kotlin의 `get()`은 구문 트리에서 속성의 다음 형제다. 속성이 움직인 만큼 따라간다.
    fn accessor(&mut self, c: Node, before: &mut Option<usize>) -> bool {
        if matches!(c.kind(), "getter" | "setter") {
            for r in c.start_position().row..=c.end_position().row.min(self.lines.saturating_sub(1)) {
                self.anchor[r] = before.filter(|b| *b < r);
            }
            return true;
        }
        if c.is_named() && !c.kind().contains("comment") {
            *before = Some(c.start_position().row);
        }
        false
    }

    /// `{`와 `}`를 직접 가진 노드의 안쪽
    fn block(&mut self, n: Node, kids: &[Node], src: &str) {
        let kind = n.kind();
        if kind.contains("array_initializer") {
            return;
        }
        let Some(open) = kids.iter().position(|c| c.kind() == "{") else { return };
        let open_row = kids[open].start_position().row;
        let parent = n.parent();
        let up = parent.map(|p| p.kind()).unwrap_or("");
        let part = matches!(
            kind,
            "block"
                | "constructor_body"
                | "class_body"
                | "interface_body"
                | "enum_body"
                | "annotation_type_body"
                | "function_body"
                | "control_structure_body"
                | "enum_class_body"
                | "switch_block"
        ) && !up.ends_with("_body")
            && !matches!(up, "block" | "constructor_body" | "switch_block_statement_group" | "switch_rule");
        let owner = parent.filter(|_| part).unwrap_or(n).start_position().row;
        // 식 안의 블록은 여는 괄호가 있는 줄을 따른다.
        let in_expression = matches!(kind, "lambda_literal" | "when_expression" | "switch_block")
            || matches!(
                up,
                "lambda_expression" | "object_literal" | "object_creation_expression" | "anonymous_function"
            );
        // 여러 줄 식의 끝에 달린 블록은 문장의 첫 줄에 맞추기도 한다.
        let bases: &[usize] = if in_expression { &[open_row, owner, statement(n)] } else { &[owner] };
        // `catch`, `else`가 새 줄에서 시작하면 그 문장과 나란히 둔다.
        for c in kids.iter().filter(|c| {
            matches!(c.kind(), "else" | "catch_clause" | "finally_clause" | "catch_block" | "finally_block" | "while")
        }) {
            self.set(*c, src, bases, Level::Exact(0));
        }
        if open_row > owner {
            self.set(kids[open], src, &[owner], Level::Either(0, 1));
        }
        let mut before = None;
        for c in &kids[open + 1..] {
            if self.accessor(*c, &mut before) {
                continue;
            }
            match c.kind() {
                "}" => {
                    self.set(*c, src, bases, Level::Exact(0));
                    break;
                }
                "statements" => {
                    let mut before = None;
                    for s in children(*c) {
                        if !self.accessor(s, &mut before) {
                            self.set(s, src, bases, Level::Exact(1));
                        }
                    }
                }
                "enum_body_declarations" => {
                    for s in children(*c) {
                        self.set(s, src, bases, Level::Exact(1));
                    }
                }
                "switch_block_statement_group" | "switch_rule" => self.set(*c, src, bases, Level::Case),
                k if kind == "switch_block" && k.contains("comment") => self.set(*c, src, bases, Level::Either(1, 0)),
                _ if c.is_named() => self.set(*c, src, bases, Level::Exact(1)),
                _ => {}
            }
        }
    }

    /// 애너테이션을 줄마다 적은 선언은 모두 나란히 둔다.
    fn annotated(&mut self, n: Node, kids: &[Node], src: &str) {
        let decl = n.kind().ends_with("_declaration") || matches!(n.kind(), "secondary_constructor" | "enum_entry");
        let Some(m) = kids.iter().position(|c| c.kind() == "modifiers").filter(|_| decl) else { return };
        let row = n.start_position().row;
        for c in children(kids[m]) {
            if c.start_position().row > row {
                self.set(c, src, &[row], Level::Exact(0));
            }
        }
        if let Some(next) = kids.get(m + 1).filter(|c| c.start_position().row > row) {
            // 뒤이은 줄이 이 줄을 따라가게 한다. 선언 전체가 함께 움직인다.
            let (first, end) = (next.start_position().row, n.end_position().row.min(self.lines.saturating_sub(1)));
            self.set(*next, src, &[row], Level::Exact(0));
            if first < end {
                self.anchor[first + 1..=end].fill(Some(first));
            }
        }
    }

    /// 괄호 없이 새 줄에 적은 `if`, `for`의 몸
    fn unbraced(&mut self, n: Node, src: &str) {
        let row = n.start_position().row;
        let bodies: Vec<Node> = match n.kind() {
            "if_statement" => ["consequence", "alternative"].iter().filter_map(|f| n.child_by_field_name(f)).collect(),
            "for_statement" | "enhanced_for_statement" | "while_statement" | "do_statement" => {
                n.child_by_field_name("body").into_iter().collect()
            }
            _ => return,
        };
        for b in bodies.into_iter().filter(|b| b.kind() != "block" && b.start_position().row > row) {
            let l = if b.kind() == "if_statement" { Level::Either(1, 0) } else { Level::Exact(1) };
            self.set(b, src, &[row], l);
        }
        for c in children(n).iter().filter(|c| matches!(c.kind(), "else" | "while") && c.start_position().row > row) {
            self.set(*c, src, &[row], Level::Exact(0));
        }
    }
}

// ── import 순서 ─────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot {
    Blank,
    /// 이름이 비어 있으면 나머지 전부
    Package {
        name: String,
        is_static: bool,
    },
}

/// 순서를 정할 수 없거나 import 사이에 주석이 있으면 손대지 않는다.
fn imports(src: &str, order: &[Slot], rows: Option<&[RangeInclusive<u32>]>) -> Option<String> {
    let lines: Vec<(&str, &str)> = src.split_inclusive('\n').map(split_end).collect();
    let is = |l: &str| l.starts_with("import ") && l.trim_end().ends_with(';');
    let first = lines.iter().position(|(l, _)| is(l))?;
    let last = lines.iter().rposition(|(l, _)| is(l))?;
    if !lines[first..=last].iter().all(|(l, _)| is(l) || l.trim().is_empty()) {
        return None;
    }
    if rows.is_some_and(|v| !v.iter().any(|r| *r.start() <= last as u32 + 1 && *r.end() > first as u32)) {
        return None;
    }
    let mut groups: Vec<Vec<(&str, &str)>> = vec![vec![]; order.len()];
    for (l, _) in lines[first..=last].iter().filter(|(l, _)| is(l)) {
        let t = l.trim_end().trim_start_matches("import ").trim_start();
        let (t, st) = t.strip_prefix("static ").map_or((t, false), |t| (t.trim_start(), true));
        let name = t.trim_end_matches(';').trim();
        // 가장 길게 맞는 칸에 넣는다.
        let slot = order
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match s {
                Slot::Package { name: p, is_static } if *is_static == st => {
                    let hit = p.is_empty() || name.strip_prefix(p.as_str()).is_some_and(|r| r.starts_with('.'));
                    hit.then_some((p.len(), i))
                }
                _ => None,
            })
            .max_by_key(|(n, i)| (*n, usize::MAX - i))?
            .1;
        groups[slot].push((name, l.trim_end()));
    }
    let end = lines[first].1;
    let mut out: Vec<&str> = vec![];
    let mut gap = false;
    for (s, g) in order.iter().zip(&mut groups) {
        if *s == Slot::Blank {
            gap = true;
            continue;
        }
        if g.is_empty() {
            continue;
        }
        // 안쪽 순서는 도구마다 조금씩 달라서, 이미 한 방식으로 정렬돼 있으면 그대로 둔다.
        let split = |n: &'_ str| n.rsplit_once('.').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_default();
        let fold = |n: &str| n.to_lowercase();
        let sorted = g.is_sorted_by(|a, b| a.0 <= b.0)
            || g.is_sorted_by(|a, b| split(a.0) <= split(b.0))
            || g.is_sorted_by(|a, b| fold(a.0) <= fold(b.0));
        if !sorted {
            g.sort_by(|a, b| a.0.cmp(b.0));
        }
        if gap && !out.is_empty() {
            out.push("");
        }
        gap = false;
        out.extend(g.iter().map(|x| x.1));
    }
    let head: String = lines[..first].iter().flat_map(|(l, e)| [*l, *e]).collect();
    let tail: String = lines[last + 1..].iter().flat_map(|(l, e)| [*l, *e]).collect();
    let new = format!("{head}{}{}{tail}", out.join(end), lines[last].1);
    // 순서만 바뀌어야 한다. 한 줄이라도 사라지거나 생기면 쓰지 않는다.
    let set = |s: &str| {
        let mut v: Vec<String> = s.lines().map(|l| l.trim_end().to_string()).filter(|l| !l.is_empty()).collect();
        v.sort_unstable();
        v
    };
    (new != src && set(&new) == set(src)).then_some(new)
}

// ── 프로젝트의 포맷터 ───────────────────────────────────────

/// 빌드에 포맷터가 있으면 그것을 실행하는 구성. 팀이 정한 규칙은 여기에 있다.
pub fn project_formatter(root: &Path, path: &str) -> Option<RunConfig> {
    const GRADLE: [(&str, &str); 3] =
        [("spotless", "spotlessApply"), ("ktlint", "ktlintFormat"), ("io.spring.javaformat", "format")];
    const MAVEN: [(&str, &str); 4] = [
        ("spotless-maven-plugin", "spotless:apply"),
        ("spring-javaformat-maven-plugin", "spring-javaformat:apply"),
        ("formatter-maven-plugin", "formatter:format"),
        ("fmt-maven-plugin", "com.spotify.fmt:fmt-maven-plugin:format"),
    ];
    let full = root.join(path);
    let dirs: Vec<&Path> = full.ancestors().skip(1).take_while(|d| d.starts_with(root)).collect();
    let read = |d: &Path, names: &[&str]| -> String {
        let all = names.iter().filter_map(|n| read_lossy(&d.join(n)));
        // 주석으로 막아 둔 것은 세지 않는다.
        all.flat_map(|s| {
            s.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n").into_bytes()
        })
        .map(char::from)
        .collect()
    };
    let found = |wrapper: &str, files: &[&str], tools: &[(&str, &str)]| -> Option<(PathBuf, String)> {
        let text: String = dirs.iter().map(|d| read(d, files)).collect();
        let (_, task) = tools.iter().find(|(k, _)| text.contains(k))?;
        let has = |d: &&&Path| files.iter().chain([&wrapper]).any(|f| d.join(f).is_file());
        Some((dirs.iter().rev().find(has)?.to_path_buf(), task.to_string()))
    };
    let gradle =
        found("gradlew", &["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"], &GRADLE);
    let maven = || found("mvnw", &["pom.xml"], &MAVEN).map(|(d, g)| (d, g.clone(), RunKind::Maven { goals: vec![g] }));
    let (cwd, name, kind) = gradle.map(|(d, t)| (d, t.clone(), RunKind::Gradle { tasks: vec![t] })).or_else(maven)?;
    Some(RunConfig { name, origin: Origin::Source, kind, env: vec![], cwd: Some(cwd), notes: vec![] })
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::style::Indent;

    fn st() -> Style {
        Style {
            indent: Indent { size: 4, tabs: false },
            indent_case: None,
            trim: true,
            final_newline: true,
            imports: None,
        }
    }

    fn java(s: &str) -> String {
        tidy(Some(Lang::Java), s, &st(), None).unwrap()
    }

    #[test]
    fn repairs_java_indentation() {
        let messy = "\
class A {
  @Transactional
      @Deprecated
  public void place(Order o,
                    int count) {~~
        // 설명
      if (count > 0) {
    repo.find(o)
        .map(x -> {
            return x;
        })
        .get();
          } else
      log(1);
      switch (count) {
          case 1:
          go();
          break;
          default:
      }
  }
//    void old() {}
}";
        let messy = &messy.replace('~', " ");
        let want = "\
class A {
    @Transactional
    @Deprecated
    public void place(Order o,
                      int count) {
        // 설명
        if (count > 0) {
            repo.find(o)
                .map(x -> {
                    return x;
                })
                .get();
        } else
            log(1);
        switch (count) {
            case 1:
                go();
                break;
            default:
        }
    }
//    void old() {}
}
";
        assert_eq!(java(messy), want);
        assert_eq!(java(want), want);
    }

    #[test]
    fn keeps_strings_and_accepted_styles() {
        let s = "\
class A {
    String q = \"\"\"
  select *~~~
      from a
        \"\"\";

    int[] a = {
      1,
         2
    };

    void a() {
        switch (x) {
        case 1:
            go();
        // 다음 것
        case 2:
            go();
        }
        executor.submit(() -> {
                go();
            }
        );
        new Thread(new Runnable() {
            public void run() {
                go();
            }
        });
    }
}
";
        let t = java(&s.replace('~', " "));
        assert!(t.contains("  select *   \n      from a\n"));
        assert!(t.contains("        case 1:\n            go();\n        // 다음 것\n"), "{t}");
        assert!(t.contains("      1,\n         2\n"));
        assert_eq!(java(&t), t);
    }

    #[test]
    fn aligns_doc_comments_and_brackets_next_to_a_change() {
        let s = "/**\n* a\n    */\nclass A {\n    /*\n  그림\n    */\n    void a() {\n        if (b) {\n        }\n      c();\n        }\n}\n";
        let want = "/**\n * a\n */\nclass A {\n    /*\n  그림\n    */\n    void a() {\n        if (b) {\n        }\n        c();\n    }\n}\n";
        assert_eq!(java(s), want);
        assert!(tidy(Some(Lang::Java), s, &st(), Some(&[11..=11])).unwrap().ends_with("        c();\n    }\n}\n"));
    }

    #[test]
    fn only_touches_the_given_rows() {
        let s = "class A {\n  int a;  \n  int b;  \n}\n";
        let t = tidy(Some(Lang::Java), s, &st(), Some(&[3..=3])).unwrap();
        assert_eq!(t, "class A {\n  int a;  \n    int b;\n}\n");
    }

    #[test]
    fn follows_the_line_a_comment_or_getter_belongs_to() {
        let s = "\
class A {
    int a; // 길게
           // 이어서
           // 끝까지
    // 따로
      // 따로
}
";
        assert_eq!(java(s), s.replace("      // 따로", "    // 따로"));
        let k = "val a: Int\n    get() = 1\n\nclass B {\n  val b\n      get() {\n      return 1\n  }\n}\n";
        let want =
            "val a: Int\n    get() = 1\n\nclass B {\n    val b\n        get() {\n            return 1\n        }\n}\n";
        assert_eq!(tidy(Some(Lang::Kotlin), k, &st(), None).unwrap(), want);
    }

    #[test]
    fn follows_tabs_and_line_endings() {
        let tabs = Style { indent: Indent { size: 4, tabs: true }, ..st() };
        let s = "class A {\r\n    void a() {\r\n        b(1,\r\n          2);\r\n    }\r\n}";
        let t = tidy(Some(Lang::Java), s, &tabs, None).unwrap();
        assert_eq!(t, "class A {\r\n\tvoid a() {\r\n\t\tb(1,\r\n\t\t  2);\r\n\t}\r\n}\r\n");
    }

    #[test]
    fn repairs_kotlin_indentation() {
        let messy = "\
class A {
  @X
  val a: Int
      get() = 1

  fun f(): Int {
      val y = if (a) {
      1
      } else {
            2
      }
      when (y) {
      1 -> {
      g()
      }
      else -> h()
      }
      return xs
          .map {
          it + 1
          }
          .sum()
  }
}
";
        let want = "\
class A {
    @X
    val a: Int
        get() = 1

    fun f(): Int {
        val y = if (a) {
            1
        } else {
            2
        }
        when (y) {
            1 -> {
                g()
            }
            else -> h()
        }
        return xs
            .map {
                it + 1
            }
            .sum()
    }
}
";
        assert_eq!(tidy(Some(Lang::Kotlin), messy, &st(), None).unwrap(), want);
    }

    #[test]
    fn refuses_broken_code() {
        assert_eq!(tidy(Some(Lang::Java), "class A { void a( { }", &st(), None), Err(Failed::Syntax));
        assert_eq!(tidy(None, "a:  \n b: 1", &st(), None).unwrap(), "a:\n b: 1\n");
    }

    #[test]
    fn orders_imports_only_when_configured() {
        let pkg = |n: &str, s: bool| Slot::Package { name: n.into(), is_static: s };
        let order =
            vec![pkg("", false), Slot::Blank, pkg("javax", false), pkg("java", false), Slot::Blank, pkg("", true)];
        let st = Style { imports: Some(order), ..st() };
        let s = "package a;\n\nimport java.util.List;\nimport static x.Y.z;\nimport org.b.C;\nimport com.a.B;\nimport javax.x.Y;\n\nclass A {}\n";
        let want = "package a;\n\nimport com.a.B;\nimport org.b.C;\n\nimport javax.x.Y;\nimport java.util.List;\n\nimport static x.Y.z;\n\nclass A {}\n";
        let run = |s: &str, rows: Option<&[RangeInclusive<u32>]>| tidy(Some(Lang::Java), s, &st, rows);
        assert_eq!(run(s, None).as_deref(), Ok(want));
        assert_eq!(run(want, None).as_deref(), Ok(want));
        assert_eq!(run(s, Some(&[9..=9])).as_deref(), Ok(s), "import를 고치지 않았으면 그대로 둔다");
        let noted = s.replace("import org", "// 중요\nimport org");
        assert_eq!(run(&noted, None).as_deref(), Ok(noted.as_str()));
    }

    #[test]
    fn finds_changed_rows() {
        let r = |a: &str, b: &str| changed_rows(a, b);
        assert_eq!(r("a\nb\nc\nd", "a\nX\nc\nY\nZ\nd"), [2..=2, 4..=5]);
        assert_eq!(r("a\nb", "a\nb"), []);
        assert_eq!(r("a\nb\nc", "a\nc"), []);
        assert_eq!(r("", "a\nb"), [1..=2]);
        assert_eq!(r("a\na\nb\na", "a\nb\na\na\nq"), [4..=5]);
    }

    #[test]
    fn finds_the_formatter_in_the_build() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("api/src")).unwrap();
        let w = |p: &str, s: &str| std::fs::write(d.path().join(p), s).unwrap();
        w("pom.xml", "<project/>");
        assert_eq!(project_formatter(d.path(), "api/src/A.java"), None);
        w("pom.xml", "<artifactId>spotless-maven-plugin</artifactId>");
        w("api/pom.xml", "<project/>");
        let c = project_formatter(d.path(), "api/src/A.java").unwrap();
        assert_eq!((c.kind, c.cwd), (RunKind::Maven { goals: vec!["spotless:apply".into()] }, Some(d.path().into())));
        w(
            "api/build.gradle.kts",
            "plugins {\n  // id(\"com.diffplug.spotless\")\n  id(\"org.jlleitschuh.gradle.ktlint\")\n}",
        );
        assert_eq!(project_formatter(d.path(), "api/src/A.java").unwrap().name, "ktlintFormat");
    }
}
