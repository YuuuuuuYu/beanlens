//! 만들어진 코드는 사람이 쓴 코드보다 훨씬 깊게 겹친다. 스택이 넘치면 프로그램이 통째로 꺼지므로, 작은 스택에서 읽고
//! 비교하고 버리는 데까지 해 본다.
#![allow(clippy::unwrap_used)]

use beanlens_core::facts::Lang;
use beanlens_core::git::{ChangedFile, FileStatus};
use beanlens_core::index::Index;
use beanlens_core::parse::lines;
use beanlens_core::project::parse_file;
use beanlens_core::{flow, review, style, tidy};
use std::sync::Arc;

const N: usize = 2000;

/// Windows의 주 스레드만 한 스택
fn small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(1024 * 1024).spawn(f).unwrap().join().unwrap();
}

fn around(open: &str, inner: &str, close: &str) -> String {
    format!("{}{inner}{}", open.repeat(N), close.repeat(N))
}

fn try_all(path: &'static str, src: String) {
    small_stack(move || {
        let ix = Index::from_files(vec![Arc::new(parse_file(path, &src))]);
        let changed = [ChangedFile { path: path.into(), status: FileStatus::Modified }];
        drop(review::compare(&ix, "HEAD".into(), &changed, [(path.to_string(), format!("{src}\n"))].into()));
        for m in ix.methods.ids().take(3) {
            drop(flow::flow(&ix, m, &|_| true));
        }
        let lang = if path.ends_with(".kt") { Lang::Kotlin } else { Lang::Java };
        lines::breakable(lang, &src, 3);
        let indent = style::Indent { size: 4, tabs: false };
        let style = style::Style { indent, indent_case: None, trim: true, final_newline: true, imports: None };
        drop(tidy::tidy(Some(lang), &src, &style, None));
    });
}

#[test]
fn deep_java() {
    let bodies = [
        format!("String s = {};", vec!["\"select a from t \""; N].join(" + ")),
        format!("String s = {};", around("\"a\" + (", "\"b\"", ")")),
        format!("new StringBuilder(){}.toString();", ".append(\"x\")".repeat(N)),
        vec!["if (a) { b(); }"; N].join(" else "),
        format!("{};", around("f(", "1", ")")),
        format!("{};", around("f(() -> ", "1", ")")),
        format!("int[] a = {};", around("{", "1", "}")),
        format!("{} x = null;", around("A<", "B", ">")),
        format!("a{}.go();", ".b".repeat(N)),
        around("{", "", "}"),
    ];
    for b in bodies {
        try_all("src/main/java/a/A.java", format!("package a;\n@Service class A {{ void m() {{\n{b}\n}} }}"));
    }
    try_all("src/main/java/a/A.java", around("class A { ", "", "}"));
    try_all("src/main/java/a/A.java", format!("{} class C {{}}", around("@A(", "1", ")")));
    // 차례로 부르는 메서드
    let methods: String = (0..N).map(|i| format!("void m{i}() {{ m{}(); }}\n", i + 1)).collect();
    try_all("src/main/java/a/A.java", format!("package a;\n@Service class A {{\n{methods} void m{N}() {{}} }}"));
}

#[test]
fn deep_kotlin() {
    let bodies = [
        format!("val s = {}", vec!["\"a\""; N].join(" + ")),
        format!("listOf(1){}", ".map { it }".repeat(N)),
        format!("val s = {}", around("(", "1", ")")),
        format!("val s = {}", around("\"${", "a", "}\"")),
        around("f { ", "", "}"),
        around("f(", "1", ")"),
    ];
    for b in bodies {
        try_all("src/main/kotlin/a/A.kt", format!("package a\nclass A {{ fun m() {{\n{b}\n}} }}"));
    }
}
