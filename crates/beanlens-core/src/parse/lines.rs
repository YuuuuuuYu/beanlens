//! 중단점을 걸 수 있는 줄. 실행할 코드가 없는 줄을 골라도 알맞은 줄로 옮긴다.

use super::{children, kotlin, text};
use crate::facts::Lang;
use std::collections::BTreeSet;
use tree_sitter::{Node, Parser};

#[derive(Default)]
struct Rows {
    /// 컴파일러가 줄 번호를 남기는 줄
    code: BTreeSet<usize>,
    /// 문장이 걸친 줄의 범위
    statements: Vec<(usize, usize)>,
    functions: Vec<(usize, usize)>,
}

/// `line`(1부터)에 걸면 실제로 멈출 줄. 멈출 코드가 없으면 `None`.
pub fn breakable(lang: Lang, src: &str, line: u32) -> Option<u32> {
    let tree = match lang {
        Lang::Java => {
            let mut p = Parser::new();
            p.set_language(&tree_sitter_java::LANGUAGE.into()).ok()?;
            p.parse(src, None)?
        }
        Lang::Kotlin => kotlin::tree(src)?,
    };
    let mut r = Rows::default();
    walk(tree.root_node(), src, lang, &mut r, 0);
    let row = (line as usize).checked_sub(1)?;
    if r.code.contains(&row) {
        return Some(line);
    }
    // 여러 줄에 걸친 문장의 가운데면 그 문장의 첫 줄에 건다.
    let l = src.lines().nth(row).unwrap_or("").trim();
    // `} else {` 같은 줄에는 멈출 코드가 없다.
    let mut words = l.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let comment = ["//", "/*", "*", "@"].iter().any(|p| l.starts_with(p));
    let has_code = !comment && words.any(|w| !matches!(w, "else" | "try" | "do" | "finally"));
    let inner =
        |v: &[(usize, usize)]| v.iter().filter(|(a, b)| (*a..=*b).contains(&row)).min_by_key(|(a, b)| b - a).copied();
    if has_code
        && let Some((a, _)) = inner(&r.statements)
        && r.code.contains(&a)
    {
        return Some(a as u32 + 1);
    }
    // 메서드 안이면 그 메서드의 다음 코드 줄, 밖이면 바로 아래에 오는 코드 줄.
    let end = inner(&r.functions).map(|f| f.1).unwrap_or(row + 12);
    r.code.range(row..=end).next().map(|n| *n as u32 + 1)
}

fn walk(n: Node, src: &str, lang: Lang, r: &mut Rows, depth: usize) {
    // 아주 깊은 식에서도 스택이 넘치지 않게 한다.
    if depth > 400 {
        return;
    }
    let (a, b) = (n.start_position().row, n.end_position().row);
    match lang {
        Lang::Java => java(n, src, r, a, b),
        Lang::Kotlin => kt(n, src, r, a, b),
    }
    for c in children(n) {
        walk(c, src, lang, r, depth + 1);
    }
}

fn field<'a>(n: Node<'a>, name: &str) -> Option<Node<'a>> {
    n.child_by_field_name(name)
}

fn java(n: Node, src: &str, r: &mut Rows, a: usize, b: usize) {
    let has_value =
        |n: Node| children(n).iter().any(|c| c.kind() == "variable_declarator" && field(*c, "value").is_some());
    match n.kind() {
        // `try {`, `do {`에는 코드가 없다.
        "try_statement" | "do_statement" | "labeled_statement" => r.statements.push((a, b)),
        "local_variable_declaration" | "field_declaration" => {
            r.statements.push((a, b));
            if has_value(n) {
                r.code.insert(a);
            }
        }
        "explicit_constructor_invocation" => {
            r.statements.push((a, b));
            r.code.insert(a);
        }
        "method_declaration" | "constructor_declaration" | "compact_constructor_declaration" => {
            r.functions.push((a, b));
            let void = field(n, "type").is_none_or(|t| text(t, src) == "void");
            // 값을 돌려주지 않는 메서드는 닫는 괄호에서 돌아간다.
            if void && field(n, "body").is_some() {
                r.code.insert(b);
            }
        }
        "method_invocation" => {
            if let Some(name) = field(n, "name") {
                r.code.insert(name.start_position().row);
            }
        }
        "object_creation_expression" => {
            r.code.insert(a);
        }
        "lambda_expression" => {
            if let Some(body) = field(n, "body").filter(|b| b.kind() != "block") {
                r.code.insert(body.start_position().row);
            }
        }
        "ternary_expression" => {
            for f in ["consequence", "alternative"] {
                r.code.extend(field(n, f).map(|x| x.start_position().row));
            }
        }
        k if k.ends_with("_statement") => {
            r.statements.push((a, b));
            r.code.insert(a);
        }
        _ => {}
    }
}

fn kt(n: Node, _: &str, r: &mut Rows, a: usize, b: usize) {
    let kind = n.kind();
    if kind == "function_declaration" || kind == "secondary_constructor" || kind == "anonymous_initializer" {
        r.functions.push((a, b));
        let kids = children(n);
        let body = kids.iter().find(|c| c.kind() == "function_body");
        // 반환 타입을 적지 않은 블록 함수는 닫는 괄호에서 돌아간다.
        let typed = kids.iter().any(|c| matches!(c.kind(), "user_type" | "nullable_type" | "function_type"));
        if let Some(body) = body
            && !typed
            && body.child(0).is_some_and(|c| c.kind() == "{")
        {
            r.code.insert(b);
        }
    }
    if kind == "call_expression" {
        // `a\n  .b()`는 `.b`가 있는 줄에 번호가 남는다.
        let at = n.named_child(0).and_then(|f| {
            (f.kind() == "navigation_expression")
                .then(|| children(f).into_iter().rfind(|c| c.kind() == "navigation_suffix"))?
        });
        r.code.insert(at.map(|x| x.start_position().row).unwrap_or(a));
    }
    let parent = n.parent().map(|p| p.kind()).unwrap_or("");
    let nested_decl = matches!(kind, "function_declaration" | "class_declaration" | "object_declaration");
    let is_statement = match parent {
        "statements" => !nested_decl,
        // `fun total() = …`
        "function_body" | "control_structure_body" => n.is_named() && kind != "statements",
        // 클래스와 파일의 속성은 값이 있을 때만 코드가 된다.
        "class_body" | "source_file" => kind == "property_declaration",
        _ => false,
    };
    if is_statement {
        r.statements.push((a, b));
        let empty = kind == "property_declaration" && {
            let mut c = n.walk();
            !n.children(&mut c).any(|x| x.kind() == "=" || x.kind() == "property_delegate")
        };
        if !empty && kind != "try_expression" {
            r.code.insert(a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `// 원하는줄표시` 대신, 눌러 본 줄 → 걸린 줄을 견준다.
    fn check(lang: Lang, src: &str, want: &[(u32, Option<u32>)]) {
        for (l, w) in want {
            assert_eq!(breakable(lang, src, *l), *w, "{l}: {:?}", src.lines().nth(*l as usize - 1));
        }
    }

    #[test]
    fn java_lines() {
        let s = "\
package a;
class A {
    private int n;
    private final List<String> x = new ArrayList<>();

    /** 설명 */
    @Transactional
    public long place(Order o,
                      int count) {
        // 주석
        int total;
        if (count > 0) {

            total = repo
                .find(o)
                .map(x -> x.id)
                .orElse(sum(1,
                    2));
        } else {
            total = 0;
        }
        return total;
    }

    void run() {
        try {
            go();
        } catch (Exception e) {
        }
    }

    interface B { void c(); }
}
";
        check(
            Lang::Java,
            s,
            &[
                (3, Some(4)),
                (4, Some(4)),
                (6, Some(12)),
                (8, Some(12)),
                (10, Some(12)),
                (11, Some(12)),
                (12, Some(12)),
                (13, Some(14)),
                (14, Some(14)),
                (15, Some(15)),
                (16, Some(16)),
                (18, Some(14)),
                (19, Some(20)),
                (21, Some(22)),
                (22, Some(22)),
                (23, None),
                (26, Some(27)),
                (29, Some(30)),
                (30, Some(30)),
                (32, None),
                (99, None),
            ],
        );
    }

    #[test]
    fn kotlin_lines() {
        let s = "\
package a
class A(
    private val repo: Repo,
) {
    private val rate = 2
    lateinit var x: String

    fun total(items: List<Item>): Int {
        val a = items
            .map { it.price * rate }

            .filter {
                it > 2
            }
        // 주석
        return a.sum()
    }

    fun short(n: Int) =
        n + 1

    fun log() {
        val y: Int
        println(1)
    }
}

fun main() {
    A(repo).log()
}
";
        check(
            Lang::Kotlin,
            s,
            &[
                (5, Some(5)),
                (6, Some(9)),
                (8, Some(9)),
                (9, Some(9)),
                (10, Some(10)),
                (11, Some(12)),
                (12, Some(12)),
                (13, Some(13)),
                (15, Some(16)),
                (16, Some(16)),
                (17, None),
                (19, Some(20)),
                (20, Some(20)),
                (23, Some(24)),
                (25, Some(25)),
                (28, Some(29)),
                (30, Some(30)),
            ],
        );
    }

    #[test]
    fn broken_code_does_not_panic() {
        for l in 0..6 {
            breakable(Lang::Java, "class A { void a( { foo(", l);
            breakable(Lang::Kotlin, "fun a( = { foo(\n.b", l);
            breakable(Lang::Java, "", l);
        }
    }
}
