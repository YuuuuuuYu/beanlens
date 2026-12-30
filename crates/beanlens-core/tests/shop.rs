//! 회사 프로젝트에서 흔한 까다로운 형태를 모은 작은 프로젝트로 확인한다.
#![allow(clippy::unwrap_used)]

use beanlens_core::flow::{FlowNode, flow, reaching};
use beanlens_core::index::{Index, Note, Target};
use beanlens_core::project::Project;
use std::path::Path;

fn index() -> Index {
    let p = Project::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shop")).unwrap();
    Index::build(&p)
}

fn lines(ix: &Index, n: &FlowNode, d: usize, out: &mut Vec<String>) {
    let pad = "  ".repeat(d);
    match n.target {
        Target::Method(m) => {
            let tx = ix.tx(m).map(|t| format!(" {}", t.label())).unwrap_or_default();
            out.push(format!("{pad}{}{tx}", ix.method_name(m)));
        }
        Target::Query(q) => {
            let q = &ix.queries[q];
            out.push(format!("{pad}{} {}", q.origin.label(), q.tables.join(",")));
        }
    }
    n.children.iter().for_each(|c| lines(ix, c, d + 1, out));
}

fn flow_of(label: &str) -> Vec<String> {
    let ix = index();
    let e = ix.entries.iter().find(|e| e.label == label).unwrap_or_else(|| panic!("{label} 없음"));
    let mut out = vec![];
    lines(&ix, &flow(&ix, e.method, &|_| false), 0, &mut out);
    out
}

#[test]
fn entries_resolve_constants_interfaces_and_config() {
    let ix = index();
    let l: Vec<_> = ix.entries.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(
        l,
        [
            "POST /api/v1/orders",
            "GET /api/v1/orders/by-id/{id}",
            "DELETE /api/v1/orders/{id}",
            "GET /api/v1/orders/{id}",
            "MemberFilter.doFilterInternal",
            "@Around execution(* com.shop..*Service.*(..))",
            "@KafkaListener order-paid",
            "@Scheduled cron=0 0 3 * * *",
        ]
    );
}

#[test]
fn flow_joins_jpa_mybatis_jdbc_and_kotlin() {
    assert_eq!(
        flow_of("POST /api/v1/orders"),
        [
            "OrderController.create",
            "  OrderServiceImpl.create @Transactional",
            "    MemberDao.lock",
            "      MyBatis TB_MEMBER,TB_MEMBER_GRADE",
            "    JPA orders",
            "    OrderHistoryMapper.insertHistory",
            "      MyBatis order_history",
            "    CouponService.use @Transactional(REQUIRES_NEW)",
            "      CouponRepository.findByMemberId",
            "        JPA coupon",
            "      JPA coupon",
            "    SmsNotifier.send",
            "      JDBC sms_outbox",
        ]
    );
}

#[test]
fn flow_follows_custom_repository_and_querydsl() {
    assert_eq!(
        flow_of("GET /api/v1/orders/{id}"),
        [
            "OrderController.get",
            "  OrderServiceImpl.get @Transactional(readOnly)",
            "    OrderRepositoryCustomImpl.search",
            "      QueryDSL order_item,orders",
            "    OrderRepository.findWithItems",
            "      JPA orders,order_item",
        ]
    );
}

#[test]
fn field_name_picks_bean_when_several_implement() {
    let f = flow_of("DELETE /api/v1/orders/{id}");
    assert!(f.iter().any(|l| l.contains("MailNotifier.send")), "{f:#?}");
    assert!(!f.iter().any(|l| l.contains("SmsNotifier")), "{f:#?}");
}

#[test]
fn dynamic_sql_is_marked() {
    let ix = index();
    let q = ix.queries.iter().find(|q| q.name == "OrderHistoryMapper.updateStatus").unwrap();
    assert_eq!(q.notes, [Note::DynamicSql(vec!["if".into()])]);
    assert!(q.write);
}

#[test]
fn table_change_reaches_every_entry() {
    let ix = index();
    let q: Vec<Target> = ix
        .queries
        .ids()
        .filter(|q| ix.queries[*q].tables.iter().any(|t| t == "order_history"))
        .map(Target::Query)
        .collect();
    let hit = reaching(&ix, &q);
    let l: Vec<_> = ix.entries.iter().filter(|e| hit.contains(&e.method)).map(|e| e.label.as_str()).collect();
    assert_eq!(
        l,
        [
            "POST /api/v1/orders",
            "DELETE /api/v1/orders/{id}",
            "@KafkaListener order-paid",
            "@Scheduled cron=0 0 3 * * *"
        ]
    );
}

#[test]
fn config_keys_find_users() {
    let ix = index();
    let u = ix.config_users("order.maxCount");
    assert_eq!(u.len(), 1);
    assert_eq!(ix.types[u[0].ty].fqn, "com.shop.order.OrderServiceImpl");
    assert!(ix.config_users("order.notify-url").is_empty());
}
