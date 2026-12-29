//! 왼쪽 목록의 우클릭 메뉴. 그 줄에서 할 수 있는 일만 보여준다.

use super::*;
use beanlens_core::git::history::{Commit, Scope};
use beanlens_core::index::EntryKind;
use beanlens_core::run::{self, RunKind};
use gpui_kit::component::menu::PopupMenu;
use look::icon;
use std::path::Path;

type Act = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

fn item(view: &Entity<Workspace>, picture: &str, label: impl Into<SharedString>, act: Act) -> PopupMenuItem {
    let view = view.clone();
    PopupMenuItem::new(label).icon(icon(picture)).on_click(move |_, w, cx| view.update(cx, |t, cx| act(t, w, cx)))
}

fn copy(text: String) -> Act {
    Rc::new(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
}

/// Windows의 탐색기는 `/`가 섞인 경로를 알아보지 못한다.
pub(super) fn native(p: &Path) -> PathBuf {
    p.components().collect()
}

pub(super) fn open_outside(l: Lang) -> &'static str {
    l.pick("기본 프로그램으로 열기", "Open with default app")
}

pub(super) fn reveal(l: Lang) -> &'static str {
    if cfg!(target_os = "macos") {
        l.pick("Finder에서 보기", "Reveal in Finder")
    } else if cfg!(windows) {
        l.pick("탐색기에서 보기", "Show in Explorer")
    } else {
        l.pick("파일 관리자에서 보기", "Show in file manager")
    }
}

/// 펼칠 수 있는 줄 아래의 모든 번호
fn below(i: &TreeItem, out: &mut Vec<SharedString>) {
    if !i.children.is_empty() {
        out.push(i.id.clone());
        i.children.iter().for_each(|c| below(c, out));
    }
}

impl Workspace {
    /// 폴더나 묶음을 통째로 펼치거나 접는다.
    fn fold(&mut self, ids: Vec<SharedString>, open: bool, cx: &mut Context<Self>) {
        self.toggled.extend(ids.into_iter().map(|i| (i, open)));
        self.rebuild(cx);
    }

    /// 지금 돌고 있는 에이전트. 보고 있는 것이 먼저다.
    fn live_agent(&self) -> Option<JobId> {
        let live = |j: &&JobInfo| j.kind == JobKind::Agent && j.state == JobState::Running;
        let mut all = self.jobs.iter().filter(live).map(|j| j.id);
        all.clone().find(|id| Some(*id) == self.job).or_else(|| all.next_back())
    }

    fn show_diff_of(&mut self, g: &Goto, window: &mut Window, cx: &mut Context<Self>) {
        self.title = None;
        self.open_file(g, window, cx);
        if let Some(c) = self.active.map(|a| &mut self.codes[a]) {
            c.show_diff = true;
        }
        self.update_diff(cx);
        cx.notify();
    }

    /// 메서드 본문의 첫 줄에 중단점을 건다. 이미 있으면 그대로 둔다.
    pub(super) fn stop_at(&mut self, g: &Goto, window: &mut Window, cx: &mut Context<Self>) {
        self.open_file(g, window, cx);
        let n = self.bps.len();
        // 애너테이션과 선언을 지나 처음으로 멈출 수 있는 줄
        for line in g.line..=g.end_line {
            self.toggle_breakpoint(line, cx);
            if self.bps.len() > n {
                self.notice = None;
                return;
            }
            if self.bps.len() < n {
                // 있던 것을 지웠으면 되살린다.
                self.toggle_breakpoint(line, cx);
                return;
            }
        }
    }
}

/// 파일이나 폴더의 git: 히스토리와 다른 지점과의 비교
pub(super) fn git_items(
    view: &Entity<Workspace>,
    mut menu: PopupMenu,
    path: &str,
    lines: Option<std::ops::Range<u32>>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let this = view.read(cx);
    let l = this.lang;
    let Some(s) = this.repo() else { return menu };
    if let Some(r) = lines {
        let g =
            Goto { path: path.into(), line: r.start, end_line: r.end.saturating_sub(1).max(r.start), removed: false };
        menu = menu.item(item(
            view,
            "history",
            l.pick("이 메서드의 히스토리", "History of this method"),
            Rc::new(move |t, w, cx| t.lines_history(&g, w, cx)),
        ));
    }
    let p = path.to_string();
    let name = if path.ends_with('/') {
        l.pick("이 폴더의 히스토리", "History of this folder")
    } else {
        l.pick("이 파일의 히스토리", "History of this file")
    };
    menu = menu.item(item(
        view,
        "history",
        name,
        Rc::new(move |t, w, cx| t.show_history(Scope { path: Some(p.clone()), ..Default::default() }, w, cx)),
    ));
    let (view, p) = (view.clone(), path.to_string());
    let label = l.pick("다른 브랜치와 비교", "Compare with a branch");
    menu.submenu_with_icon(Some(icon("git-compare")), label, window, cx, move |mut m, _, _| {
        m = m.max_h(px(420.)).scrollable(true);
        let last = ("HEAD".to_string(), l.pick("마지막 커밋", "Last commit").to_string());
        let all =
            s.local.iter().chain(&s.remote).filter(|b| s.branch.as_ref() != Some(b)).map(|b| (b.clone(), b.clone()));
        for (rev, name) in std::iter::once(last).chain(all) {
            let p = p.clone();
            let act: Act = Rc::new(move |t, w, cx| t.compare(rev.clone(), None, vec![p.clone()], w, cx));
            m = m.item(item(&view, "git-branch", name, act));
        }
        m
    })
}

/// 히스토리의 커밋에서 할 수 있는 일
fn commit_menu(view: &Entity<Workspace>, mut menu: PopupMenu, c: Commit, path: Option<String>, cx: &App) -> PopupMenu {
    let this = view.read(cx);
    let l = this.lang;
    let marked = this.marked.clone();
    let (a, p) = (c.clone(), path.clone());
    menu = menu.item(item(
        view,
        "git-compare",
        l.pick("이 커밋에서 바뀐 내용", "Changes in this commit"),
        Rc::new(move |t, w, cx| t.show_commit(a.clone(), p.clone(), w, cx)),
    ));
    let (a, p) = (c.id.clone(), path.clone());
    menu = menu.item(item(
        view,
        "git-compare",
        l.pick("지금 코드와 비교", "Compare with current code"),
        Rc::new(move |t, w, cx| t.compare(a.clone(), None, p.clone().into_iter().collect(), w, cx)),
    ));
    if let Some(m) = marked.filter(|m| m.id != c.id) {
        let name = match l {
            Lang::Ko => format!("골라 둔 커밋({})과 비교", m.short()),
            Lang::En => format!("Compare with the picked commit ({})", m.short()),
        };
        let (b, p) = (c.clone(), path.clone());
        menu = menu.item(item(
            view,
            "git-compare",
            name,
            Rc::new(move |t, w, cx| {
                // 어느 쪽을 먼저 골랐든 오래된 것에서 새것으로 보여준다.
                let (from, to) = if m.time <= b.time { (&m, &b) } else { (&b, &m) };
                t.compare(from.id.clone(), Some(to.id.clone()), p.clone().into_iter().collect(), w, cx)
            }),
        ));
    }
    let a = c.clone();
    menu = menu
        .item(item(
            view,
            "check",
            l.pick("비교할 커밋으로 골라 두기", "Pick for comparison"),
            Rc::new(move |t, _, cx| {
                t.marked = Some(a.clone());
                let say = format!("{}: {}", t.t("비교할 커밋", "Picked for comparison"), a.short());
                t.hint = Some(say);
                cx.notify();
            }),
        ))
        .item(item(
            view,
            "route",
            l.pick("이 커밋을 '변경' 탭의 기준으로", "Use as the base of the Changes tab"),
            Rc::new({
                let id = c.id.clone();
                move |t, w, cx| t.set_base(id.clone(), w, cx)
            }),
        ))
        .separator();
    let (a, b, d) = (c.clone(), c.clone(), c.clone());
    menu.item(item(
        view,
        "git-branch-plus",
        l.pick("여기서 새 브랜치…", "New branch from here…"),
        Rc::new(move |t, w, cx| t.open_branch_sheet(Some(a.clone()), w, cx)),
    ))
    .item(item(
        view,
        "cherry",
        l.pick("이 브랜치로 가져오기 (cherry-pick)", "Cherry-pick"),
        Rc::new(move |t, w, cx| t.apply_commit(&b, false, w, cx)),
    ))
    .item(item(
        view,
        "undo-2",
        l.pick("되돌리는 커밋 만들기 (revert)", "Revert this commit"),
        Rc::new(move |t, w, cx| t.apply_commit(&d, true, w, cx)),
    ))
    .separator()
    .item(item(view, "copy", l.pick("커밋 번호 복사", "Copy commit id"), copy(c.id.clone())))
    .item(item(view, "copy", l.pick("제목 복사", "Copy title"), copy(c.subject.clone())))
}

/// 파일 하나에 대해 할 수 있는 일. 목록과 소스 위의 메뉴가 함께 쓴다.
pub(super) fn file_items(
    view: &Entity<Workspace>,
    mut menu: PopupMenu,
    path: &str,
    line: Option<u32>,
    cx: &App,
) -> PopupMenu {
    let this = view.read(cx);
    let l = this.lang;
    let Some(root) = this.root.clone() else { return menu };
    let full = native(&root.join(path));
    let place = line.map(|n| format!("{path}:{n}"));
    if let Some(id) = this.live_agent() {
        let text = format!("@{} ", place.clone().unwrap_or_else(|| path.into()));
        menu = menu.item(item(
            view,
            "bot",
            l.pick("에이전트에 이 위치 넣기", "Insert this location into the agent"),
            Rc::new(move |t, w, cx| {
                t.sup.write(id, text.as_bytes());
                if t.settings.layout == Layout::Source {
                    t.set_layout(Layout::Split, w, cx);
                }
                t.show_job(id, w, cx);
            }),
        ));
    }
    if let Some(p) = place {
        menu = menu.item(item(view, "copy", l.pick("위치 복사 (파일:줄)", "Copy location (file:line)"), copy(p)));
    }
    menu = menu.item(item(view, "copy", l.pick("경로 복사", "Copy path"), copy(path.into())));
    menu =
        menu.item(item(view, "copy", l.pick("전체 경로 복사", "Copy absolute path"), copy(full.display().to_string())));
    if full.exists() {
        let dir = if full.is_dir() { full.clone() } else { full.parent().unwrap_or(&root).to_path_buf() };
        menu = menu.separator();
        if full.is_file() && !preview::runs(path) {
            let f = full.clone();
            menu = menu.item(item(view, "eye", open_outside(l), Rc::new(move |_, _, cx| cx.open_with_system(&f))));
        }
        menu = menu.item(item(view, "external-link", reveal(l), Rc::new(move |_, _, cx| cx.reveal_path(&full)))).item(
            item(
                view,
                "terminal",
                l.pick("여기서 터미널 열기", "Open terminal here"),
                Rc::new(move |t, w, cx| t.start_job_in(dir.clone(), String::new(), JobKind::Command, w, cx)),
            ),
        );
    }
    let changed = this.model.as_ref().and_then(|m| m.review.as_ref().ok()).is_some_and(|r| {
        let known = |s: Status| s != Status::Added;
        r.others.iter().any(|o| o.path == path && known(nav::file_status(o.status))) || r.base_src.contains_key(path)
    });
    if changed {
        let p = path.to_string();
        menu = menu.separator().item(
            item(
                view,
                "undo-2",
                l.pick("이 파일의 변경 되돌리기…", "Revert this file…"),
                Rc::new(move |t, w, cx| t.revert_file(p.clone(), w, cx)),
            )
            .danger(),
        );
    }
    menu
}

pub(super) fn row_menu(
    view: &Entity<Workspace>,
    mut menu: PopupMenu,
    tree: &TreeItem,
    row: &Row,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let this = view.read(cx);
    let l = this.lang;
    let id = tree.id.clone();
    if id.as_ref() == "work:" {
        return menu.item(item(
            view,
            "git-commit-horizontal",
            l.pick("커밋…", "Commit…"),
            Rc::new(|t, w, cx| t.open_commit_sheet(w, cx)),
        ));
    }
    if let Some(c) = id.strip_prefix("commit:").and_then(|c| this.commit_of(c)) {
        let path = c.path.clone().or_else(|| this.history.scope.path.clone().filter(|_| this.history.single()));
        return commit_menu(view, menu, c, path, cx);
    }
    if let Some((c, path)) = id.strip_prefix("cfile:").and_then(|r| r.split_once(':')) {
        let Some(c) = this.commit_of(c) else { return menu };
        let menu = commit_menu(view, menu, c, Some(path.to_string()), cx).separator();
        return git_items(view, menu, path, None, window, cx);
    }
    if let Some(g) = row.goto.clone() {
        let (at, r, name) = (g.clone(), row.clone(), id.clone());
        let label = if row.kind == Kind::Query {
            l.pick("SQL 보기", "Show SQL")
        } else {
            l.pick("코드 보기", "Show code")
        };
        menu = menu.item(item(
            view,
            "file-code",
            label,
            Rc::new(move |t, w, cx| {
                t.selected = Some(name.clone());
                t.open_file(&at, w, cx);
                t.title = Some(r.clone());
                t.rebuild(cx);
            }),
        ));
        let edited = matches!(row.status, Some(Status::Changed | Status::Added)) && !g.removed;
        if edited {
            let at = g.clone();
            menu = menu.item(item(
                view,
                "git-compare",
                l.pick("변경 비교", "Compare changes"),
                Rc::new(move |t, w, cx| t.show_diff_of(&at, w, cx)),
            ));
        }
        // 이 파일을 바로 실행할 수 있으면
        let run = this.model.as_ref().filter(|_| matches!(row.kind, Kind::File | Kind::Change | Kind::Part));
        if let Some(c) = run.and_then(|m| run::of_file(&m.project, &m.configs, &g.path)) {
            let test = matches!(c.kind, RunKind::Test { .. });
            let names = if test {
                [l.pick("테스트 실행", "Run tests"), l.pick("테스트 디버그", "Debug tests")]
            } else {
                [l.pick("실행", "Run"), l.pick("디버그", "Debug")]
            };
            menu = menu.separator();
            for (debug, (n, picture)) in names.into_iter().zip(["play", "debug"]).enumerate() {
                let c = c.clone();
                menu = menu.item(item(
                    view,
                    picture,
                    n,
                    Rc::new(move |t, w, cx| t.run_config(c.clone(), debug == 1, w, cx)),
                ));
            }
        }
        if row.kind == Kind::Entry && !g.removed && row.mark == Mark::Entry(EntryKind::Http) {
            let (at, r) = (g.clone(), row.clone());
            menu = menu
                .item(item(
                    view,
                    "send",
                    l.pick("요청 보내기", "Send a request"),
                    Rc::new(move |t, w, cx| {
                        // 처음 쓰면 이 기능을 켠다.
                        if !t.settings.api_call {
                            t.settings.api_call = true;
                            t.settings.save();
                        }
                        t.open_file(&at, w, cx);
                        t.title = Some(r.clone());
                        t.open_request(w, cx);
                    }),
                ))
                .item(item(view, "copy", l.pick("주소 복사", "Copy URL path"), copy(row.label.to_string())));
        }
        if matches!(row.kind, Kind::Entry | Kind::Method) && !g.removed && debug::source_lang(&g.path).is_some() {
            let at = g.clone();
            menu = menu.item(item(
                view,
                "circle-dot",
                l.pick("첫 줄에 중단점 걸기", "Break at the first line"),
                Rc::new(move |t, w, cx| t.stop_at(&at, w, cx)),
            ));
        }
        if row.kind == Kind::Method {
            menu = menu.item(item(view, "copy", l.pick("이름 복사", "Copy name"), copy(row.label.to_string())));
        }
        if let Some(q) = &row.sql {
            menu = menu.item(item(view, "copy", l.pick("SQL 복사", "Copy SQL"), copy(q.to_string())));
        }
        menu = menu.separator();
        if !g.removed {
            let lines = matches!(row.kind, Kind::Entry | Kind::Method).then_some(g.line..g.end_line + 1);
            menu = git_items(view, menu, &g.path, lines, window, cx).separator();
        }
        let line = (row.kind != Kind::File && g.line > 1).then_some(g.line);
        menu = file_items(view, menu, &g.path, line, cx);
    } else if let Some(d) = id.strip_prefix("dir:").or_else(|| id.strip_prefix("cdir:")) {
        menu = git_items(view, menu, d, None, window, cx).separator();
        menu = file_items(view, menu, d.trim_end_matches('/'), None, cx);
    } else if row.mark == Mark::Table && row.kind != Kind::Section {
        menu =
            menu.item(item(view, "copy", l.pick("테이블 이름 복사", "Copy table name"), copy(row.label.to_string())));
    }
    if matches!(row.kind, Kind::Section | Kind::Dir) && !tree.children.is_empty() {
        let mut ids = vec![];
        below(tree, &mut ids);
        let shut = ids.clone();
        if !menu.is_empty() {
            menu = menu.separator();
        }
        menu = menu
            .item(item(
                view,
                "chevrons-up-down",
                l.pick("모두 펼치기", "Expand all"),
                Rc::new(move |t, _, cx| t.fold(ids.clone(), true, cx)),
            ))
            .item(item(
                view,
                "chevrons-down-up",
                l.pick("모두 접기", "Collapse all"),
                Rc::new(move |t, _, cx| t.fold(shut.clone(), false, cx)),
            ));
    }
    menu
}
