//! 주 화면 그리기.

use super::*;
use gpui_kit::component::input::{GutterColumn, InputHitArea};
use gpui_kit::component::tooltip::Tooltip;
use look::{icon, key, status_chip};

const ROW: Pixels = px(27.);

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.root.is_none() { self.welcome(cx).into_any_element() } else { self.panes(window, cx) };
        v_flex()
            .key_context(self.key_context().as_str())
            .track_focus(&self.focus)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(13.))
            .on_key_down(cx.listener(|t, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" && t.sheet.is_some() {
                    t.close_sheet(w, cx);
                }
            }))
            .on_action(cx.listener(|t, _: &ShowSource, w, cx| t.set_layout(Layout::Source, w, cx)))
            .on_action(cx.listener(|t, _: &ShowCommand, w, cx| t.set_layout(Layout::Command, w, cx)))
            .on_action(cx.listener(|t, _: &ShowSplit, w, cx| t.set_layout(Layout::Split, w, cx)))
            .on_action(cx.listener(|t, _: &Refresh, w, cx| {
                t.pending.all = true;
                t.load(w, cx);
            }))
            .on_action(cx.listener(|t, _: &FocusFilter, w, cx| t.filter.update(cx, |f, cx| f.focus(w, cx))))
            .on_action(cx.listener(|t, _: &NewTerminal, w, cx| t.start_job(String::new(), JobKind::Command, w, cx)))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::toggle_diff))
            .on_action(cx.listener(Self::pick_folder))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(|t, _: &RunConfigured, w, cx| t.run_selected(false, w, cx)))
            .on_action(cx.listener(|t, _: &DebugConfigured, w, cx| t.run_selected(true, w, cx)))
            .on_action(cx.listener(Self::stop_selected))
            .on_action(cx.listener(|t, _: &TidyChanged, w, cx| t.tidy(false, w, cx)))
            .on_action(cx.listener(Self::toggle_at_cursor))
            .on_action(cx.listener(|t, _: &Continue, _, cx| t.debug_step(debug::CONTINUE, cx)))
            .on_action(cx.listener(|t, _: &StepOver, _, cx| t.debug_step(debug::OVER, cx)))
            .on_action(cx.listener(|t, _: &StepInto, _, cx| t.debug_step(debug::INTO, cx)))
            .on_action(cx.listener(|t, _: &StepOut, _, cx| t.debug_step(debug::OUT, cx)))
            .child(self.top(cx))
            // 창을 옮기거나 닫을 수 있게 제목 줄은 가리지 않는다.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .children(self.drop_layer(cx))
                    .children(self.sheet_layer(cx)),
            )
            .child(self.bottom(cx))
    }
}

fn mb(b: u64) -> String {
    let m = b as f64 / 1_048_576.;
    if m >= 1024. { format!("{:.1}GB", m / 1024.) } else { format!("{m:.0}MB") }
}

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// 제목 줄에 놓는 단추 묶음. Windows에서 제목 줄은 창을 끄는 곳이라, 가려 두지 않으면
/// 누른 것이 창 옮기기로 넘어가고 단추의 클릭은 사라진다.
fn on_title_bar() -> Div {
    h_flex().h_full().items_center().occlude()
}

/// 그림과 이름이 붙은 탭
fn tab(picture: gpui_kit::component::Icon, name: impl Into<SharedString>) -> Tab {
    let name = name.into();
    Tab::new().aria_label(name.clone()).child(h_flex().gap_1p5().items_center().child(picture).child(name))
}

/// 커밋 번호면 앞자리만, 브랜치면 그대로
fn short_id(rev: &str) -> String {
    let id = rev.len() >= 40 && rev.bytes().all(|b| b.is_ascii_hexdigit());
    if id { rev[..8].into() } else { rev.into() }
}

fn small(name: &str) -> gpui_kit::component::Icon {
    icon(name).size(px(13.)).flex_none()
}

impl Workspace {
    // ── 위쪽 줄 ─────────────────────────────────────────────

    fn top(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let name = self.root.as_ref().map(|r| name_of(r)).unwrap_or_else(|| "beanlens".into());
        let layouts = [
            (Layout::Source, l.pick("소스", "Source"), "file-code"),
            (Layout::Command, l.pick("명령", "Commands"), "terminal"),
            (Layout::Split, l.pick("분할", "Split"), "columns-2"),
        ];
        let at = layouts.iter().position(|(x, ..)| *x == self.settings.layout).unwrap_or(2);
        let view = cx.entity();
        let logo = img(crate::assets::LOGO).size(px(18.)).flex_none();
        let project = Button::new("project")
            .ghost()
            .small()
            .label(name)
            .icon(small("folder").text_color(Tone::Orange.color(cx)))
            .dropdown_caret(true)
            .tooltip(l.pick("프로젝트 바꾸기", "Switch project"))
            .dropdown_menu({
                let view = view.clone();
                move |menu, _, cx| {
                    let this = view.read(cx);
                    let open = this.t("다른 폴더 열기", "Open another folder").to_string();
                    let recent = this.settings.recent.clone();
                    let mut menu = menu.item(PopupMenuItem::new(open).action(Box::new(OpenFolder)));
                    if recent.len() > 1 {
                        menu = menu.separator();
                    }
                    for p in recent.into_iter().skip(1) {
                        let view = view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(p.display().to_string())
                                .on_click(move |_, w, cx| view.update(cx, |t, cx| t.open_root(p.clone(), w, cx))),
                        );
                    }
                    menu
                }
            });
        TitleBar::new().child(
            h_flex()
                .w_full()
                .h_full()
                .pr_2()
                .gap_3()
                .items_center()
                .child(logo)
                .child(
                    on_title_bar()
                        .gap_2()
                        .child(project)
                        .children(self.branch_menu(cx))
                        .when(self.root.is_some(), |d| d.child(self.base_picker(cx))),
                )
                .child(div().flex_1())
                .child(
                    on_title_bar()
                        .gap_3()
                        .children(self.run_bar(cx))
                        .when(self.root.is_some(), |d| {
                            d.child(
                                TabBar::new("layout")
                                    .segmented()
                                    .small()
                                    .selected_index(at)
                                    .children(layouts.iter().enumerate().map(|(i, (_, n, p))| {
                                        let tone = if i == at { cx.theme().primary } else { muted };
                                        tab(small(p).text_color(tone), n.to_string())
                                    }))
                                    .on_click(cx.listener(move |t, i: &usize, w, cx| {
                                        let l = [Layout::Source, Layout::Command, Layout::Split][*i];
                                        t.set_layout(l, w, cx);
                                    })),
                            )
                        })
                        .child(self.settings_menu(cx)),
                ),
        )
    }

    fn base_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let last = self.t("마지막 커밋", "last commit").to_string();
        let now = if self.base == "HEAD" { last.clone() } else { short_id(&self.base) };
        let label = format!("{}: {now}", self.t("비교 기준", "Compare with"));
        Button::new("base")
            .outline()
            .xsmall()
            .label(label)
            .icon(small("git-compare").text_color(Tone::Orange.color(cx)))
            .dropdown_caret(true)
            .tooltip(self.t(
                "여기와 비교해 바뀐 것을 '변경' 탭과 '변경 비교'에 보여줍니다",
                "The Changes tab and Compare show what differs from this",
            ))
            .dropdown_menu(move |menu, _, cx| {
                let this = view.read(cx);
                let repo = this.repo();
                let branches = repo.iter().flat_map(|s| s.local.iter().chain(&s.remote)).cloned().collect::<Vec<_>>();
                let base = this.base.clone();
                // 히스토리에서 고른 커밋
                let own = (base != "HEAD" && !branches.contains(&base)).then(|| (base.clone(), short_id(&base)));
                let mut menu = menu.max_h(px(420.)).scrollable(true);
                for (rev, name) in std::iter::once(("HEAD".to_string(), last.clone()))
                    .chain(own)
                    .chain(branches.into_iter().map(|b| (b.clone(), b)))
                {
                    let view = view.clone();
                    let on = base == rev;
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .checked(on)
                            .on_click(move |_, w, cx| view.update(cx, |t, cx| t.set_base(rev.clone(), w, cx))),
                    );
                }
                menu
            })
    }

    fn settings_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        Button::new("settings")
            .ghost()
            .small()
            .icon(IconName::Settings)
            .tooltip(self.t("설정", "Settings").to_string())
            .dropdown_menu(move |menu, window, cx| {
                let this = view.read(cx);
                let (s, l, keys) = (this.settings.clone(), this.lang, this.keys);
                let item = {
                    let view = view.clone();
                    move |name: &str, on: bool, f: fn(&mut Settings)| {
                        let view = view.clone();
                        PopupMenuItem::new(name.to_string())
                            .checked(on)
                            .on_click(move |_, w, cx| view.update(cx, |t, cx| t.change_settings(f, w, cx)))
                    }
                };
                let (looks, langs, shortcut, limit, extra) =
                    (item.clone(), item.clone(), item.clone(), item.clone(), item.clone());
                let menu = menu
                    .item(item(l.pick("자동 저장", "Save automatically"), s.auto_save, |s| {
                        s.auto_save = !s.auto_save
                    }))
                    .when(this.root.is_some(), |m| {
                        let view = view.clone();
                        m.item(
                            PopupMenuItem::new(l.pick("IDE 설정 가져오기…", "Import IDE settings…"))
                                .icon(icon("import"))
                                .on_click(move |_, w, cx| view.update(cx, |t, cx| t.look_for_ide(false, w, cx))),
                        )
                    })
                    .separator();
                let (look, mb, min, api) = (s.look, s.memory_budget_mb, s.agent_minutes, s.api_call);
                let (imported, view, place_view) = (s.imported.map(|i| i.name), view.clone(), view.clone());
                menu.submenu(l.pick("화면", "Appearance"), window, cx, move |m, _, _| {
                    m.item(looks(l.pick("시스템에 맞춤", "Match system"), look == Look::System, |s| {
                        s.look = Look::System
                    }))
                    .item(looks(l.pick("밝게", "Light"), look == Look::Light, |s| s.look = Look::Light))
                    .item(looks(l.pick("어둡게", "Dark"), look == Look::Dark, |s| s.look = Look::Dark))
                })
                .submenu(l.pick("패널 배치", "Panel layout"), window, cx, {
                    let view = place_view;
                    move |m, _, cx| arrange::presets(&view, m, cx)
                })
                .submenu("Language", window, cx, move |m, _, _| {
                    m.item(langs("한국어", l == Lang::Ko, |s| s.lang = Some("ko".into()))).item(langs(
                        "English",
                        l == Lang::En,
                        |s| s.lang = Some("en".into()),
                    ))
                })
                .submenu(l.pick("단축키", "Shortcuts"), window, cx, move |m, _, _| {
                    let from = |name: &str, f: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
                        let view = view.clone();
                        PopupMenuItem::new(name.to_string())
                            .on_click(move |_, w, cx| view.update(cx, |t, cx| f(t, w, cx)))
                    };
                    m.item(shortcut("IntelliJ", keys == Keys::IntelliJ, |s| s.keys = Some(Keys::IntelliJ)))
                        .item(shortcut("Eclipse", keys == Keys::Eclipse, |s| s.keys = Some(Keys::Eclipse)))
                        .when_some(imported.as_ref(), |m, n| {
                            let name = format!("{n} ({})", l.pick("가져옴", "imported"));
                            m.item(shortcut(&name, keys == Keys::Imported, |s| s.keys = Some(Keys::Imported)))
                        })
                        .separator()
                        .item(from(
                            l.pick("내 IntelliJ에서 가져오기", "Import from my IntelliJ"),
                            Workspace::import_intellij,
                        ))
                        .item(from(
                            l.pick("내 Eclipse에서 가져오기", "Import from my Eclipse"),
                            Workspace::import_eclipse,
                        ))
                })
                .submenu(l.pick("에이전트 제한", "Agent limits"), window, cx, move |m, _, _| {
                    m.label(l.pick("메모리 예산(전체)", "Memory budget (total)"))
                        .item(limit(l.pick("제한 없음", "No limit"), mb.is_none(), |s| s.memory_budget_mb = None))
                        .item(limit("2GB", mb == Some(2048), |s| s.memory_budget_mb = Some(2048)))
                        .item(limit("4GB", mb == Some(4096), |s| s.memory_budget_mb = Some(4096)))
                        .item(limit("8GB", mb == Some(8192), |s| s.memory_budget_mb = Some(8192)))
                        .separator()
                        .label(l.pick("시간 상한(하나당)", "Time limit (each)"))
                        .item(limit(l.pick("제한 없음", "No limit"), min.is_none(), |s| s.agent_minutes = None))
                        .item(limit(l.pick("30분", "30 minutes"), min == Some(30), |s| s.agent_minutes = Some(30)))
                        .item(limit(l.pick("2시간", "2 hours"), min == Some(120), |s| s.agent_minutes = Some(120)))
                })
                .submenu(l.pick("추가 기능", "Extras"), window, cx, move |m, _, _| {
                    m.item(extra(l.pick("API 호출", "API calls"), api, |s| s.api_call = !s.api_call))
                })
            })
    }

    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let recent = self.settings.recent.clone();
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .child(img(crate::assets::LOGO_LARGE).size(px(88.)))
            .child(div().text_size(px(20.)).font_semibold().child("beanlens"))
            .child(
                div().text_color(muted).child(
                    self.t(
                        "바뀐 Spring 코드를 API → 서비스 → 저장소 → 테이블 흐름으로 확인합니다",
                        "Review Spring changes as API → service → repository → table flows",
                    )
                    .to_string(),
                ),
            )
            .children(self.notice.clone().map(|n| div().max_w(px(560.)).text_color(cx.theme().danger).child(n)))
            .child(
                Button::new("open")
                    .primary()
                    .icon(icon("folder-open"))
                    .label(self.t("Spring 프로젝트 열기", "Open a Spring project").to_string())
                    .on_click(cx.listener(|t, _, w, cx| t.pick_folder(&OpenFolder, w, cx))),
            )
            .child(v_flex().gap_1().items_center().children(recent.into_iter().enumerate().map(|(i, p)| {
                let label = p.display().to_string();
                Button::new(("recent", i))
                    .ghost()
                    .small()
                    .icon(small("folder").text_color(Tone::Orange.color(cx)))
                    .label(label)
                    .on_click(cx.listener(move |t, _, w, cx| t.open_root(p.clone(), w, cx)))
            })))
    }

    // ── 목록 ────────────────────────────────────────────────

    pub(super) fn nav(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(commit) = self.commit_panel(cx) {
            return commit;
        }
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let review = self.model.as_ref().and_then(|m| m.review.as_ref().ok());
        // 확인할 곳까지 합친 수가 아니라, 바뀐 파일의 수를 적는다.
        let changed = review.map(|r| {
            let mut f: HashSet<&str> = r.changes.iter().map(|c| c.file.as_str()).collect();
            f.extend(r.others.iter().map(|o| o.path.as_str()));
            f.len()
        });
        let base = if self.base == "HEAD" {
            l.pick("마지막 커밋", "the last commit").into()
        } else {
            short_id(&self.base)
        };
        let tabs = [
            (NavTab::Changes, l.pick("변경", "Changes"), "git-compare", Tone::Orange),
            (NavTab::Structure, l.pick("구조", "Structure"), "route", Tone::Blue),
            (NavTab::Files, l.pick("파일", "Files"), "folder", Tone::Teal),
            (NavTab::History, l.pick("히스토리", "History"), "history", Tone::Violet),
        ];
        let about: String = match (self.tab, l) {
            (NavTab::Changes, Lang::Ko) => format!("{base} 뒤에 바뀐 것"),
            (NavTab::Changes, Lang::En) => format!("Changed since {base}"),
            (NavTab::Structure, Lang::Ko) => "API를 펼치면 서비스와 쿼리까지의 흐름이 나옵니다".into(),
            (NavTab::Structure, Lang::En) => "Expand an API to follow it down to the queries".into(),
            (NavTab::Files, Lang::Ko) => "폴더 그대로의 파일입니다. 우클릭하면 할 수 있는 일이 나옵니다".into(),
            (NavTab::Files, Lang::En) => "Files as they are on disk. Right-click for actions".into(),
            (NavTab::History, Lang::Ko) => "커밋을 누르면 바뀐 내용이 나옵니다. 우클릭하면 비교할 수 있습니다".into(),
            (NavTab::History, Lang::En) => "Click a commit to see its changes. Right-click to compare".into(),
        };
        let at = tabs.iter().position(|(t, ..)| *t == self.tab).unwrap_or(0);
        let empty = self.rows.borrow().is_empty();
        let message = if let Some(e) = &self.error {
            e.clone()
        } else if self.model.is_none() {
            self.t("프로젝트를 읽는 중입니다", "Reading the project").into()
        } else if !self.filter.read(cx).value().trim().is_empty() {
            self.t("찾는 내용이 없습니다", "Nothing found").into()
        } else if self.tab == NavTab::Changes {
            match self.model.as_ref().map(|m| &m.review) {
                Some(Err(e)) => e.clone(),
                _ => self.t("기준과 비교해 바뀐 것이 없습니다", "Nothing has changed since the base").into(),
            }
        } else if self.tab == NavTab::History {
            match (&self.history.error, self.repo()) {
                (_, None) => self.t("git 저장소가 아닙니다", "Not a git repository").into(),
                (Some(e), _) => e.clone(),
                _ if self.history.loading => self.t("커밋을 읽는 중입니다", "Reading commits").into(),
                _ => self.t("커밋이 없습니다", "No commits").into(),
            }
        } else {
            self.t("Spring 진입점을 찾지 못했습니다", "No Spring entry points found").into()
        };
        let rows = self.rows.clone();
        let (view, all) = (cx.entity(), self.rows.clone());
        let list = tree(&self.tree, move |ix, entry, _, _, cx| {
            let row = rows.borrow().get(&entry.item().id).cloned();
            render_row(l, ix, entry.depth(), entry.is_folder(), entry.is_expanded(), row, cx)
        })
        .context_menu(move |_, entry, menu, window, cx| {
            let row = all.borrow().get(&entry.item().id).cloned();
            match row {
                Some(r) => menu::row_menu(&view, menu, entry.item(), &r, window, cx),
                None => menu,
            }
        });
        let history = (self.tab == NavTab::History).then(|| self.history_bar(cx)).flatten();
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(
                h_flex().px_2().pt_2().gap_1().items_center().child(self.grip(Pane::List, cx)).child(
                    TabBar::new("nav")
                        .segmented()
                        .flex_1()
                        .min_w_0()
                        .selected_index(at)
                        .children(tabs.iter().enumerate().map(|(i, (t, n, p, tone))| {
                            let color = if i == at { tone.color(cx) } else { muted };
                            tab(small(p).text_color(color), n.to_string())
                                .when_some(changed.filter(|n| *t == NavTab::Changes && *n > 0), |d, n| {
                                    d.suffix(div().pr_2().child(look::chip(n.to_string(), Tone::Orange, cx)))
                                })
                                .flex_auto()
                        }))
                        .on_click(cx.listener(|t, i: &usize, w, cx| {
                            t.set_tab([NavTab::Changes, NavTab::Structure, NavTab::Files, NavTab::History][*i], w, cx)
                        })),
                ),
            )
            .children(history)
            .child(
                h_flex()
                    .px_3()
                    .pt_2()
                    .gap_1()
                    .items_center()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(div().flex_1().min_w_0().truncate().child(about))
                    .children((self.tab == NavTab::Changes).then(|| self.group_switch(cx)))
                    .child(self.legend(cx)),
            )
            .child(
                div()
                    .px_2()
                    .py_2()
                    .child(Input::new(&self.filter).small().cleanable(true).prefix(small("search").text_color(muted))),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_1()
                    .map(|d| if empty { d.child(div().p_3().text_color(muted).child(message)) } else { d.child(list) }),
            )
            .into_any_element()
    }

    /// 변경을 폴더별로 볼까, API별로 볼까
    fn group_switch(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let by = self.settings.changes_by;
        let one = |on: ChangesBy, picture: &str, name: &'static str, tone: Tone| {
            tab(small(picture).text_color(if by == on { tone.color(cx) } else { muted }), name)
        };
        TabBar::new("changes-by")
            .segmented()
            .xsmall()
            .flex_none()
            .selected_index((by == ChangesBy::Api) as usize)
            .child(one(ChangesBy::Folder, "folder-tree", l.pick("폴더별", "Folders"), Tone::Sand))
            .child(one(ChangesBy::Api, "route", l.pick("API별", "APIs"), Tone::Blue))
            .on_click(cx.listener(|t, i: &usize, _, cx| {
                t.settings.changes_by = [ChangesBy::Folder, ChangesBy::Api][*i];
                t.settings.save();
                t.rebuild(cx);
            }))
    }

    /// 그림과 색의 뜻
    fn legend(&self, _: &mut Context<Self>) -> impl IntoElement + use<> {
        let l = self.lang;
        Button::new("legend")
            .ghost()
            .xsmall()
            .icon(small("info"))
            .tooltip(l.pick("그림과 색의 뜻", "What the icons and colors mean"))
            .dropdown_menu(move |menu, _, _| {
                let marks = [
                    (Mark::Controller, l.pick("컨트롤러: 요청을 받는 곳", "Controller: receives requests")),
                    (Mark::Service, l.pick("서비스: 업무 처리", "Service: business logic")),
                    (Mark::Repository, l.pick("저장소·매퍼: DB로 가는 곳", "Repository or mapper: talks to the DB")),
                    (Mark::Query, l.pick("쿼리: 실행되는 SQL", "Query: the SQL that runs")),
                    (Mark::Component, l.pick("그 밖의 클래스", "Other classes")),
                    (Mark::Warning, l.pick("실수하기 쉬워 확인할 곳", "Worth checking: easy to get wrong")),
                ];
                let states = [
                    (Status::Changed, l.pick("내용이 바뀜", "Edited")),
                    (Status::Added, l.pick("새로 생김", "New")),
                    (Status::Removed, l.pick("없어짐", "Gone")),
                    (Status::Affected, l.pick("그대로지만 바뀐 코드를 부름", "Untouched, but calls changed code")),
                ];
                let mut menu = menu.label(l.pick("그림: 무엇인가", "Icon: what it is"));
                for (m, text) in marks {
                    menu = menu.item(PopupMenuItem::element(move |_, cx| {
                        let (p, tone) = look::mark(m).unwrap_or(("box", Tone::Gray));
                        h_flex().gap_2().items_center().child(small(p).text_color(tone.color(cx))).child(text)
                    }));
                }
                menu = menu.separator().label(l.pick("오른쪽 표시: 어떻게 바뀌었나", "Right side: how it changed"));
                for (s, text) in states {
                    menu = menu.item(PopupMenuItem::element(move |_, cx| {
                        h_flex().gap_2().items_center().child(status_chip(l, s, cx)).child(text)
                    }));
                }
                menu
            })
    }

    // ── 소스 ────────────────────────────────────────────────

    /// 안내와 오류. 오류가 먼저다.
    pub(super) fn banners(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let line = |picture: &str, text: String, tone: Tone, cx: &App| {
            h_flex()
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .flex_wrap()
                .bg(tone.soft(cx))
                .text_size(px(12.5))
                .child(small(picture).text_color(tone.color(cx)))
                .child(div().flex_1().min_w(px(200.)).child(text))
        };
        let mut out = vec![];
        if let Some(n) = &self.notice {
            let close = Button::new("close-notice").ghost().xsmall().icon(IconName::Close).on_click(cx.listener(
                |t, _, _, cx| {
                    t.notice = None;
                    cx.notify();
                },
            ));
            out.push(line("triangle-alert", n.clone(), Tone::Red, cx).child(close).into_any_element());
        }
        if let Some(n) = &self.hint {
            let undo = self.undo.is_some().then(|| {
                Button::new("undo-hint")
                    .outline()
                    .xsmall()
                    .icon(small("undo-2"))
                    .label(self.t("되돌리기", "Undo").to_string())
                    .on_click(cx.listener(|t, _, w, cx| t.undo_last(w, cx)))
            });
            let close = Button::new("close-hint").ghost().xsmall().icon(IconName::Close).on_click(cx.listener(
                |t, _, _, cx| {
                    (t.hint, t.undo) = (None, None);
                    cx.notify();
                },
            ));
            out.push(line("info", n.clone(), Tone::Blue, cx).children(undo).child(close).into_any_element());
        }
        out
    }

    /// 아무것도 열지 않았을 때: 무엇부터 할 수 있는지
    fn source_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let cmd = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
        let find = |a: beanlens_core::keymap::Act| {
            let k = self.bound.0.iter().find(|(x, _)| *x == a).and_then(|(_, v)| v.first());
            k.map(|k| {
                let up = |w: &str| w[..1].to_uppercase() + &w[1..];
                k.split('-').map(up).collect::<Vec<_>>().join("+")
            })
        };
        let mut tips = vec![
            (format!("{cmd}K"), l.pick("API, 메서드, 테이블 찾기", "Find an API, method or table")),
            (format!("{cmd}1 2 3"), l.pick("소스 / 명령 / 분할 화면", "Source / commands / split")),
        ];
        tips.extend(find(Act::Run).map(|k| (k, l.pick("애플리케이션 실행", "Run the application"))));
        tips.extend(find(Act::Debug).map(|k| (k, l.pick("디버그", "Debug"))));
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .p_6()
            .gap_4()
            .child(icon("route").size(px(36.)).text_color(Tone::Blue.color(cx).opacity(0.7)))
            .child(div().text_center().child(l.pick(
                "목록에서 API나 메서드를 고르면 소스를 보여줍니다",
                "Pick an API or method in the list to see its source",
            )))
            .child(v_flex().gap_2().children(tips.into_iter().map(|(k, text)| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(h_flex().w(px(92.)).flex_none().justify_end().child(key(k, cx)))
                    .child(text)
            })))
            .into_any_element()
    }

    /// 코드와 변경 비교를 오가는 자리
    fn view_switch(&self, c: &Code, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let n = c.marks.lines.borrow().len();
        let on = c.show_diff;
        let tone = |hit: bool, t: Tone| if hit { t.color(cx) } else { muted };
        let bar = TabBar::new("view")
            .segmented()
            .small()
            .selected_index(on as usize)
            .child(tab(small("file-code").text_color(tone(!on, Tone::Blue)), l.pick("코드", "Code")))
            .child(
                tab(small("git-compare").text_color(tone(on || n > 0, Tone::Orange)), l.pick("변경 비교", "Compare"))
                    .disabled(n == 0 && !on)
                    .when(n > 0, |t| t.suffix(div().pr_2().child(look::chip(n.to_string(), Tone::Orange, cx)))),
            )
            .on_click(cx.listener(|t, i: &usize, w, cx| {
                if t.active.is_some_and(|a| t.codes[a].show_diff != (*i == 1)) {
                    t.toggle_diff(&ToggleDiff, w, cx);
                }
            }));
        let tip = if n == 0 {
            l.pick("비교 기준과 같습니다. 바뀐 줄이 없습니다", "Same as the base, nothing changed")
        } else {
            l.pick(
                "이 파일에서 무엇이 바뀌었는지 전과 후를 한 화면에서 봅니다",
                "See what changed in this file, before and after",
            )
        };
        let action = self.key_context();
        div()
            .id("view-switch")
            .flex_none()
            .child(bar)
            .tooltip(move |w, cx| Tooltip::new(tip).action(&ToggleDiff, Some(&action)).build(w, cx))
            .into_any_element()
    }

    pub(super) fn source(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        if let Some(p) = &self.patch {
            let pane = self.patch_pane(p, cx);
            return self.with_debug(pane, cx);
        }
        let banners = self.banners(cx);
        let blame = self.active.and_then(|a| self.blame_line(&self.codes[a], cx));
        let Some(c) = self.active.map(|a| &self.codes[a]) else {
            let empty = v_flex()
                .size_full()
                .children(banners)
                .child(div().flex_1().min_h_0().child(self.source_empty(cx)))
                .into_any_element();
            return self.with_debug(empty, cx);
        };
        let title = self.title.as_ref();
        let removed = c.removed;
        let name = c.path.rsplit('/').next().unwrap_or(&c.path).to_string();
        let (picture, tone) = match title.and_then(|t| look::mark(t.mark)) {
            Some(m) if title.is_some_and(|t| !matches!(t.kind, Kind::File | Kind::Change | Kind::Part)) => m,
            _ => look::file(&name),
        };
        // 저절로 저장하므로 단추 대신 상태만 보인다.
        let saved = match (c.dirty, self.settings.auto_save) {
            _ if c.readonly || removed => None,
            (true, true) => Some((l.pick("저장 대기", "Saving soon"), Tone::Orange)),
            (true, false) => Some((l.pick("저장 안 됨", "Unsaved"), Tone::Orange)),
            (false, _) => Some((l.pick("저장됨", "Saved"), Tone::Gray)),
        };
        let untidy = self.untidy;
        let head = v_flex()
            .px_3()
            .py_2()
            .gap_1()
            .bg(cx.theme().sidebar)
            .border_b_1()
            .border_color(border)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(icon(picture).size(px(15.)).flex_none().text_color(tone.color(cx)))
                    .map(|d| match title {
                        Some(t) => d
                            .when(t.kind == Kind::Entry && !t.lead.is_empty(), |d| d.child(look::verb(t.lead.clone(), cx)))
                            .child(div().min_w_0().truncate().font_semibold().child(t.label.clone()))
                            .children(t.status.map(|s| status_chip(l, s, cx))),
                        None => d.child(div().min_w_0().truncate().font_semibold().child(name.clone())),
                    })
                    .child(div().flex_1())
                    .when(!removed, |d| d.child(self.view_switch(c, cx)))
                    .child(self.more_menu(c, cx)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(div().min_w_0().truncate().child(c.path.clone()))
                    .when(c.charset != beanlens_core::charset::UTF_8, |d| d.child(look::chip(c.charset.name(), Tone::Pink, cx)))
                    .child(div().flex_1())
                    .children(saved.map(|(text, tone)| {
                        h_flex()
                            .flex_none()
                            .gap_1()
                            .items_center()
                            .text_color(tone.color(cx))
                            .child(match tone {
                                Tone::Gray => small("check"),
                                _ => small("circle-dot"),
                            })
                            .child(text)
                    }))
                    .when(self.current_entry(cx).is_some(), |d| {
                        d.child(
                            Button::new("request")
                                .xsmall()
                                .outline()
                                .icon(small("send").text_color(Tone::Blue.color(cx)))
                                .label(self.t("요청 보내기", "Send request").to_string())
                                .tooltip(self.t("이 API로 요청 보내기", "Send a request to this API").to_string())
                                .on_click(cx.listener(|t, _, w, cx| t.open_request(w, cx))),
                        )
                    })
                    .when(!removed && !c.readonly && untidy > 0, |d| {
                        let label = match l {
                            Lang::Ko => format!("서식 {untidy}줄 맞추기"),
                            Lang::En => format!("Format {untidy} lines"),
                        };
                        d.child(
                            Button::new("tidy")
                                .xsmall()
                                .outline()
                                .icon(small("wand-sparkles").text_color(Tone::Violet.color(cx)))
                                .label(label)
                                .tooltip_with_action(
                                    l.pick(
                                        "바뀐 줄 가운데 들여쓰기나 import 순서가 프로젝트와 다른 줄만 맞춥니다. 코드의 뜻은 바뀌지 않습니다",
                                        "Fixes only changed lines whose indentation or import order differs from the project. The code itself stays the same",
                                    )
                                    .to_string(),
                                    &TidyChanged,
                                    Some(&self.key_context()),
                                )
                                .on_click(cx.listener(|t, _, w, cx| t.tidy(false, w, cx))),
                        )
                    })
                    .when(c.dirty && !self.settings.auto_save, |d| {
                        d.child(
                            Button::new("save")
                                .xsmall()
                                .outline()
                                .label(self.t("저장", "Save").to_string())
                                .on_click(cx.listener(|t, _, w, cx| t.save(&Save, w, cx))),
                        )
                    }),
            )
            .children(title.map(|t| {
                v_flex()
                    .text_size(px(12.))
                    .when(t.unsure, |d| d.text_color(cx.theme().warning))
                    .children(t.details.iter().map(|x| div().child(x.clone())))
            }));
        let banner = |text: String, color: Hsla| {
            h_flex()
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .flex_wrap()
                .bg(color.opacity(0.12))
                .text_size(px(12.))
                .child(div().flex_1().min_w(px(200.)).child(text))
        };
        let body = match &c.diff {
            Some(d) if c.show_diff => {
                if d.read(cx).files().is_empty() {
                    let m = self.t("기준과 비교해 바뀐 줄이 없습니다", "No changed lines since the base").to_string();
                    div().p_4().text_color(muted).child(m).into_any_element()
                } else {
                    let from = if self.base == "HEAD" {
                        l.pick("마지막 커밋", "last commit").into()
                    } else {
                        short_id(&self.base)
                    };
                    let part = |sign: &'static str, text: String, tone: Tone| {
                        h_flex().gap_1p5().items_center().child(look::chip(sign, tone, cx)).child(text)
                    };
                    let can_revert = self.model.as_ref().and_then(|m| m.review.as_ref().ok());
                    let can_revert = can_revert.is_some_and(|r| r.base_src.contains_key(&c.path));
                    let bar = h_flex()
                        .px_3()
                        .h(px(30.))
                        .flex_none()
                        .gap_4()
                        .items_center()
                        .border_b_1()
                        .border_color(border)
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(part("−", format!("{} ({from})", l.pick("바뀌기 전", "Before")), Tone::Red))
                        .child(part("+", l.pick("지금 코드", "Now").to_string(), Tone::Green))
                        .child(div().flex_1())
                        .child(self.split_button(cx))
                        .when(can_revert, |d| {
                            let path = c.path.clone();
                            d.child(
                                Button::new("revert")
                                    .xsmall()
                                    .ghost()
                                    .icon(small("undo-2"))
                                    .label(l.pick("이 파일 되돌리기", "Revert this file"))
                                    .on_click(cx.listener(move |t, _, w, cx| t.revert_file(path.clone(), w, cx))),
                            )
                        });
                    v_flex()
                        .size_full()
                        .child(bar)
                        .child(div().flex_1().min_h_0().child(Diff::new(d).header_visible(false).size_full()))
                        .into_any_element()
                }
            }
            _ => {
                let editor = c.editor.clone();
                div()
                    .size_full()
                    .capture_any_mouse_down(cx.listener(move |t, e: &MouseDownEvent, _, cx| {
                        let hit = editor.read(cx).hit_test(e.position);
                        let line = hit.filter(|_| e.button == MouseButton::Left).and_then(|h| match h.area {
                            // 접기 단추는 원래 하던 일을 하게 둔다.
                            InputHitArea::Gutter { column, .. } if column != Some(GutterColumn::FoldIcons) => h.row,
                            _ => None,
                        });
                        if let Some(row) = line {
                            cx.stop_propagation();
                            t.toggle_breakpoint(row as u32 + 1, cx);
                        }
                    }))
                    .child(
                        Editor::new(&c.editor).h(relative(1.)).appearance(false).bordered(false).readonly(c.readonly),
                    )
                    .into_any_element()
            }
        };
        let others: Vec<(usize, String)> = self
            .codes
            .iter()
            .enumerate()
            .filter(|(i, x)| x.dirty && Some(*i) != self.active)
            .map(|(i, x)| (i, x.path.clone()))
            .collect();
        let source = v_flex()
            .size_full()
            .child(head)
            .children(banners)
            .when(removed, |d| {
                d.child(banner(
                    self.t(
                        "지금은 없는 코드입니다. 기준 시점의 내용입니다",
                        "This code no longer exists. Showing the base version",
                    )
                    .into(),
                    cx.theme().danger,
                ))
            })
            .when(c.readonly && !removed, |d| {
                d.child(banner(
                    self.t(
                        "글자가 깨져 있어 보기만 할 수 있습니다. 고치면 원본이 상합니다",
                        "Some characters could not be read, so this file is read-only",
                    )
                    .into(),
                    cx.theme().info,
                ))
            })
            .when(c.conflict, |d| {
                d.child(
                    banner(
                        self.t(
                            "고치는 사이에 다른 곳에서 이 파일이 바뀌었습니다. 저장하지 않았습니다",
                            "This file changed elsewhere while you were editing. Nothing was saved",
                        )
                        .into(),
                        cx.theme().warning,
                    )
                    .child(
                        Button::new("theirs")
                            .xsmall()
                            .outline()
                            .label(self.t("바뀐 내용 불러오기", "Load their version").to_string())
                            .on_click(cx.listener(|t, _, w, cx| t.resolve(false, w, cx))),
                    )
                    .child(
                        Button::new("mine")
                            .xsmall()
                            .outline()
                            .label(self.t("내 내용으로 저장", "Save mine").to_string())
                            .on_click(cx.listener(|t, _, w, cx| t.resolve(true, w, cx))),
                    ),
                )
            })
            .when(!others.is_empty(), |d| {
                d.child(
                    h_flex()
                        .px_3()
                        .py_1()
                        .gap_2()
                        .text_size(px(12.))
                        .child(self.t("저장 안 된 파일", "Unsaved files").to_string())
                        .children(others.into_iter().map(|(i, p)| {
                            let g = Goto { path: p.clone(), line: 1, end_line: 1, removed: false };
                            Button::new(("dirty", i))
                                .xsmall()
                                .ghost()
                                .label(p.rsplit('/').next().unwrap_or(&p).to_string())
                                .on_click(cx.listener(move |t, _, w, cx| {
                                    t.title = None;
                                    t.open_file(&g, w, cx)
                                }))
                        })),
                )
            })
            .child(div().flex_1().min_h_0().child(body))
            .children(blame)
            .into_any_element();
        self.with_debug(source, cx)
    }

    /// 가끔 쓰는 일은 한 곳에 모은다.
    fn more_menu(&self, c: &Code, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (view, l, path) = (cx.entity(), self.lang, c.path.to_string());
        let editable = !c.readonly && !c.removed && debug::source_lang(&c.path).is_some();
        let lines = c.marks.unit.borrow().clone();
        Button::new("more").ghost().xsmall().icon(IconName::Ellipsis).tooltip(l.pick("더 보기", "More")).dropdown_menu(
            move |mut menu, window, cx| {
                if editable {
                    // 메뉴를 열 때만 빌드 파일을 읽는다.
                    let formatter = view.read(cx).root.as_ref().and_then(|r| tidy::project_formatter(r, &path));
                    let on = |whole: bool| {
                        let view = view.clone();
                        move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                            view.update(cx, |t, cx| t.tidy(whole, w, cx))
                        }
                    };
                    menu = menu
                        .label(l.pick("서식 맞추기 (들여쓰기, import 순서)", "Format (indentation, import order)"))
                        .item(
                            PopupMenuItem::new(l.pick("바뀐 줄만", "Changed lines only"))
                                .icon(icon("wand-sparkles"))
                                .on_click(on(false)),
                        )
                        .item(
                            PopupMenuItem::new(l.pick("파일 전체", "Whole file"))
                                .icon(icon("wand-sparkles"))
                                .on_click(on(true)),
                        );
                    if let Some(c) = formatter {
                        let view = view.clone();
                        let name = match l {
                            Lang::Ko => format!("프로젝트의 {} 실행", c.name),
                            Lang::En => format!("Run the project's {}", c.name),
                        };
                        menu =
                            menu.item(PopupMenuItem::new(name).icon(icon("hammer")).on_click(move |_, w, cx| {
                                view.update(cx, |t, cx| t.run_config(c.clone(), false, w, cx))
                            }));
                    }
                    menu = menu.separator();
                }
                let line =
                    view.read(cx).active.map(|a| view.read(cx).codes[a].editor.read(cx).cursor_position().line + 1);
                menu = menu::git_items(&view, menu, &path, lines.clone(), window, cx).separator();
                menu::file_items(&view, menu, &path, line, cx)
            },
        )
    }

    /// 멈추기 전에는 디버깅 줄만 소스 아래에 붙인다. 멈추면 그 줄은 디버그 패널로 간다.
    fn with_debug(&self, source: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let bar = if self.stopped() { None } else { self.debug_bar(cx) };
        let Some(bar) = bar else { return source };
        v_flex().size_full().child(div().flex_1().min_h_0().child(source)).child(bar).into_any_element()
    }

    // ── 명령 ────────────────────────────────────────────────

    /// 탭에 붙는 짧은 상태
    fn short_state(&self, s: &JobState) -> &'static str {
        let l = self.lang;
        match s {
            JobState::Waiting(_) => l.pick("대기", "waiting"),
            JobState::Running => l.pick("실행 중", "running"),
            JobState::Ending(_) => l.pick("정리 중", "stopping"),
            JobState::Done(End::Success) => l.pick("끝남", "done"),
            JobState::Done(End::Stopped) => l.pick("멈춤", "stopped"),
            JobState::Done(_) => l.pick("실패", "failed"),
        }
    }

    fn job_state(&self, s: &JobState) -> String {
        match s {
            JobState::Waiting(WaitReason::Slot) => self.t("차례 대기", "waiting for a slot").into(),
            JobState::Waiting(WaitReason::Memory) => self.t("메모리 대기", "waiting for memory").into(),
            JobState::Running => self.t("실행 중", "running").into(),
            JobState::Ending(_) => self.t("정리 중", "cleaning up").into(),
            JobState::Done(End::Success) => self.t("끝남", "done").into(),
            JobState::Done(End::Failed(c)) => format!("{} ({c})", self.t("실패", "failed")),
            JobState::Done(End::Stopped) => self.t("멈춤", "stopped").into(),
            JobState::Done(End::MemoryLimit) => self.t("메모리 상한을 넘어 끝냄", "ended: memory limit").into(),
            JobState::Done(End::TimeLimit) => self.t("시간 상한을 넘어 끝냄", "ended: time limit").into(),
            JobState::Done(End::CouldNotStart(e)) => format!("{}: {e}", self.t("시작하지 못함", "could not start")),
        }
    }

    /// 작업의 종류를 알려 주는 그림
    fn job_icon(&self, j: &JobInfo) -> (&'static str, Tone) {
        match self.launched.get(&j.id) {
            Some((_, true)) => ("debug", Tone::Orange),
            Some((_, false)) => ("play", Tone::Green),
            None if j.kind == JobKind::Agent => ("bot", Tone::Violet),
            None => ("terminal", Tone::Gray),
        }
    }

    /// 실패한 실행의 까닭과, 바로 할 수 있는 일
    fn why_banner(&self, j: &JobInfo, cx: &mut Context<Self>) -> Option<AnyElement> {
        let failed = matches!(j.state, JobState::Done(End::Failed(_) | End::CouldNotStart(_)));
        if !failed || !self.launched.contains_key(&j.id) {
            return None;
        }
        let (l, id) = (self.lang, j.id);
        let found = self.why.get(&id).cloned().flatten();
        let text = found
            .as_ref()
            .map(|w| w.text.clone())
            .unwrap_or_else(|| l.pick("까닭은 아래 출력을 확인하세요", "See the output below for the reason").into());
        let at = found.as_ref().and_then(|w| w.at.clone());
        let jdk = found.as_ref().is_some_and(|w| w.jdk);
        let view = cx.entity();
        Some(
            v_flex()
                .m_2()
                .p_3()
                .gap_2()
                .rounded(px(6.))
                .bg(Tone::Red.soft(cx))
                .text_size(px(12.5))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(icon("triangle-alert").size(px(14.)).flex_none().text_color(Tone::Red.color(cx)))
                        .child(
                            div().font_semibold().child(l.pick("실행하지 못했습니다", "The run failed").to_string()),
                        ),
                )
                .child(div().child(text))
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .when_some(at, |d, (path, line)| {
                            d.child(
                                Button::new("go-error")
                                    .xsmall()
                                    .primary()
                                    .icon(small("file-code"))
                                    .label(l.pick("오류 난 줄 보기", "Go to the error"))
                                    .on_click(cx.listener(move |t, _, w, cx| {
                                        let g = Goto { path: path.clone(), line, end_line: line, removed: false };
                                        t.title = None;
                                        if t.settings.layout == Layout::Command {
                                            t.set_layout(Layout::Split, w, cx);
                                        }
                                        t.open_file(&g, w, cx);
                                    })),
                            )
                        })
                        .when(jdk, |d| {
                            d.child(
                                Button::new("pick-jdk")
                                    .xsmall()
                                    .primary()
                                    .icon(small("coffee"))
                                    .label(l.pick("다른 JDK로 실행", "Run with another JDK"))
                                    .dropdown_caret(true)
                                    .dropdown_menu(move |menu, _, cx| debug_view::jdk_items(&view, menu, Some(id), cx)),
                            )
                        })
                        .child(
                            Button::new("again")
                                .xsmall()
                                .outline()
                                .icon(small("rotate-cw"))
                                .label(l.pick("다시 실행", "Run again"))
                                .on_click(cx.listener(move |t, _, w, cx| t.run_again(id, w, cx))),
                        ),
                )
                .into_any_element(),
        )
    }

    /// 아직 띄운 것이 없을 때: 이 자리에서 할 수 있는 세 가지
    fn commands_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let t = cx.theme();
        let (muted, border, back) = (t.muted_foreground, t.border, t.background);
        let card = |picture: &str, tone: Tone, name: &'static str, text: &'static str, cx: &App| {
            v_flex()
                .p_3()
                .gap_1p5()
                .rounded(px(6.))
                .border_1()
                .border_color(border)
                .bg(back)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(icon(picture).size(px(15.)).flex_none().text_color(tone.color(cx)))
                        .child(div().font_semibold().child(name)),
                )
                .child(div().text_size(px(12.)).text_color(muted).child(text))
        };
        let run = card(
            "play",
            Tone::Green,
            l.pick("애플리케이션 실행", "Run the application"),
            l.pick(
                "Gradle이나 Maven으로 빌드해 실행하고 로그를 여기에 보여줍니다. 디버그는 중단점에서 멈춥니다",
                "Builds with Gradle or Maven, runs it, and shows the log here. Debug stops at breakpoints",
            ),
            cx,
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("empty-run")
                        .xsmall()
                        .outline()
                        .icon(small("play").text_color(Tone::Green.color(cx)))
                        .label(l.pick("실행", "Run"))
                        .on_click(cx.listener(|t, _, w, cx| t.run_selected(false, w, cx))),
                )
                .child(
                    Button::new("empty-debug")
                        .xsmall()
                        .outline()
                        .icon(small("debug").text_color(Tone::Orange.color(cx)))
                        .label(l.pick("디버그", "Debug"))
                        .on_click(cx.listener(|t, _, w, cx| t.run_selected(true, w, cx))),
                ),
        );
        let agent = card(
            "bot",
            Tone::Violet,
            l.pick("에이전트 실행", "Run an agent"),
            l.pick(
                "아래 칸에 claude 같은 명령을 적습니다. 동시에 돌릴 수를 넘으면 차례를 기다립니다",
                "Type a command such as claude below. Agents beyond the limit wait their turn",
            ),
            cx,
        );
        let term = card(
            "terminal",
            Tone::Gray,
            l.pick("터미널", "Terminal"),
            l.pick("프로젝트 폴더에서 셸을 엽니다", "Opens a shell in the project folder"),
            cx,
        )
        .child(
            h_flex().child(
                Button::new("empty-terminal")
                    .xsmall()
                    .outline()
                    .icon(small("terminal"))
                    .label(l.pick("터미널 열기", "Open terminal"))
                    .on_click(cx.listener(|t, _, w, cx| t.start_job(String::new(), JobKind::Command, w, cx))),
            ),
        );
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .p_4()
            .child(if self.is_wide(Pane::Commands) {
                // 위나 아래에 두면 높이가 모자란다. 옆으로 늘어놓는다.
                let one = |c: Div| c.flex_1().min_w_0();
                h_flex()
                    .w_full()
                    .max_w(px(1100.))
                    .gap_3()
                    .items_stretch()
                    .child(one(run))
                    .child(one(agent))
                    .child(one(term))
            } else {
                v_flex().w_full().max_w(px(440.)).gap_3().child(run).child(agent).child(term)
            })
            .into_any_element()
    }

    pub(super) fn commands(&self, cx: &mut Context<Self>) -> AnyElement {
        let (request_tab, request_pane) = (self.request_tab(cx), self.request_pane(cx));
        let current = self.job.and_then(|id| self.jobs.iter().find(|j| j.id == id)).cloned();
        let failed = current.as_ref().and_then(|j| self.why_banner(j, cx));
        let nothing = current.is_none().then(|| self.commands_empty(cx));
        let banners = if self.settings.layout == Layout::Command { self.banners(cx) } else { vec![] };
        let wide = self.is_wide(Pane::Commands);
        let grip = self.grip(Pane::Commands, cx);
        let t = cx.theme();
        let (muted, border, back) = (t.muted_foreground, t.border, t.background);
        let l = self.lang;
        let n = self.settings.max_agents;
        let tabs = self
            .jobs
            .iter()
            .map(|j| {
                let id = j.id;
                let on = self.job == Some(id) && !self.request.as_ref().is_some_and(|r| r.shown);
                let done = matches!(j.state, JobState::Done(_));
                let (picture, tone) = self.job_icon(j);
                let (state, live) = match &j.state {
                    JobState::Running => (Tone::Green, true),
                    JobState::Waiting(_) | JobState::Ending(_) => (Tone::Orange, true),
                    JobState::Done(End::Success | End::Stopped) => (Tone::Gray, false),
                    JobState::Done(_) => (Tone::Red, true),
                };
                h_flex()
                    .id(("job", id as usize))
                    .px_2()
                    .h(px(28.))
                    .gap_1p5()
                    .items_center()
                    .flex_none()
                    .max_w(px(240.))
                    .rounded(t.radius)
                    .when(on, |d| d.bg(t.list_active))
                    .hover(|d| d.bg(t.list_hover))
                    .cursor_pointer()
                    .on_click(cx.listener(move |t, _, w, cx| t.show_job(id, w, cx)))
                    .child(small(picture).text_color(if done { muted } else { tone.color(cx) }))
                    .child(div().truncate().child(j.title.clone()))
                    .when(live, |d| d.child(look::chip(self.short_state(&j.state), state, cx)))
                    .child(
                        Button::new(("close", id as usize))
                            .ghost()
                            .xsmall()
                            .icon(if done {
                                gpui_kit::component::Icon::new(IconName::Close)
                            } else {
                                small("square").text_color(Tone::Red.color(cx))
                            })
                            .tooltip(
                                if done {
                                    self.t("목록에서 지우기", "Remove")
                                } else {
                                    self.t("멈추기", "Stop")
                                }
                                .to_string(),
                            )
                            .on_click(cx.listener(move |t, _, w, cx| {
                                cx.stop_propagation();
                                t.close_job(id, w, cx)
                            })),
                    )
            })
            .collect::<Vec<_>>();
        let agent = self.kind == JobKind::Agent;
        let info = current.as_ref().map(|j| {
            let mut v = vec![self.job_state(&j.state)];
            if j.processes > 0 {
                v.push(format!("{} {}", self.t("메모리", "memory"), mb(j.memory)));
                v.push(format!("{} {}", self.t("프로세스", "processes"), j.processes));
            }
            if !matches!(j.state, JobState::Waiting(_)) {
                v.push(clock(j.elapsed));
            }
            v.join("   ")
        });
        let term = self.job.and_then(|id| self.terms.get(&id)).filter(|_| {
            !current
                .as_ref()
                .is_some_and(|j| matches!(j.state, JobState::Waiting(_) | JobState::Done(End::CouldNotStart(_))))
        });
        let mut panel = v_flex().size_full().bg(t.sidebar);
        panel = panel.child(
            h_flex()
                .px_2()
                .py_1p5()
                .gap_1()
                .items_center()
                .border_b_1()
                .border_color(border)
                .child(grip)
                .child(
                    h_flex()
                        .id("jobs")
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .overflow_x_scroll()
                        .track_scroll(&self.job_tabs)
                        .when(self.jobs.is_empty() && request_tab.is_none(), |d| {
                            d.child(
                                div()
                                    .px_1()
                                    .h(px(28.))
                                    .flex()
                                    .items_center()
                                    .font_semibold()
                                    .child(l.pick("실행과 에이전트", "Runs and agents")),
                            )
                        })
                        .children(tabs)
                        .children(request_tab),
                )
                .child(
                    Button::new("terminal")
                        .ghost()
                        .small()
                        .icon(small("terminal"))
                        .label(self.t("새 터미널", "New terminal").to_string())
                        .tooltip_with_action(
                            self.t("프로젝트 폴더에서 셸 열기", "Open a shell in the project folder").to_string(),
                            &NewTerminal,
                            Some("Workspace"),
                        )
                        .on_click(cx.listener(|t, _, w, cx| t.start_job(String::new(), JobKind::Command, w, cx))),
                ),
        );
        // 소스를 숨기면 안내를 볼 곳이 여기뿐이다.
        panel = panel.children(banners);
        if let Some(pane) = request_pane {
            return panel.child(div().flex_1().min_h_0().bg(back).child(pane)).into_any_element();
        }
        if let Some(i) = info {
            panel = panel.child(div().px_3().py_1().text_size(px(12.)).text_color(muted).child(i));
        }
        panel = panel.children(failed);
        panel = panel.child(div().flex_1().min_h_0().map(|d| {
            match (term, nothing) {
                (Some(term), _) => d.bg(t.background).child(term.clone()),
                (None, Some(cards)) => d.child(cards),
                (None, None) => d
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .text_color(muted)
                    .child(current.as_ref().map(|j| self.job_state(&j.state)).unwrap_or_default()),
            }
        }));
        let kinds =
            [(self.t("에이전트", "Agent"), "bot", Tone::Violet), (self.t("명령", "Command"), "terminal", Tone::Blue)];
        let entry = if wide { h_flex().gap_4().items_center() } else { v_flex().gap_1p5() };
        let entry = entry
            .p_2()
            .border_t_1()
            .border_color(border)
            .child(
                h_flex()
                    .when(wide, |d| d.flex_1().min_w_0())
                    .gap_2()
                    .items_center()
                    .child(
                        TabBar::new("kind")
                            .segmented()
                            .small()
                            .selected_index(if agent { 0 } else { 1 })
                            .children(kinds.iter().enumerate().map(|(i, (n, p, tone))| {
                                let color = if (i == 0) == agent { tone.color(cx) } else { muted };
                                tab(small(p).text_color(color), n.to_string())
                            }))
                            .on_click(cx.listener(|t, i: &usize, w, cx| {
                                t.kind = [JobKind::Agent, JobKind::Command][*i];
                                t.placeholders(w, cx);
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1().min_w_0().child(Input::new(&self.command).small()))
                    .child(
                        Button::new("run")
                            .primary()
                            .small()
                            .icon(small("arrow-right"))
                            .label(self.t("시작", "Start").to_string())
                            .on_click(cx.listener(|t, _, w, cx| t.run_command(w, cx))),
                    ),
            )
            .child(h_flex().h(px(20.)).gap_1().items_center().text_size(px(12.)).text_color(muted).map(|d| {
                if !agent {
                    return d.child(
                        div().truncate().child(
                            self.t(
                                "프로젝트 폴더에서 바로 실행합니다. 수 제한을 받지 않습니다",
                                "Runs right away in the project folder, outside the agent limit",
                            )
                            .to_string(),
                        ),
                    );
                }
                d.child(self.t("동시에 실행할 에이전트", "Agents at once").to_string())
                    .child(
                        Button::new("fewer")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Minus)
                            .disabled(n <= 1)
                            .on_click(cx.listener(move |t, _, _, cx| t.set_agents(n - 1, cx))),
                    )
                    .child(
                        div()
                            .min_w(px(16.))
                            .text_center()
                            .font_semibold()
                            .text_color(t.foreground)
                            .child(n.to_string()),
                    )
                    .child(
                        Button::new("more-agents")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Plus)
                            .disabled(n >= 32)
                            .on_click(cx.listener(move |t, _, _, cx| t.set_agents(n + 1, cx))),
                    )
                    .when(n > 1, |d| {
                        d.child(
                            div().flex_1().min_w_0().truncate().text_color(Tone::Orange.color(cx)).child(
                                self.t(
                                    "같은 파일을 함께 고치면 서로 덮어쓸 수 있습니다",
                                    "Agents editing the same file can overwrite each other",
                                )
                                .to_string(),
                            ),
                        )
                    })
            }));
        panel.child(entry).into_any_element()
    }

    // ── 아래쪽 줄 ───────────────────────────────────────────

    fn bottom(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let java = self.java_status(cx);
        let t = cx.theme();
        let part = |picture: &str, tone: Tone, text: String| {
            h_flex().gap_1().items_center().child(small(picture).text_color(tone.color(cx))).child(text)
        };
        let left = h_flex().gap_4().map(|d| match &self.model {
            _ if self.loading => d.child(part("rotate-cw", Tone::Gray, self.t("읽는 중", "Reading").into())),
            Some(m) => {
                let api = m.index.entries.iter().filter(|e| e.kind == beanlens_core::index::EntryKind::Http).count();
                d.children(m.project.boot_version().map(|b| part("power", Tone::Green, format!("Spring Boot {b}"))))
                    .child(part("globe", Tone::Blue, format!("API {api}")))
                    .child(part("code", Tone::Teal, format!("{} {}", self.t("쿼리", "queries"), m.index.queries.len())))
                    .child(format!("{} {:.2}{}", self.t("읽는 데", "read in"), m.took.as_secs_f32(), self.t("초", "s")))
            }
            None => d,
        });
        let agents = self
            .jobs
            .iter()
            .filter(|j| j.kind == JobKind::Agent && !matches!(j.state, JobState::Done(_) | JobState::Waiting(_)))
            .count();
        let waiting = self.jobs.iter().filter(|j| matches!(j.state, JobState::Waiting(_))).count();
        let right = (self.running() + waiting > 0).then(|| {
            let mut v = vec![format!("{} {agents}/{}", self.t("에이전트", "agents"), self.settings.max_agents)];
            if waiting > 0 {
                v.push(format!("{} {waiting}", self.t("대기", "waiting")));
            }
            v.push(format!("{} {}", self.t("작업 메모리", "job memory"), mb(self.sup.total_memory())));
            v.join("   ")
        });
        h_flex()
            .h(px(26.))
            .px_3()
            .flex_none()
            .border_t_1()
            .border_color(t.border)
            .bg(t.sidebar)
            .text_size(px(12.))
            .text_color(t.muted_foreground)
            .gap_4()
            .child(left)
            .children(java)
            .child(div().flex_1())
            .children(right)
    }

    /// 실행할 때 쓸 자바. 눌러서 바꾼다.
    fn java_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let j = self.java.as_ref()?;
        let l = self.lang;
        let (tone, label, tip) = match &j.choice {
            Ok(c) => {
                let v = c.jdk.as_ref().map(|j| j.version.clone()).unwrap_or_else(|| "?".into());
                let at = c.jdk.as_ref().map(|j| j.home.display().to_string()).unwrap_or_default();
                let why = jdk::reason(l, c);
                match &c.warning {
                    Some(n) => {
                        let label = match l {
                            Lang::Ko => format!("JDK {}이 필요한데 {v}만 찾음", n.least()),
                            Lang::En => format!("Needs JDK {}, found {v}", n.least()),
                        };
                        (Tone::Red, label, at)
                    }
                    None => (Tone::Orange, format!("JDK {v}   {why}"), at),
                }
            }
            Err(e) => {
                let label = match l {
                    Lang::Ko => format!("JDK {} 이상을 찾지 못함", j.need.least()),
                    Lang::En => format!("JDK {} or later not found", j.need.least()),
                };
                (Tone::Red, label, beanlens_core::run::error(l, e))
            }
        };
        let view = cx.entity();
        Some(
            Button::new("java")
                .ghost()
                .xsmall()
                .max_w(px(420.))
                .icon(small("coffee").text_color(tone.color(cx)))
                .label(label)
                .when(tone == Tone::Red, |b| b.text_color(tone.color(cx)))
                .tooltip(format!(
                    "{}\n{tip}",
                    l.pick("실행할 때 쓸 자바. 눌러서 바꿉니다", "Java used to run. Click to change")
                ))
                .dropdown_menu(move |menu, _, cx| debug_view::jdk_items(&view, menu, None, cx))
                .into_any_element(),
        )
    }
}

/// 한 줄. 왼쪽의 세로선이 API에서 테이블까지 이어지는 흐름을 보여준다.
fn render_row(l: Lang, ix: usize, depth: usize, folder: bool, open: bool, row: Option<Row>, cx: &App) -> ListItem {
    let t = cx.theme();
    let item = ListItem::new(ix).h(ROW).py_0().px_1().text_size(px(13.));
    let Some(r) = row else { return item };
    let muted = t.muted_foreground;
    if r.kind == Kind::Section {
        let (picture, tone) = look::mark(r.mark).unwrap_or(("box", Tone::Gray));
        return item.child(
            h_flex()
                .w_full()
                .h(px(22.))
                .px_1()
                .gap_1p5()
                .items_center()
                .rounded(px(4.))
                .bg(tone.soft(cx))
                .child(chevron(folder, open, cx))
                .child(icon(picture).size(px(13.)).flex_none().text_color(tone.color(cx)))
                .child(div().font_semibold().text_size(px(12.5)).child(r.label))
                .child(div().flex_1())
                .child(div().text_color(tone.color(cx)).text_size(px(11.)).font_semibold().child(r.note)),
        );
    }
    if r.kind == Kind::Commit {
        return item.child(commit_row(l, folder, open, r, cx));
    }
    let in_flow = matches!(r.kind, Kind::Method | Kind::Query);
    let line = muted.opacity(0.35);
    // 바뀐 줄은 왼쪽 끝에 색 선을 긋는다. 접힌 곳을 훑을 때도 눈에 띈다.
    let edge = r.status.filter(|s| *s != Status::Affected).map(|s| look::status_tone(s).color(cx));
    let edge = div().w(px(3.)).h(px(16.)).flex_none().rounded_full().when_some(edge, |d, c| d.bg(c));
    // 흐름 안에서는 깊이마다 세로선을 긋고, 밖에서는 자리만 비운다.
    let rails = r.level.saturating_sub(1);
    // 파일 탭에서는 상위 폴더마다 그 폴더의 색으로 선을 이어, 어디까지가 한 폴더인지 보인다.
    let on_disk = matches!((r.kind, r.mark), (Kind::Dir, Mark::Folder) | (Kind::File, Mark::File) | (Kind::Part, _));
    // 파일 안의 바뀐 곳은 파일보다 한 칸 더 들어간다. 파일은 폴더가 아니므로 선을 긋지 않는다.
    let inside = r.kind == Kind::Part;
    let trunk = (0..if on_disk { r.level - inside as usize } else { 0 }).map(|d| {
        let c = look::depth(d).color(cx).opacity(0.45);
        h_flex().w(px(14.)).h(ROW).flex_none().pl(px(11.)).child(div().w(px(1.5)).h(ROW).flex_none().bg(c))
    });
    let blank = if on_disk { 14. * inside as usize as f32 } else { 14. * depth as f32 };
    let blank = div().flex_none().w(px(blank));
    let guides = (0..if on_disk { 0 } else { rails })
        .map(|_| h_flex().w(px(14.)).h(ROW).flex_none().pl(px(6.)).child(div().w(px(1.)).h(ROW).flex_none().bg(line)));
    let (picture, tone) = match r.mark {
        Mark::File => look::file(&r.label),
        Mark::Folder => (if open { "folder-open" } else { "folder" }, look::depth(r.level)),
        m => look::mark(m).unwrap_or(("box", Tone::Gray)),
    };
    let strong = matches!(r.status, Some(Status::Added | Status::Changed | Status::Removed));
    let is_http = r.kind == Kind::Entry && !r.lead.is_empty();
    // API는 GET·POST 표가 그림을 대신한다.
    let picture = (!is_http).then(|| icon(picture).size(px(14.)).flex_none().text_color(tone.color(cx)));
    let lead = (!r.lead.is_empty()).then(|| {
        if is_http {
            look::verb(r.lead.clone(), cx).into_any_element()
        } else {
            div().flex_none().text_size(px(11.)).text_color(muted).child(r.lead.clone()).into_any_element()
        }
    });
    item.child(
        h_flex()
            .w_full()
            .h_full()
            .gap_1p5()
            .items_center()
            .child(h_flex().flex_none().child(edge).children(trunk).child(blank).children(guides))
            .when(!in_flow || folder, |d| d.child(chevron(folder, open, cx)))
            .children(picture)
            .children(lead)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(strong, |d| d.font_semibold())
                    .when(r.mark == Mark::Folder, |d| d.font_medium().text_color(tone.color(cx)))
                    .when(r.status == Some(Status::Removed), |d| d.line_through().text_color(muted))
                    .child(r.label),
            )
            .when(r.unsure, |d| d.child(look::chip("?", Tone::Orange, cx)))
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(muted).child(r.note))
            .children(r.status.map(|s| status_chip(l, s, cx))),
    )
}

/// 내 브랜치, 원격 브랜치, 태그를 색으로 나눈다.
pub(super) fn ref_chip(r: &git::history::Ref, cx: &App) -> Div {
    use git::history::Ref;
    let tone = match r {
        Ref::Local(_) => Tone::Green,
        Ref::Remote(_) => Tone::Gray,
        Ref::Tag(_) => Tone::Violet,
    };
    look::chip(r.name().to_string(), tone, cx)
}

/// 히스토리의 커밋 한 줄: 브랜치 표, 제목, 만든 사람과 때
fn commit_row(l: Lang, folder: bool, open: bool, r: Row, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let (picture, mut tone) = look::mark(r.mark).unwrap_or(("git-commit-horizontal", Tone::Blue));
    if r.unpushed {
        tone = Tone::Orange;
    }
    let plain = matches!(r.mark, Mark::Work | Mark::More);
    h_flex()
        .w_full()
        .h_full()
        .gap_1p5()
        .items_center()
        .child(chevron(folder, open, cx))
        .child(icon(picture).size(px(14.)).flex_none().text_color(tone.color(cx)))
        .children(r.refs.iter().take(2).map(|n| ref_chip(n, cx).max_w(px(110.)).truncate()))
        .child(div().flex_1().min_w_0().truncate().when(plain, |d| d.text_color(tone.color(cx))).child(r.label))
        .when(r.unpushed, |d| d.child(look::chip(l.pick("안 올림", "local"), Tone::Orange, cx)))
        .child(div().flex_none().max_w(px(150.)).truncate().text_size(px(11.5)).text_color(muted).child(r.note))
}

fn chevron(folder: bool, open: bool, cx: &App) -> impl IntoElement + use<> {
    let i = if open { IconName::ChevronDown } else { IconName::ChevronRight };
    div().w(px(12.)).flex_none().when(folder, |d| {
        d.child(gpui_kit::component::Icon::new(i).size(px(12.)).text_color(cx.theme().muted_foreground))
    })
}
