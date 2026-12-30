use super::*;
use crate::facts::*;
use tree_sitter::{Node, Parser};

/// `bodies`가 거짓이면 메서드의 안쪽은 읽지 않는다.
pub fn parse(src: &str, bodies: bool) -> SourceFacts {
    let mut p = Parser::new();
    p.set_language(&tree_sitter_java::LANGUAGE.into()).expect("java grammar");
    let Some(tree) = p.parse(src, None) else {
        return SourceFacts { partial: true, ..Default::default() };
    };
    let root = tree.root_node();
    let mut f = SourceFacts { partial: root.has_error(), fp: node_fp(root, src), ..Default::default() };
    for n in children(root) {
        match n.kind() {
            "package_declaration" => {
                if let Some(id) = child_of_kind(n, &["scoped_identifier", "identifier"]) {
                    f.package = text(id, src).to_string();
                }
            }
            "import_declaration" => {
                if let Some(id) = child_of_kind(n, &["scoped_identifier", "identifier"]) {
                    f.imports.push(Import {
                        path: text(id, src).to_string(),
                        alias: None,
                        wildcard: child_of_kind(n, &["asterisk"]).is_some(),
                        is_static: has_token(n, "static"),
                    });
                }
            }
            _ => type_decl(n, src, None, bodies, MAX_NEST, &mut f.types),
        }
    }
    f
}

fn type_decl(n: Node, src: &str, outer: Option<&str>, bodies: bool, left: usize, out: &mut Vec<TypeDecl>) {
    let Some(left) = left.checked_sub(1) else { return };
    let kind = match n.kind() {
        "class_declaration" => TypeKind::Class,
        "interface_declaration" => TypeKind::Interface,
        "enum_declaration" => TypeKind::Enum,
        "record_declaration" => TypeKind::Record,
        "annotation_type_declaration" => TypeKind::Annotation,
        _ => return,
    };
    let Some(name) = n.child_by_field_name("name") else { return };
    let name = match outer {
        Some(o) => format!("{o}.{}", text(name, src)),
        None => text(name, src).to_string(),
    };
    let mods = child_of_kind(n, &["modifiers"]);
    let mut t = TypeDecl {
        name: name.clone(),
        kind,
        is_abstract: mods.is_some_and(|m| has_token(m, "abstract")),
        annotations: annotations(mods, src),
        type_params: n.child_by_field_name("type_parameters").map(|p| type_params(p, src)).unwrap_or_default(),
        supers: vec![],
        fields: vec![],
        methods: vec![],
        line: line(n),
        end_line: end_line(n),
        header_fp: node_fp_skip(n, src, &|c| c.kind().ends_with("_body") || c.kind() == "formal_parameters"),
    };
    for c in children(n) {
        match c.kind() {
            "superclass" => t.supers.extend(children(c).into_iter().map(|x| type_ref(x, src))),
            "super_interfaces" | "extends_interfaces" => {
                for list in children(c) {
                    t.supers.extend(children(list).into_iter().map(|x| type_ref(x, src)));
                }
            }
            "formal_parameters" => {
                // record 구성 요소
                for p in params(c, src) {
                    let fp = fingerprint([p.name.as_str(), &format!("{:?}{:?}", p.ty, ann_key(&p.annotations))]);
                    t.fields.push(FieldDecl {
                        name: p.name,
                        ty: p.ty,
                        annotations: p.annotations,
                        init: None,
                        is_static: false,
                        line: line(c),
                        end_line: end_line(c),
                        fp,
                    });
                }
            }
            k if k.ends_with("_body") => body(c, src, &name, bodies, left, &mut t, out),
            _ => {}
        }
    }
    keep_fields(&mut t);
    out.push(t);
}

fn ann_key(a: &[Annotation]) -> Vec<(&str, &Vec<(String, Expr)>)> {
    a.iter().map(|a| (a.name.as_str(), &a.args)).collect()
}

fn body(b: Node, src: &str, name: &str, bodies: bool, left: usize, t: &mut TypeDecl, out: &mut Vec<TypeDecl>) {
    for m in children(b) {
        match m.kind() {
            "field_declaration" | "constant_declaration" => {
                let mods = child_of_kind(m, &["modifiers"]);
                let ty = m.child_by_field_name("type").map(|x| type_ref(x, src));
                let anns = annotations(mods, src);
                let is_static = t.kind == TypeKind::Interface || mods.is_some_and(|x| has_token(x, "static"));
                for d in children(m).into_iter().filter(|d| d.kind() == "variable_declarator") {
                    let Some(n) = d.child_by_field_name("name") else { continue };
                    t.fields.push(FieldDecl {
                        name: text(n, src).to_string(),
                        ty: ty.clone(),
                        annotations: anns.clone(),
                        init: d.child_by_field_name("value").map(|v| expr(v, src)),
                        is_static,
                        line: line(m),
                        end_line: end_line(m),
                        fp: node_fp(m, src),
                    });
                }
            }
            "method_declaration"
            | "constructor_declaration"
            | "compact_constructor_declaration"
            | "annotation_type_element_declaration" => t.methods.push(method(m, src, bodies)),
            "enum_body_declarations" => body(m, src, name, bodies, left, t, out),
            "enum_constant" => {
                if let Some(n) = m.child_by_field_name("name") {
                    t.fields.push(FieldDecl {
                        name: text(n, src).to_string(),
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
            _ => type_decl(m, src, Some(name), bodies, left, out),
        }
    }
}

fn method(m: Node, src: &str, bodies: bool) -> MethodDecl {
    let mods = child_of_kind(m, &["modifiers"]);
    let ctor = m.kind().contains("constructor");
    let body = m.child_by_field_name("body");
    let mut d = MethodDecl {
        name: if ctor {
            "<init>".into()
        } else {
            m.child_by_field_name("name").map(|n| text(n, src).to_string()).unwrap_or_default()
        },
        params: m.child_by_field_name("parameters").map(|p| params(p, src)).unwrap_or_default(),
        ret: m.child_by_field_name("type").map(|t| type_ref(t, src)),
        annotations: annotations(mods, src),
        is_private: mods.is_some_and(|x| has_token(x, "private")),
        has_body: body.is_some(),
        locals: vec![],
        calls: vec![],
        uses: if bodies { names(m, src) } else { vec![] },
        line: line(m),
        end_line: end_line(m),
        fp: node_fp(m, src),
    };
    for n in body.filter(|_| bodies).into_iter().flat_map(below) {
        read(n, src, &mut d);
    }
    d.calls.shrink_to_fit();
    d.locals.shrink_to_fit();
    d
}

fn params(p: Node, src: &str) -> Vec<Param> {
    children(p)
        .into_iter()
        .filter(|c| matches!(c.kind(), "formal_parameter" | "spread_parameter"))
        .map(|c| {
            let name = c
                .child_by_field_name("name")
                .or_else(|| child_of_kind(c, &["variable_declarator"]))
                .map(|n| text(n, src).to_string())
                .unwrap_or_default();
            let ty = c.child_by_field_name("type").or_else(|| {
                children(c).into_iter().find(|x| x.kind() != "modifiers" && x.kind() != "variable_declarator")
            });
            Param {
                name,
                ty: ty.map(|t| type_ref(t, src)),
                annotations: annotations(child_of_kind(c, &["modifiers"]), src),
            }
        })
        .collect()
}

fn type_params(p: Node, src: &str) -> Vec<String> {
    children(p)
        .into_iter()
        .filter_map(|c| child_of_kind(c, &["type_identifier", "identifier"]))
        .map(|c| text(c, src).to_string())
        .collect()
}

fn type_ref(n: Node, src: &str) -> TypeRef {
    type_in(n, src, MAX_NEST)
}

fn type_in(n: Node, src: &str, left: usize) -> TypeRef {
    let Some(left) = left.checked_sub(1) else { return TypeRef::new("?") };
    match n.kind() {
        "generic_type" => TypeRef {
            name: kids(n).next().map(|c| text(c, src).to_string()).unwrap_or_default(),
            args: child_of_kind(n, &["type_arguments"])
                .map(|a| kids(a).map(|c| type_in(c, src, left)).collect())
                .unwrap_or_default(),
        },
        "array_type" => n.child_by_field_name("element").map(|e| type_in(e, src, left)).unwrap_or_default(),
        "annotated_type" => kids(n).last().map(|e| type_in(e, src, left)).unwrap_or_default(),
        "wildcard" => kids(n).last().map(|e| type_in(e, src, left)).unwrap_or_else(|| TypeRef::new("?")),
        _ => TypeRef::new(text(n, src)),
    }
}

fn annotations(mods: Option<Node>, src: &str) -> Vec<Annotation> {
    let Some(m) = mods else { return vec![] };
    kids(m).filter(|c| c.kind().contains("annotation")).map(|a| annotation(a, src, MAX_NEST)).collect()
}

fn annotation(a: Node, src: &str, left: usize) -> Annotation {
    let mut args = vec![];
    if let Some(list) = a.child_by_field_name("arguments") {
        for c in kids(list) {
            if c.kind() == "element_value_pair" {
                if let (Some(k), Some(v)) = (c.child_by_field_name("key"), c.child_by_field_name("value")) {
                    args.push((text(k, src).to_string(), expr_in(v, src, left)));
                }
            } else {
                args.push(("value".to_string(), expr_in(c, src, left)));
            }
        }
    }
    Annotation {
        name: a.child_by_field_name("name").map(|n| text(n, src).to_string()).unwrap_or_default(),
        args,
        line: line(a),
    }
}

fn string_value(n: Node, src: &str) -> String {
    let t = text(n, src);
    if let Some(t) = t.strip_prefix("\"\"\"") {
        return unescape(t.strip_suffix("\"\"\"").unwrap_or(t));
    }
    unescape(t.trim_matches('"'))
}

fn expr(n: Node, src: &str) -> Expr {
    expr_in(n, src, MAX_NEST)
}

fn expr_in(n: Node, src: &str, left: usize) -> Expr {
    let Some(left) = left.checked_sub(1) else { return other(n, src) };
    match n.kind() {
        "string_literal" => Expr::Str(string_value(n, src)),
        "identifier" | "field_access" => Expr::Ref(text(n, src).split_whitespace().collect()),
        "binary_expression" if has_token(n, "+") => {
            Expr::Concat(sum(n, "binary_expression").into_iter().map(|c| expr_in(c, src, left)).collect())
        }
        "parenthesized_expression" => match kids(n).next() {
            Some(c) => expr_in(c, src, left),
            None => Expr::Other(String::new()),
        },
        "element_value_array_initializer" | "array_initializer" => {
            Expr::List(kids(n).map(|c| expr_in(c, src, left)).collect())
        }
        "annotation" | "marker_annotation" => Expr::Annotation(Box::new(annotation(n, src, left))),
        _ => other(n, src),
    }
}

fn recv(n: Option<Node>, src: &str) -> Recv {
    recv_in(n, src, MAX_CHAIN + 1)
}

fn recv_in(n: Option<Node>, src: &str, left: usize) -> Recv {
    let Some(mut n) = n else { return Recv::Implicit };
    // `(a.b).c`: 괄호를 벗기며 점 뒤의 이름을 뒤에서부터 모은다.
    let mut fields = vec![];
    loop {
        let inner = match n.kind() {
            "field_access" => {
                fields.push(n.child_by_field_name("field").map(|f| text(f, src).to_string()).unwrap_or_default());
                n.child_by_field_name("object")
            }
            "parenthesized_expression" => kids(n).next(),
            _ => break,
        };
        match inner {
            Some(x) => n = x,
            None => return Recv::Unknown,
        }
    }
    let base = match n.kind() {
        "this" => Recv::This,
        "super" => Recv::Super,
        "identifier" => Recv::Path(vec![text(n, src).to_string()]),
        "method_invocation" if left > 0 => Recv::Call {
            recv: Box::new(recv_in(n.child_by_field_name("object"), src, left - 1)),
            name: n.child_by_field_name("name").map(|x| text(x, src).to_string()).unwrap_or_default(),
            argc: n.child_by_field_name("arguments").map_or(0, |a| kids(a).count()),
        },
        "object_creation_expression" | "cast_expression" => {
            n.child_by_field_name("type").map(|t| Recv::New(type_ref(t, src))).unwrap_or(Recv::Unknown)
        }
        _ => Recv::Unknown,
    };
    base.then(fields)
}

/// 본문의 노드 하나에서 지역 변수와 호출을 읽는다. 익명·지역 클래스 안의 호출도 바깥 메서드의 것으로 본다.
fn read(n: Node, src: &str, d: &mut MethodDecl) {
    match n.kind() {
        "local_variable_declaration" => {
            let ty = n.child_by_field_name("type").map(|t| type_ref(t, src)).filter(|t| t.name != "var");
            for v in children(n).into_iter().filter(|v| v.kind() == "variable_declarator") {
                if let Some(name) = v.child_by_field_name("name") {
                    d.locals.push(Local {
                        name: text(name, src).to_string(),
                        ty: ty.clone(),
                        init: v.child_by_field_name("value").map(|x| recv(Some(x), src)),
                    });
                }
            }
        }
        "enhanced_for_statement" | "resource" | "formal_parameter" => {
            if let (Some(t), Some(name)) = (n.child_by_field_name("type"), n.child_by_field_name("name")) {
                let ty = type_ref(t, src);
                d.locals.push(Local {
                    name: text(name, src).to_string(),
                    ty: (ty.name != "var").then_some(ty),
                    init: None,
                });
            }
        }
        "method_invocation" => {
            let args = n.child_by_field_name("arguments").map(children).unwrap_or_default();
            d.calls.push(Call {
                recv: recv(n.child_by_field_name("object"), src),
                name: n.child_by_field_name("name").map(|x| text(x, src).to_string()).unwrap_or_default(),
                argc: Some(args.len()),
                arg0: args.first().map(|a| expr(*a, src)),
                line: n.child_by_field_name("name").map(line).unwrap_or(line(n)),
            });
        }
        "method_reference" => {
            let ch = children(n);
            if ch.len() >= 2 {
                d.calls.push(Call {
                    recv: recv(Some(ch[0]), src),
                    name: text(ch[ch.len() - 1], src).to_string(),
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

    #[test]
    fn reads_class_shape() {
        let f = parse(
            r#"package a.b;
import java.util.*;
import static a.K.P;
@RestController @RequestMapping(value = P + "/orders")
public class A<T> extends Base<Order> implements Api {
  private final Repo<Order, Long> repo;
  static final String X = "x";
  public A(Repo<Order, Long> repo) { this.repo = repo; }
  @GetMapping({"/a", "/b"})
  public Order get(@PathVariable Long id, String... rest) {
    Order o = this.repo.findById(id).orElseThrow();
    list.forEach(repo::save);
    return o;
  }
  static class Inner {}
}
record R(Long id, @NotNull String name) {}"#,
            true,
        );
        assert!(!f.partial);
        assert_eq!(f.package, "a.b");
        assert!(f.imports[0].wildcard && f.imports[1].is_static);
        let names: Vec<_> = f.types.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["A.Inner", "A", "R"]);
        let a = &f.types[1];
        assert_eq!(a.type_params, ["T"]);
        assert_eq!(a.supers.iter().map(|s| s.display()).collect::<Vec<_>>(), ["Base<Order>", "Api"]);
        assert_eq!(a.fields[0].ty.as_ref().unwrap().display(), "Repo<Order, Long>");
        let get = &a.methods[1];
        assert_eq!(get.params.len(), 2);
        assert_eq!(get.annotations[0].args[0].1, Expr::List(vec![Expr::Str("/a".into()), Expr::Str("/b".into())]));
        let calls: Vec<_> = get.calls.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(calls, ["orElseThrow", "findById", "forEach", "save"]);
        assert!(matches!(&get.calls[1].recv, Recv::Path(p) if p == &["repo"]));
        assert_eq!(f.types[2].fields.len(), 2);
    }

    #[test]
    fn fingerprint_ignores_format_and_comments() {
        let a = parse("class A { int f(int a) { return a + 1; } }", true);
        let b = parse("class A {\n  // 설명\n  int f( int a )\n  {\n    return a+1; /* x */\n  }\n}", true);
        let c = parse("class A { int f(int a) { return a + 2; } }", true);
        assert_eq!(a.types[0].methods[0].fp, b.types[0].methods[0].fp);
        assert_ne!(a.types[0].methods[0].fp, c.types[0].methods[0].fp);
        // 문자열 안의 공백은 의미가 있다.
        let d = parse(r#"class A { String f() { return "a b"; } }"#, true);
        let e = parse(r#"class A { String f() { return "a  b"; } }"#, true);
        assert_ne!(d.types[0].methods[0].fp, e.types[0].methods[0].fp);
    }
}
