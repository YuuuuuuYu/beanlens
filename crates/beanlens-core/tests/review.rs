#![allow(clippy::unwrap_used)]
use beanlens_core::git;
use beanlens_core::index::Index;
use beanlens_core::project::Project;
use beanlens_core::review::{ChangeKind, Detail, Hint, OtherReason, Review, Status, review};
use beanlens_core::text::Lang;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Repo {
    dir: tempfile::TempDir,
    sub: PathBuf,
}

const SVC: &str = "src/main/java/com/shop/order/OrderServiceImpl.java";
const API: &str = "src/main/java/com/shop/order/OrderController.java";
const MAPPER: &str = "src/main/resources/mapper/OrderHistoryMapper.xml";

impl Repo {
    fn new() -> Self {
        Self::in_sub("")
    }

    /// 저장소 안의 하위 폴더에 프로젝트가 있는 경우
    fn in_sub(sub: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let r = Repo { sub: dir.path().join(sub), dir };
        copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shop"), &r.sub);
        r.git(&["init", "-q", "-b", "main"]);
        r.commit("init");
        r
    }

    fn git(&self, a: &[&str]) {
        let o = Command::new("git")
            .current_dir(self.dir.path())
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
            .args(a)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }

    fn commit(&self, m: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-qm", m]);
    }

    fn edit(&self, p: &str, from: &str, to: &str) {
        let f = self.sub.join(p);
        let s = std::fs::read_to_string(&f).unwrap();
        assert!(s.contains(from), "{p}에 '{from}'이 없음");
        std::fs::write(f, s.replacen(from, to, 1)).unwrap();
    }

    fn write(&self, p: &str, s: &str) {
        let f = self.sub.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, s).unwrap();
    }

    fn review(&self) -> Review {
        self.review_from("HEAD").unwrap()
    }

    fn review_from(&self, base: &str) -> Result<Review, git::Error> {
        let p = Project::open(&self.sub).unwrap();
        review(&p, &Index::build(&p), base, None)
    }
}

fn copy(a: &Path, b: &Path) {
    std::fs::create_dir_all(b).unwrap();
    for e in std::fs::read_dir(a).unwrap().flatten() {
        let to = b.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &to)
        } else {
            std::fs::copy(e.path(), to).map(|_| ()).unwrap()
        }
    }
}

fn impacts(r: &Review) -> Vec<String> {
    r.impacts.iter().map(|i| format!("{:?} {}", i.status, i.label)).collect()
}

fn titles(r: &Review) -> Vec<String> {
    r.changes.iter().map(|c| format!("{:?} {:?} {}", c.kind, c.status, c.title)).collect()
}

#[test]
fn nothing_changed() {
    let r = Repo::new().review();
    assert!(r.impacts.is_empty() && r.changes.is_empty() && r.others.is_empty() && r.hints.is_empty());
}

#[test]
fn service_change_reaches_api() {
    let r = Repo::new();
    r.edit(SVC, "\"CREATED\"", "\"NEW\"");
    let v = r.review();
    assert_eq!(titles(&v), ["Method Changed OrderServiceImpl.create"]);
    assert_eq!(impacts(&v), ["Affected POST /api/v1/orders"]);
    assert_eq!(v.changes[0].base_lines, Some((26, 34)));
}

#[test]
fn sql_fragment_change_reaches_all_users() {
    let r = Repo::new();
    r.edit(MAPPER, "order_history</sql>", "order_history_v2</sql>");
    let v = r.review();
    assert_eq!(
        titles(&v),
        ["Query Changed OrderHistoryMapper.insertHistory", "Query Changed OrderHistoryMapper.updateStatus"]
    );
    assert!(
        v.changes[0]
            .details
            .contains(&Detail::Tables { before: vec!["order_history".into()], after: vec!["order_history_v2".into()] })
    );
    assert_eq!(
        impacts(&v),
        ["Affected DELETE /api/v1/orders/{id}", "Affected POST /api/v1/orders", "Affected @KafkaListener order-paid"]
    );
}

#[test]
fn format_and_comment_only() {
    let r = Repo::new();
    r.edit(SVC, "memberDao.lock(request.memberId());", "// 잠금\n\n        memberDao.lock( request.memberId() );");
    r.edit(MAPPER, "update <include", "<!-- 상태 -->\n        update  <include");
    let v = r.review();
    assert!(v.changes.is_empty(), "{:?}", titles(&v));
    assert_eq!(v.others.iter().map(|o| o.reason).collect::<Vec<_>>(), [OtherReason::FormatOnly; 2]);
}

#[test]
fn import_only_change_is_not_called_format() {
    let r = Repo::new();
    r.edit(SVC, "import lombok.RequiredArgsConstructor;", "import lombok.*;");
    assert_eq!(r.review().others[0].reason, OtherReason::Other);
}

#[test]
fn moved_path_is_one_change() {
    let r = Repo::new();
    r.edit(API, "/by-id/{id}", "/lookup/{id}");
    let v = r.review();
    let i = v.impacts.iter().find(|i| i.before.is_some()).unwrap();
    assert_eq!(
        (i.label.as_str(), i.before.as_deref()),
        ("GET /api/v1/orders/lookup/{id}", Some("GET /api/v1/orders/by-id/{id}"))
    );
    assert!(v.impacts.iter().all(|i| i.status == Status::Changed));
}

#[test]
fn removed_api_is_reported() {
    let r = Repo::new();
    r.edit("src/main/java/com/shop/order/OrderApi.java", "@DeleteMapping(\"/{id}\")", "");
    let v = r.review();
    assert!(impacts(&v).contains(&"Removed DELETE /api/v1/orders/{id}".to_string()), "{:?}", impacts(&v));
}

#[test]
fn signature_change_is_not_add_and_remove() {
    let r = Repo::new();
    r.edit(SVC, "public void changeStatus(Long id)", "public void changeStatus(Long id, String why)");
    let v = r.review();
    let c = v.changes.iter().find(|c| c.title.ends_with("changeStatus")).unwrap();
    assert_eq!(c.status, Status::Changed);
    assert_eq!(c.details, [Detail::Signature { before: "(Long): void".into(), after: "(Long, String): void".into() }]);
}

#[test]
fn transaction_lost_on_interface_is_found() {
    let r = Repo::new();
    r.edit("src/main/java/com/shop/order/OrderService.java", "    @Transactional\n", "");
    let v = r.review();
    let c = v.changes.iter().find(|c| c.title == "OrderServiceImpl.create").unwrap();
    assert_eq!(
        c.details,
        [Detail::Tx { before: Some("@Transactional".into()), after: Some("@Transactional(readOnly)".into()) }]
    );
    assert!(v.hints.iter().any(|h| matches!(&h.hint, Hint::WriteInReadOnly { method, queries }
        if method == "OrderServiceImpl.create" && queries.len() == 3)));
    assert!(v.unreached.is_empty());
}

#[test]
fn self_invocation_hint_only_when_touched() {
    let r = Repo::new();
    r.edit(SVC, "\"CREATED\"", "\"NEW\"");
    assert!(!r.review().hints.iter().any(|h| matches!(h.hint, Hint::SelfInvocation { .. })));
    r.edit(SVC, "\"CANCELLED\"", "\"CANCEL\"");
    assert!(r.review().hints.iter().any(|h| matches!(&h.hint, Hint::SelfInvocation { caller, callee }
        if caller == "OrderServiceImpl.cancel" && callee == "OrderServiceImpl.changeStatus")));
}

#[test]
fn risky_sql_hints() {
    let r = Repo::new();
    r.edit(MAPPER, "where order_id = #{orderId}", "order by ${col}");
    let v = r.review();
    assert!(v.hints.iter().any(|h| matches!(&h.hint, Hint::Substitution { names, .. } if names == &["col"])));
    assert!(v.hints.iter().any(|h| matches!(h.hint, Hint::NoWhere { .. })));
}

#[test]
fn response_field_and_entity_reach_api() {
    let r = Repo::new();
    r.edit("src/main/java/com/shop/order/OrderRequest.java", "int count", "int count, String memo");
    let v = r.review();
    assert_eq!(v.changes[0].details, [Detail::FieldAdded { name: "memo".into() }]);
    assert_eq!(impacts(&v), ["Affected POST /api/v1/orders"]);

    let r = Repo::new();
    r.edit("src/main/java/com/shop/order/Order.java", "@Table(name = \"orders\")", "@Table(name = \"tb_order\")");
    let v = r.review();
    assert_eq!(v.changes[0].kind, ChangeKind::Entity);
    assert_eq!(v.impacts.len(), 3, "{:?}", impacts(&v));
}

#[test]
fn config_change_reaches_only_users_and_hides_secrets() {
    let r = Repo::new();
    r.edit("src/main/resources/application.yml", "local-secret", "super-secret-value");
    r.edit("src/main/resources/application.yml", "max-count: 10", "max-count: 99");
    let v = r.review();
    let json = serde_json::to_string(&v).unwrap();
    assert!(!json.contains("super-secret-value") && !json.contains("local-secret"));
    assert!(
        v.hints.iter().any(|h| matches!(&h.hint, Hint::SecretInConfig { key } if key == "spring.datasource.password"))
    );
    // maxCount 필드를 읽는 메서드가 없으므로 영향받는 API도 없다.
    assert!(v.impacts.is_empty(), "{:?}", impacts(&v));
    r.edit(SVC, "return saved;", "return maxCount > 0 ? saved : null;");
    r.commit("use");
    r.edit("src/main/resources/application.yml", "max-count: 99", "max-count: 100");
    assert_eq!(impacts(&r.review()), ["Affected POST /api/v1/orders"]);
}

#[test]
fn every_changed_file_is_listed() {
    let r = Repo::new();
    r.edit(SVC, "\"CREATED\"", "\"NEW\"");
    r.edit("build.gradle.kts", "3.0.4", "3.0.5");
    r.write("README.md", "hi");
    r.write("src/main/resources/static/한글 파일.txt", "x");
    r.write("src/test/java/com/shop/ATest.java", "class ATest {}");
    r.write("src/main/java/com/shop/Broken.java", "class Broken { void f( }");
    r.write("src/main/java/com/shop/package-info.java", "package com.shop;");
    std::fs::remove_file(r.sub.join("src/main/java/com/shop/order/MailNotifier.java")).unwrap();
    std::fs::remove_file(r.sub.join("src/main/resources/mapper/member.xml")).unwrap();
    let v = r.review();
    let mut seen: Vec<&str> =
        v.changes.iter().map(|c| c.file.as_str()).chain(v.others.iter().map(|o| o.path.as_str())).collect();
    seen.sort();
    seen.dedup();
    assert_eq!(
        seen,
        [
            "README.md",
            "build.gradle.kts",
            "src/main/java/com/shop/Broken.java",
            "src/main/java/com/shop/order/MailNotifier.java",
            SVC,
            "src/main/java/com/shop/package-info.java",
            "src/main/resources/mapper/member.xml",
            "src/main/resources/static/한글 파일.txt",
            "src/test/java/com/shop/ATest.java",
        ]
    );
    assert!(v.hints.iter().any(|h| matches!(h.hint, Hint::PartialFile { .. })));
}

#[test]
fn compares_with_fork_point_of_branch() {
    let r = Repo::new();
    r.git(&["checkout", "-qb", "feature"]);
    r.edit(SVC, "\"CREATED\"", "\"NEW\"");
    r.commit("feature");
    r.git(&["checkout", "-q", "main"]);
    r.write("main-only.txt", "x");
    r.commit("main");
    r.git(&["checkout", "-q", "feature"]);
    assert!(r.review().changes.is_empty());
    let v = r.review_from("main").unwrap();
    assert_eq!(titles(&v), ["Method Changed OrderServiceImpl.create"]);
    assert!(v.others.is_empty(), "main에서만 바뀐 파일은 이 브랜치의 변경이 아니다");
}

#[test]
fn project_in_subdirectory() {
    let r = Repo::in_sub("services/shop");
    r.edit(SVC, "\"CREATED\"", "\"NEW\"");
    std::fs::write(r.dir.path().join("outside.txt"), "x").unwrap();
    let v = r.review();
    assert_eq!(titles(&v), ["Method Changed OrderServiceImpl.create"]);
    assert_eq!(v.changes[0].file, SVC);
}

#[test]
fn clear_errors() {
    let r = Repo::new();
    assert_eq!(r.review_from("no-such").unwrap_err(), git::Error::UnknownBase("no-such".into()));
    assert!(r.review_from("--output=/tmp/x").is_err());
    let d = tempfile::tempdir().unwrap();
    let p = Project::open(d.path()).unwrap();
    let e = review(&p, &Index::build(&p), "HEAD", None).unwrap_err();
    assert_eq!(e, git::Error::NotARepository);
    assert_eq!(
        (e.text(Lang::Ko).as_str(), e.text(Lang::En).as_str()),
        ("git 저장소가 아닙니다", "Not a git repository")
    );
    assert!(std::process::Command::new("git").arg("init").arg("-q").current_dir(&p.root).status().unwrap().success());
    assert_eq!(review(&p, &Index::build(&p), "HEAD", None).unwrap_err(), git::Error::NoCommits);
}

#[test]
fn one_file_can_go_back_to_the_base() {
    for sub in ["", "back end/[api]"] {
        let r = Repo::in_sub(sub);
        let before = std::fs::read(r.sub.join(SVC)).unwrap();
        r.edit(SVC, "\"CREATED\"", "\"NEW\"");
        r.edit(API, "create", "create2");
        let base = beanlens_core::git::base(&r.sub, "HEAD").unwrap();
        beanlens_core::git::restore(&r.sub, &base, SVC).unwrap();
        assert_eq!(std::fs::read(r.sub.join(SVC)).unwrap(), before);
        assert_eq!(r.review().others.len() + r.review().changes.iter().filter(|c| c.file == SVC).count(), 0);
        assert!(r.review().changes.iter().any(|c| c.file == API), "다른 파일은 그대로 둔다");
        std::fs::remove_file(r.sub.join(MAPPER)).unwrap();
        beanlens_core::git::restore(&r.sub, &base, MAPPER).unwrap();
        assert!(r.sub.join(MAPPER).is_file(), "지운 파일도 되살린다");
        assert!(beanlens_core::git::restore(&r.sub, &base, "없는파일").is_err());
    }
}
