use super::*;
use crate::facts::*;
use std::borrow::Cow;
use tree_sitter::{Node, Parser, Tree};

const TYPES: &[&str] = &["user_type", "nullable_type", "function_type", "non_nullable_type", "parenthesized_type"];

/// `bodies`가 거짓이면 함수의 안쪽은 읽지 않는다.
pub fn parse(src: &str, file_stem: &str, bodies: bool) -> SourceFacts {
    let Some(tree) = tree(src) else {
        return SourceFacts { partial: true, ..Default::default() };
    };
    if !tree.root_node().has_error() {
        return read(&tree, src, file_stem, bodies);
    }
    let fixed = repair(src);
    if let Cow::Owned(s) = &fixed
        && let Some(t) = self::tree(s)
        && !t.root_node().has_error()
    {
        return read(&t, s, file_stem, bodies);
    }
    read(&tree, src, file_stem, bodies)
}

/// 문법의 C 코드는 문자열이 511겹을 넘게 겹치면 프로그램을 통째로 끝낸다(`abort`). 그럴 만한 파일은 읽지 않는다.
fn too_deep(src: &str) -> bool {
    let mut depth = 0usize;
    src.as_bytes().windows(2).any(|w| {
        match w {
            b"${" => depth += 1,
            [b'}', _] => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth > 400
    })
}

pub(crate) fn tree(src: &str) -> Option<Tree> {
    if too_deep(src) {
        return None;
    }
    let mut p = Parser::new();
    p.set_language(&tree_sitter_kotlin_sg::LANGUAGE.into()).expect("kotlin grammar");
    p.parse(src, None)
}

/// 문법이 읽지 못하는 한 줄 클래스를 길이를 바꾸지 않고 고친다. 줄 번호가 그대로 유지된다.
/// `{ val a = 1 }` → `{ val a = 1;}`
fn repair(src: &str) -> Cow<'_, str> {
    let mut b = src.as_bytes().to_vec();
    let mut changed = false;
    for i in 1..b.len() {
        if b[i] == b'}'
            && b[i - 1] == b' '
            && i >= 2
            && !b[i - 2].is_ascii_whitespace()
            && !matches!(b[i - 2], b'{' | b';')
        {
            b[i - 1] = b';';
            changed = true;
        }
    }
    match (changed, String::from_utf8(b)) {
        (true, Ok(s)) => Cow::Owned(s),
        _ => Cow::Borrowed(src),
    }
}

fn read(tree: &Tree, src: &str, file_stem: &str, bodies: bool) -> SourceFacts {
    let root = tree.root_node();
    let mut f = SourceFacts { partial: root.has_error(), fp: node_fp(root, src), ..Default::default() };
    // 최상위 함수와 속성은 JVM에서처럼 `파일이름Kt` 타입에 넣는다.
    let mut top = TypeDecl {
        name: format!("{file_stem}Kt"),
        kind: TypeKind::Object,
        is_abstract: false,
        annotations: vec![],
        type_params: vec![],
        supers: vec![],
        fields: vec![],
        methods: vec![],
        line: 1,
        end_line: end_line(root),
        header_fp: 0,
    };
    members(root, src, bodies, MAX_NEST, &mut f, &mut top);
    if !top.methods.is_empty() || !top.fields.is_empty() {
        f.types.push(top);
    }
    f
}

fn members(n: Node, src: &str, bodies: bool, left: usize, f: &mut SourceFacts, top: &mut TypeDecl) {
    let Some(left) = left.checked_sub(1) else { return };
    for n in kids(n) {
        match n.kind() {
            "package_header" => {
                if let Some(id) = child_of_kind(n, &["identifier"]) {
                    f.package = text(id, src).to_string();
                }
            }
            "import_list" => members(n, src, bodies, left, f, top),
            "import_header" => {
                if let Some(id) = child_of_kind(n, &["identifier"]) {
                    f.imports.push(Import {
                        path: text(id, src).to_string(),
                        alias: child_of_kind(n, &["import_alias"])
                            .and_then(|a| children(a).first().map(|c| text(*c, src).to_string())),
                        wildcard: child_of_kind(n, &["wildcard_import"]).is_some(),
                        is_static: false,
                    });
                }
            }
            "class_declaration" | "object_declaration" => type_decl(n, src, None, bodies, MAX_NEST, &mut f.types),
            "function_declaration" => top.methods.push(function(n, src, bodies)),
            "property_declaration" => top.fields.extend(property(n, src)),
            // 오류 복구 노드 안에도 읽을 수 있는 선언이 있을 수 있다.
            "ERROR" => members(n, src, bodies, left, f, top),
            _ => {}
        }
    }
}

fn type_decl(n: Node, src: &str, outer: Option<&str>, bodies: bool, left: usize, out: &mut Vec<TypeDecl>) {
    let Some(left) = left.checked_sub(1) else { return };
    let mods = child_of_kind(n, &["modifiers"]);
    let mod_text = |w: &str| mods.is_some_and(|m| children(m).iter().any(|c| text(*c, src) == w));
    let kind = if n.kind() == "object_declaration" || n.kind() == "companion_object" {
        TypeKind::Object
    } else if has_token(n, "interface") {
        TypeKind::Interface
    } else if has_token(n, "enum") {
        TypeKind::Enum
    } else if mod_text("annotation") {
        TypeKind::Annotation
    } else {
        TypeKind::Class
    };
    let name = child_of_kind(n, &["type_identifier"]).map(|x| text(x, src)).unwrap_or("Companion");
    let name = match outer {
        Some(o) => format!("{o}.{name}"),
        None => name.to_string(),
    };
    let mut t = TypeDecl {
        name: name.clone(),
        kind,
        is_abstract: mod_text("abstract") || mod_text("sealed"),
        annotations: annotations(mods, src),
        type_params: child_of_kind(n, &["type_parameters"])
            .map(|p| {
                children(p)
                    .into_iter()
                    .filter_map(|c| child_of_kind(c, &["type_identifier"]))
                    .map(|c| text(c, src).to_string())
                    .collect()
            })
            .unwrap_or_default(),
        supers: vec![],
        fields: vec![],
        methods: vec![],
        line: line(n),
        end_line: end_line(n),
        header_fp: node_fp_skip(n, src, &|c| matches!(c.kind(), "class_body" | "enum_class_body" | "class_parameter")),
    };
    let mut init = MethodDecl {
        name: "<init>".into(),
        params: vec![],
        ret: None,
        annotations: vec![],
        is_private: false,
        has_body: true,
        locals: vec![],
        calls: vec![],
        uses: vec![],
        line: line(n),
        end_line: line(n),
        fp: 0,
    };
    let mut init_fp = vec![];
    for c in children(n) {
        match c.kind() {
            "primary_constructor" => {
                for p in children(c) {
                    if p.kind() != "class_parameter" {
                        continue;
                    }
                    let name =
                        child_of_kind(p, &["simple_identifier"]).map(|x| text(x, src).to_string()).unwrap_or_default();
                    let ty = child_of_kind(p, TYPES).map(|x| type_ref(x, src));
                    let anns = annotations(child_of_kind(p, &["modifiers"]), src);
                    init.params.push(Param { name: name.clone(), ty: ty.clone(), annotations: anns.clone() });
                    t.fields.push(FieldDecl {
                        name,
                        ty,
                        annotations: anns,
                        init: None,
                        is_static: false,
                        line: line(p),
                        end_line: end_line(p),
                        fp: node_fp(p, src),
                    });
                }
            }
            "delegation_specifier" => {
                let ty = child_of_kind(c, TYPES).or_else(|| {
                    child_of_kind(c, &["constructor_invocation", "explicit_delegation"])
                        .and_then(|x| child_of_kind(x, TYPES))
                });
                t.supers.extend(ty.map(|x| type_ref(x, src)));
            }
            "class_body" | "enum_class_body" => {
                for m in children(c) {
                    match m.kind() {
                        "property_declaration" => {
                            t.fields.extend(property(m, src));
                            // 초기화 식의 호출은 생성 시점에 실행된다.
                            for x in kids(m).filter(|_| bodies) {
                                if !matches!(x.kind(), "modifiers" | "variable_declaration" | "binding_pattern_kind") {
                                    calls(x, src, &mut init);
                                }
                            }
                        }
                        "function_declaration" => t.methods.push(function(m, src, bodies)),
                        "secondary_constructor" => {
                            let mut d = function(m, src, bodies);
                            d.name = "<init>".into();
                            t.methods.push(d);
                        }
                        "anonymous_initializer" => {
                            tokens(m, src, &|_| false, &mut init_fp);
                            if bodies {
                                calls(m, src, &mut init);
                            }
                        }
                        "enum_entry" => {
                            if let Some(x) = child_of_kind(m, &["simple_identifier"]) {
                                t.fields.push(FieldDecl {
                                    name: text(x, src).to_string(),
                                    ty: None,
                                    annotations: vec![],
                                    init: None,
                                    is_static: true,
                                    line: line(m),
                                    end_line: end_line(m),
                                    fp: node_fp(m, src),
                                });
                            }
                        }
                        "class_declaration" | "object_declaration" | "companion_object" => {
                            type_decl(m, src, Some(&name), bodies, left, out)
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if !init.calls.is_empty() || !init_fp.is_empty() {
        init.fp = fingerprint(init_fp);
        t.methods.push(init);
    }
    keep_fields(&mut t);
    out.push(t);
}

fn property(n: Node, src: &str) -> Option<FieldDecl> {
    let v = child_of_kind(n, &["variable_declaration"])?;
    let mods = child_of_kind(n, &["modifiers"]);
    let init = children(n)
        .into_iter()
        .skip_while(|c| c.id() != v.id())
        .skip(1)
        .find(|c| !matches!(c.kind(), "getter" | "setter" | "type_constraints" | "property_delegate"));
    // `val a = Foo()`처럼 타입을 생략하면 생성자 호출에서 타입을 얻는다.
    let ty = child_of_kind(v, TYPES).map(|t| type_ref(t, src)).or_else(|| match recv(init, src) {
        Recv::New(t) => Some(t),
        _ => None,
    });
    Some(FieldDecl {
        name: child_of_kind(v, &["simple_identifier"]).map(|x| text(x, src).to_string())?,
        ty,
        annotations: annotations(mods, src),
        init: init.map(|e| expr(e, src)),
        is_static: mods.is_some_and(|m| children(m).iter().any(|c| text(*c, src) == "const")),
        line: line(n),
        end_line: end_line(n),
        fp: node_fp(n, src),
    })
}

fn function(n: Node, src: &str, bodies: bool) -> MethodDecl {
    let mods = child_of_kind(n, &["modifiers"]);
    let params_node = child_of_kind(n, &["function_value_parameters"]);
    let ret = params_node.and_then(|p| {
        children(n).into_iter().skip_while(|c| c.id() != p.id()).skip(1).find(|c| TYPES.contains(&c.kind()))
    });
    let body = child_of_kind(n, &["function_body", "statements"]);
    let mut d = MethodDecl {
        name: child_of_kind(n, &["simple_identifier"])
            .map(|x| text(x, src).trim_matches('`').to_string())
            .unwrap_or_default(),
        params: params_node.map(|p| params(p, src)).unwrap_or_default(),
        ret: ret.map(|t| type_ref(t, src)),
        annotations: annotations(mods, src),
        is_private: mods.is_some_and(|m| children(m).iter().any(|c| text(*c, src) == "private")),
        has_body: body.is_some(),
        locals: vec![],
        calls: vec![],
        uses: if bodies { names(n, src) } else { vec![] },
        line: line(n),
        end_line: end_line(n),
        fp: node_fp(n, src),
    };
    if let Some(b) = body.filter(|_| bodies) {
        calls(b, src, &mut d);
    }
    d
}

fn params(p: Node, src: &str) -> Vec<Param> {
    let mut out = vec![];
    let mut anns = vec![];
    for c in children(p) {
        match c.kind() {
            "parameter_modifiers" => anns = annotations(Some(c), src),
            "parameter" => out.push(Param {
                name: child_of_kind(c, &["simple_identifier"]).map(|x| text(x, src).to_string()).unwrap_or_default(),
                ty: child_of_kind(c, TYPES).map(|x| type_ref(x, src)),
                annotations: std::mem::take(&mut anns),
            }),
            _ => {}
        }
    }
    out
}

fn type_ref(n: Node, src: &str) -> TypeRef {
    type_in(n, src, MAX_NEST)
}

fn type_in(n: Node, src: &str, left: usize) -> TypeRef {
    let Some(left) = left.checked_sub(1) else { return TypeRef::new("?") };
    match n.kind() {
        "nullable_type" | "non_nullable_type" | "parenthesized_type" | "type_projection" => {
            child_of_kind(n, TYPES).map(|c| type_in(c, src, left)).unwrap_or_else(|| TypeRef::new("?"))
        }
        "user_type" => {
            let name: Vec<_> = kids(n).filter(|c| c.kind() == "type_identifier").map(|c| text(c, src)).collect();
            let args = child_of_kind(n, &["type_arguments"])
                .map(|a| kids(a).map(|c| type_in(c, src, left)).collect())
                .unwrap_or_default();
            TypeRef { name: name.join("."), args }
        }
        _ => TypeRef::new(text(n, src)),
    }
}

fn annotations(mods: Option<Node>, src: &str) -> Vec<Annotation> {
    let Some(m) = mods else { return vec![] };
    children(m).into_iter().filter(|c| c.kind() == "annotation").flat_map(|a| annotation(a, src)).collect()
}

fn annotation(a: Node, src: &str) -> Vec<Annotation> {
    // `@field:[A B]`처럼 한 번에 여러 개일 수 있다.
    children(a)
        .into_iter()
        .filter_map(|c| match c.kind() {
            "user_type" => Some(Annotation { name: type_ref(c, src).name, args: vec![], line: line(a) }),
            "constructor_invocation" => Some(Annotation {
                name: child_of_kind(c, &["user_type"]).map(|t| type_ref(t, src).name)?,
                args: ann_args(child_of_kind(c, &["value_arguments"]), src, MAX_NEST),
                line: line(a),
            }),
            _ => None,
        })
        .collect()
}

fn ann_args(args: Option<Node>, src: &str, left: usize) -> Vec<(String, Expr)> {
    let mut out: Vec<(String, Expr)> = vec![];
    for a in args.map(children).unwrap_or_default() {
        let named = has_token(a, "=");
        let ch = children(a);
        let Some(v) = ch.last() else { continue };
        if named && ch.len() >= 2 {
            out.push((text(ch[0], src).to_string(), expr_in(*v, src, left)));
            continue;
        }
        // `@GetMapping("/a", "/b")`는 가변 인자라 하나의 목록으로 합친다.
        let e = expr_in(*v, src, left);
        match out.iter_mut().find(|(k, _)| k == "value") {
            Some((_, Expr::List(l))) => l.push(e),
            Some((_, old)) => {
                let first = std::mem::replace(old, Expr::List(vec![]));
                *old = Expr::List(vec![first, e]);
            }
            None => out.push(("value".into(), e)),
        }
    }
    out
}

fn expr(n: Node, src: &str) -> Expr {
    expr_in(n, src, MAX_NEST)
}

fn expr_in(n: Node, src: &str, left: usize) -> Expr {
    let Some(left) = left.checked_sub(1) else { return other(n, src) };
    match n.kind() {
        "string_literal" => string(n, src, left),
        "simple_identifier" | "boolean_literal" => Expr::Ref(text(n, src).to_string()),
        "navigation_expression" => Expr::Ref(text(n, src).split_whitespace().collect()),
        "additive_expression" if has_token(n, "+") => {
            Expr::Concat(sum(n, "additive_expression").into_iter().map(|c| expr_in(c, src, left)).collect())
        }
        "collection_literal" => Expr::List(kids(n).map(|c| expr_in(c, src, left)).collect()),
        "parenthesized_expression" => match kids(n).next() {
            Some(c) => expr_in(c, src, left),
            None => Expr::Other(String::new()),
        },
        // `arrayOf("a", "b")`
        "call_expression" => {
            let ch = children(n);
            match (ch.first().map(|c| text(*c, src)), call_args(n)) {
                (Some("arrayOf"), Some(args)) => {
                    Expr::List(kids(args).filter_map(|a| kids(a).last().map(|c| expr_in(c, src, left))).collect())
                }
                // 애너테이션 안의 애너테이션: `cron = Scheduled(...)`
                (Some(name), Some(args)) if name.starts_with(char::is_uppercase) => {
                    Expr::Annotation(Box::new(Annotation {
                        name: name.to_string(),
                        args: ann_args(Some(args), src, left),
                        line: line(n),
                    }))
                }
                // `"""…""".trimIndent()`
                _ => match ch.first().filter(|c| c.kind() == "navigation_expression").map(|c| children(*c)) {
                    Some(nav) if nav.first().is_some_and(|c| c.kind().contains("string_literal")) => {
                        expr_in(nav[0], src, left)
                    }
                    _ => other(n, src),
                },
            }
        }
        _ => other(n, src),
    }
}

fn string(n: Node, src: &str, left: usize) -> Expr {
    let t = text(n, src);
    let raw = t.starts_with("\"\"\"");
    let start = n.start_byte() + if raw { 3 } else { 1 };
    let end = n.end_byte().saturating_sub(if raw { 3 } else { 1 }).max(start);
    let un = |s: &str| if raw { s.to_string() } else { unescape(s) };
    let mut parts = vec![];
    let mut at = start;
    // `$a`는 (시작, 이름), `${a.b}`는 (시작, 식, 끝)으로 나온다.
    for c in children(n) {
        match c.kind() {
            "interpolation_identifier_start" | "interpolation_expression_start" => {
                parts.push(Expr::Str(un(&src[at..c.start_byte()])));
                at = c.end_byte();
            }
            "interpolated_identifier" => {
                parts.push(Expr::Ref(text(c, src).to_string()));
                at = c.end_byte();
            }
            "interpolated_expression" => {
                parts.push(kids(c).next().map_or(Expr::Other(String::new()), |e| expr_in(e, src, left)));
                at = c.end_byte();
            }
            "interpolation_expression_end" => at = c.end_byte(),
            _ => {}
        }
    }
    let last = un(&src[at.min(end)..end]);
    if parts.is_empty() {
        return Expr::Str(last);
    }
    parts.push(Expr::Str(last));
    Expr::Concat(parts)
}

fn call_args(n: Node) -> Option<Node> {
    child_of_kind(n, &["call_suffix"]).and_then(|s| child_of_kind(s, &["value_arguments"]))
}

fn nav_name(n: Node, src: &str) -> String {
    child_of_kind(n, &["navigation_suffix"])
        .and_then(|s| child_of_kind(s, &["simple_identifier"]))
        .map(|c| text(c, src).trim_matches('`').to_string())
        .unwrap_or_default()
}

/// 호출의 받는 쪽, 이름, 인자, 인자 수(뒤에 붙은 람다 포함)
fn call_parts<'a>(n: Node<'a>, src: &str, left: usize) -> (Recv, String, Vec<Node<'a>>, usize) {
    let args = call_args(n).map(children).unwrap_or_default();
    let lambda = child_of_kind(n, &["call_suffix"]).is_some_and(|s| child_of_kind(s, &["annotated_lambda"]).is_some());
    let count = args.len() + lambda as usize;
    let (r, name) = match kids(n).next() {
        Some(c) if c.kind() == "simple_identifier" => (Recv::Implicit, text(c, src).trim_matches('`').to_string()),
        Some(c) if c.kind() == "navigation_expression" => (recv_in(kids(c).next(), src, left), nav_name(c, src)),
        _ => (Recv::Unknown, String::new()),
    };
    (r, name, args, count)
}

fn recv(n: Option<Node>, src: &str) -> Recv {
    recv_in(n, src, MAX_CHAIN + 1)
}

fn recv_in(n: Option<Node>, src: &str, left: usize) -> Recv {
    let Some(mut n) = n else { return Recv::Implicit };
    // 점 뒤의 이름을 뒤에서부터 모은다.
    let mut fields = vec![];
    loop {
        match n.kind() {
            "navigation_expression" => fields.push(nav_name(n, src)),
            // `a!!`, `(a)`
            "postfix_expression" | "parenthesized_expression" => {}
            _ => break,
        }
        match kids(n).next() {
            Some(x) => n = x,
            None => return Recv::Unknown,
        }
    }
    let base = match n.kind() {
        "this_expression" => Recv::This,
        "super_expression" => Recv::Super,
        "simple_identifier" | "type_identifier" => Recv::Path(vec![text(n, src).trim_matches('`').to_string()]),
        "call_expression" if left > 0 => match call_parts(n, src, left - 1) {
            (Recv::Implicit, name, ..) if name.starts_with(char::is_uppercase) => Recv::New(TypeRef::new(name)),
            (r, name, _, argc) => Recv::Call { recv: Box::new(r), name, argc },
        },
        "as_expression" => child_of_kind(n, TYPES).map(|t| Recv::New(type_ref(t, src))).unwrap_or(Recv::Unknown),
        _ => Recv::Unknown,
    };
    base.then(fields)
}

/// `n`과 그 아래에서 지역 변수와 호출을 모은다.
fn calls(n: Node, src: &str, d: &mut MethodDecl) {
    for x in below(n) {
        read_call(x, src, d);
    }
    d.calls.shrink_to_fit();
    d.locals.shrink_to_fit();
}

fn read_call(n: Node, src: &str, d: &mut MethodDecl) {
    match n.kind() {
        "property_declaration" | "for_statement" => {
            if let Some(v) = child_of_kind(n, &["variable_declaration"])
                && let Some(name) = child_of_kind(v, &["simple_identifier"])
            {
                let init = children(n).into_iter().skip_while(|c| c.id() != v.id()).nth(1);
                d.locals.push(Local {
                    name: text(name, src).to_string(),
                    ty: child_of_kind(v, TYPES).map(|t| type_ref(t, src)),
                    init: if n.kind() == "property_declaration" { init.map(|x| recv(Some(x), src)) } else { None },
                });
            }
        }
        "call_expression" => {
            let (r, name, args, argc) = call_parts(n, src, MAX_CHAIN + 1);
            if !name.is_empty() {
                d.calls.push(Call {
                    recv: r,
                    name,
                    argc: Some(argc),
                    arg0: args.first().and_then(|a| children(*a).last().map(|c| expr(*c, src))),
                    line: line(n),
                });
            }
        }
        "callable_reference" => {
            let ch = children(n);
            // `A::class`에는 이름이 없다.
            if let Some(name) = ch.last().filter(|c| c.kind() == "simple_identifier").map(|c| text(*c, src)) {
                d.calls.push(Call {
                    recv: if ch.len() > 1 { recv(Some(ch[0]), src) } else { Recv::Implicit },
                    name: name.to_string(),
                    argc: None,
                    arg0: None,
                    line: line(n),
                });
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r##"package a.b
import x.y.Z as W
import a.c.*

@RestController
@RequestMapping("/orders", produces = ["x"])
class OrderController(private val service: OrderService, val repo: Repo<Order, Long>) : Base(service), Api {
    @Value("\${a.b}") private val x: String = ""
    private val helper = Helper()

    @GetMapping("/{id}", "/x")
    @Transactional(readOnly = true)
    fun get(@PathVariable id: Long): Order? = service.find(id)

    fun create(req: Req) {
        val saved = service.create(req)
        val o: Order = repo.save(req)!!
        jdbc.query("select * from t", 1) { rs, _ -> rs.next() }
        list.map(repo::save).map(::conv)
        repo.findAll()?.let { x -> service.go(x) }
    }
    companion object {
        const val K = "/k"
    }
}
interface OrderRepo : JpaRepository<Order, Long> { fun findByA(a: String): List<Order> }
fun main() { go() }
"##;

    #[test]
    fn reads_class_shape() {
        let f = parse(SRC, "Order", true);
        assert!(!f.partial);
        assert_eq!(f.imports[0].alias.as_deref(), Some("W"));
        assert!(f.imports[1].wildcard);
        let names: Vec<_> = f.types.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["OrderController.Companion", "OrderController", "OrderRepo", "OrderKt"]);
        let c = &f.types[1];
        assert_eq!(c.supers.iter().map(|s| s.display()).collect::<Vec<_>>(), ["Base", "Api"]);
        assert_eq!(c.fields[1].ty.as_ref().unwrap().display(), "Repo<Order, Long>");
        let x = c.fields.iter().find(|f| f.name == "x").unwrap();
        assert_eq!(x.annotations[0].arg("value"), Some(&Expr::Str("${a.b}".into())));
        assert_eq!(c.fields.iter().find(|f| f.name == "helper").unwrap().ty.as_ref().unwrap().name, "Helper");
        let get = c.methods.iter().find(|m| m.name == "get").unwrap();
        assert_eq!(
            get.annotations[0].arg("value"),
            Some(&Expr::List(vec![Expr::Str("/{id}".into()), Expr::Str("/x".into())]))
        );
        assert_eq!(get.annotations[1].arg("readOnly"), Some(&Expr::Ref("true".into())));
        assert_eq!(get.ret.as_ref().unwrap().name, "Order");
        assert_eq!(get.params[0].annotations[0].name, "PathVariable");
        let create = c.methods.iter().find(|m| m.name == "create").unwrap();
        let calls: Vec<_> = create.calls.iter().map(|c| (c.name.as_str(), c.argc)).collect();
        assert!(calls.contains(&("query", Some(3))), "{calls:?}");
        assert_eq!(calls.iter().filter(|c| c.0 == "query").count(), 1);
        assert!(calls.contains(&("save", None)) && calls.contains(&("go", Some(1))));
        assert_eq!(f.types[2].kind, TypeKind::Interface);
        assert_eq!(f.types[3].methods[0].name, "main");
    }

    #[test]
    fn repair_keeps_offsets() {
        let s = "class A { val x = 1 }\ninterface B { fun f(): Int }\n";
        let r = repair(s);
        assert_eq!(r.len(), s.len());
        assert!(!parse(s, "A", true).partial);
        assert!(parse("class A { fun f( }", "A", true).partial);
    }

    #[test]
    fn string_templates() {
        let f = parse(
            "class A {\n fun f() {\n  q(\"a ${b} c\")\n  q(\"\"\"select 1\"\"\".trimIndent())\n }\n}\n",
            "A",
            true,
        );
        let c = &f.types[0].methods[0].calls;
        assert_eq!(
            c[0].arg0,
            Some(Expr::Concat(vec![Expr::Str("a ".into()), Expr::Ref("b".into()), Expr::Str(" c".into())]))
        );
        assert_eq!(c[1].arg0, Some(Expr::Str("select 1".into())));
    }
}
