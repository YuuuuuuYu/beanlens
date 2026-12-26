//! 주 화면 그리기.

use super::*;
use gpui_kit::component::input::{GutterColumn, InputHitArea};

const NAV: Pixels = px(420.);
const ROW: Pixels = px(26.);

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = self.settings.layout;
        let body = if self.root.is_none() {
            self.welcome(cx).into_any_element()
        } else {
            let mut g = h_resizable(match layout {
                Layout::Source => "body-source",
                Layout::Command => "body-command",
                Layout::Split => "body-split",
            });
            if layout != Layout::Command {
                g = g.child(resizable_panel().size(NAV).size_range(px(240.)..px(760.)).child(self.nav(window, cx)));
                g = g.child(resizable_panel().size_range(px(240.)..Pixels::MAX).child(self.source(cx)));
            }
            if layout != Layout::Source {
                g = g.child(resizable_panel().size_range(px(280.)..Pixels::MAX).child(self.commands(cx)));
            }
            g.into_any_element()
        };
        v_flex()
            .key_context(self.key_context().as_str())
            .track_focus(&self.focus)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(13.))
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
            .child(div().flex_1().min_h_0().child(body))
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

impl Workspace {
    fn status_color(&self, s: Status, cx: &App) -> Hsla {
        let t = cx.theme();
        match s {
            Status::Added => t.success,
            Status::Removed => t.danger,
            Status::Changed => t.warning,
            Status::Affected => t.info,
        }
    }

    // ── 위쪽 줄 ─────────────────────────────────────────────

    fn top(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.lang;
        let muted = cx.theme().muted_foreground;
        let name = self.root.as_ref().map(|r| name_of(r)).unwrap_or_else(|| "beanlens".into());
        let branch = self.model.as_ref().and_then(|m| m.branch.clone());
        let layouts = [
            (Layout::Source, l.pick("소스", "Source")),
            (Layout::Command, l.pick("명령", "Commands")),
            (Layout::Split, l.pick("분할", "Split")),
        ];
        let at = layouts.iter().position(|(x, _)| *x == self.settings.layout).unwrap_or(2);
        let view = cx.entity();
        TitleBar::new().child(
            h_flex()
                .w_full()
                .pr_2()
                .gap_3()
                .items_center()
                .child(Button::new("project").ghost().small().label(name).icon(IconName::ChevronDown).dropdown_menu({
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
                }))
                .when_some(branch, |d, b| d.child(div().text_color(muted).text_size(px(12.)).child(b)))
                .when(self.root.is_some(), |d| d.child(self.base_picker(cx)))
                .child(div().flex_1())
                .children(self.run_bar(cx))
                .when(self.root.is_some(), |d| {
                    d.child(
                        TabBar::new("layout")
                            .segmented()
                            .small()
                            .selected_index(at)
                            .children(layouts.iter().map(|(_, n)| Tab::new().label(*n)))
                            .on_click(cx.listener(move |t, i: &usize, w, cx| {
                                let l = [Layout::Source, Layout::Command, Layout::Split][*i];
                                t.set_layout(l, w, cx);
                            })),
                    )
                })
                .child(self.settings_menu(cx)),
        )
    }

    fn base_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let last = self.t("마지막 커밋", "last commit").to_string();
        let now = if self.base == "HEAD" { last.clone() } else { self.base.clone() };
        let label = format!("{}: {now}", self.t("비교 기준", "Compare with"));
        Button::new("base").outline().xsmall().label(label).icon(IconName::ChevronDown).dropdown_menu(
            move |menu, _, cx| {
                let this = view.read(cx);
                let branches = this.model.as_ref().map(|m| m.branches.clone()).unwrap_or_default();
                let base = this.base.clone();
                let mut menu = menu.max_h(px(420.)).scrollable(true);
                for (rev, name) in std::iter::once(("HEAD".to_string(), last.clone()))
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
            },
        )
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
                    (item.clone(), item.clone(), item.clone(), item.clone(), item);
                let (look, mb, min, api) = (s.look, s.memory_budget_mb, s.agent_minutes, s.api_call);
                let (imported, view) = (s.imported.map(|i| i.name), view.clone());
                menu.submenu(l.pick("화면", "Appearance"), window, cx, move |m, _, _| {
                    m.item(looks(l.pick("시스템에 맞춤", "Match system"), look == Look::System, |s| {
                        s.look = Look::System
                    }))
                    .item(looks(l.pick("밝게", "Light"), look == Look::Light, |s| s.look = Look::Light))
                    .item(looks(l.pick("어둡게", "Dark"), look == Look::Dark, |s| s.look = Look::Dark))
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
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .child(self.t("Spring 프로젝트 폴더를 열어 주세요.", "Open a Spring project folder.").to_string())
            .child(
                Button::new("open")
                    .primary()
                    .label(self.t("폴더 열기", "Open folder").to_string())
                    .on_click(cx.listener(|t, _, w, cx| t.pick_folder(&OpenFolder, w, cx))),
            )
            .child(v_flex().gap_1().items_center().children(recent.into_iter().enumerate().map(|(i, p)| {
                let label = p.display().to_string();
                Button::new(("recent", i))
                    .ghost()
                    .small()
                    .label(label)
                    .on_click(cx.listener(move |t, _, w, cx| t.open_root(p.clone(), w, cx)))
            })))
    }

    // ── 목록 ────────────────────────────────────────────────

    fn nav(&self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.lang;
        let tabs = [
            (NavTab::Changes, l.pick("변경", "Changes")),
            (NavTab::Structure, l.pick("구조", "Structure")),
            (NavTab::Files, l.pick("파일", "Files")),
        ];
        let at = tabs.iter().position(|(t, _)| *t == self.tab).unwrap_or(0);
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
        } else {
            self.t("Spring 진입점을 찾지 못했습니다", "No Spring entry points found").into()
        };
        let rows = self.rows.clone();
        let list = tree(&self.tree, move |ix, entry, _, _, cx| {
            let row = rows.borrow().get(&entry.item().id).cloned();
            render_row(ix, entry.depth(), entry.is_folder(), entry.is_expanded(), row, cx)
        });
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(
                h_flex().px_2().pt_2().child(
                    TabBar::new("nav")
                        .segmented()
                        .small()
                        .w_full()
                        .selected_index(at)
                        .children(tabs.iter().map(|(_, n)| Tab::new().label(*n).flex_1()))
                        .on_click(cx.listener(|t, i: &usize, _, cx| {
                            t.set_tab([NavTab::Changes, NavTab::Structure, NavTab::Files][*i], cx)
                        })),
                ),
            )
            .child(div().px_2().py_2().child(Input::new(&self.filter).small().cleanable(true)))
            .child(div().flex_1().min_h_0().px_1().map(|d| {
                if empty {
                    d.child(div().p_3().text_color(cx.theme().muted_foreground).child(message))
                } else {
                    d.child(list)
                }
            }))
    }

    // ── 소스 ────────────────────────────────────────────────

    fn source(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let Some(c) = self.active.map(|a| &self.codes[a]) else {
            let m = self.notice.clone().or_else(|| self.hint.clone()).unwrap_or_else(|| {
                self.t("왼쪽에서 API나 메서드를 고르면 소스를 보여줍니다", "Pick an API or method on the left").into()
            });
            let empty = v_flex().size_full().items_center().justify_center().p_6().text_color(muted).child(m);
            return self.with_debug(empty.into_any_element(), cx);
        };
        let title = self.title.as_ref();
        let removed = c.removed;
        let head = v_flex()
            .px_3()
            .py_2()
            .gap_1()
            .border_b_1()
            .border_color(border)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .when_some(title.and_then(|t| t.status), |d, s| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(self.status_color(s, cx))
                                .child(text::status(self.lang, s)),
                        )
                    })
                    .when_some(title, |d, t| {
                        let lead = if t.kind == Kind::Entry { t.lead.clone() } else { SharedString::default() };
                        d.child(div().flex_1().min_w_0().truncate().font_semibold().child(if lead.is_empty() {
                            t.label.clone()
                        } else {
                            format!("{lead} {}", t.label).into()
                        }))
                    })
                    .when(title.is_none(), |d| {
                        let name = c.path.rsplit('/').next().unwrap_or(&c.path).to_string();
                        d.child(div().flex_1().min_w_0().truncate().font_semibold().child(name))
                    })
                    .when(self.current_entry(cx).is_some(), |d| {
                        d.child(
                            Button::new("request")
                                .xsmall()
                                .outline()
                                .label(self.t("호출", "Call").to_string())
                                .tooltip(self.t("이 API로 요청 보내기", "Send a request to this API").to_string())
                                .on_click(cx.listener(|t, _, w, cx| t.open_request(w, cx))),
                        )
                    })
                    .when(!removed, |d| {
                        d.child(
                            Button::new("diff")
                                .xsmall()
                                .outline()
                                .label(self.t("차이", "Diff").to_string())
                                .selected(c.show_diff)
                                .on_click(cx.listener(|t, _, w, cx| t.toggle_diff(&ToggleDiff, w, cx))),
                        )
                    })
                    .when(!removed && !c.readonly, |d| {
                        d.child(self.tidy_menu(&c.path, cx)).child(
                            Button::new("save")
                                .xsmall()
                                .outline()
                                .label(self.t("저장", "Save").to_string())
                                .disabled(!c.dirty)
                                .on_click(cx.listener(|t, _, w, cx| t.save(&Save, w, cx))),
                        )
                    }),
            )
            .child(div().truncate().text_size(px(12.)).text_color(muted).child(if c.dirty {
                format!("{} ({})", c.path, self.t("저장 안 됨", "unsaved"))
            } else {
                c.path.clone()
            }))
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
                    Diff::new(d).header_visible(false).size_full().into_any_element()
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
            .when_some(self.notice.clone(), |d, n| d.child(banner(n, cx.theme().danger)))
            .when_some(self.hint.clone(), |d, n| d.child(banner(n, cx.theme().info)))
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
                    self.t("UTF-8이 아닌 파일이라 보기만 할 수 있습니다", "This file is not UTF-8, so it is read-only")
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
            .into_any_element();
        self.with_debug(source, cx)
    }

    fn tidy_menu(&self, path: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (view, l, path) = (cx.entity(), self.lang, path.to_string());
        Button::new("tidy")
            .xsmall()
            .outline()
            .label(l.pick("정리", "Tidy"))
            .icon(IconName::ChevronDown)
            .tooltip_with_action(
                l.pick("바뀐 줄 정리", "Tidy changed lines").to_string(),
                &TidyChanged,
                Some(&self.key_context()),
            )
            .dropdown_menu(move |menu, _, cx| {
                // 메뉴를 열 때만 빌드 파일을 읽는다.
                let formatter = view.read(cx).root.as_ref().and_then(|r| tidy::project_formatter(r, &path));
                let on = |whole: bool| {
                    let view = view.clone();
                    move |_: &ClickEvent, w: &mut Window, cx: &mut App| view.update(cx, |t, cx| t.tidy(whole, w, cx))
                };
                let menu = menu
                    .item(PopupMenuItem::new(l.pick("바뀐 줄만", "Changed lines only")).on_click(on(false)))
                    .item(PopupMenuItem::new(l.pick("파일 전체", "Whole file")).on_click(on(true)));
                let Some(c) = formatter else { return menu };
                let view = view.clone();
                menu.separator().label(l.pick("프로젝트의 포맷터", "Project formatter")).item(
                    PopupMenuItem::new(format!("{} {}", c.name, l.pick("실행", "")).trim().to_string())
                        .on_click(move |_, w, cx| view.update(cx, |t, cx| t.run_config(c.clone(), false, w, cx))),
                )
            })
    }

    /// 소스 아래에 디버깅 줄을, 멈췄으면 스택과 변수까지 붙인다.
    fn with_debug(&self, source: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let (bar, panel) = (self.debug_bar(cx), self.debug_panel(cx));
        let Some(bar) = bar else { return source };
        let body = match panel {
            None => {
                return v_flex()
                    .size_full()
                    .child(div().flex_1().min_h_0().child(source))
                    .child(bar)
                    .into_any_element();
            }
            Some(p) => v_flex().size_full().child(bar).child(div().flex_1().min_h_0().child(p)),
        };
        v_resizable("source-debug")
            .child(resizable_panel().size_range(px(120.)..Pixels::MAX).child(source))
            .child(resizable_panel().size(px(260.)).size_range(px(120.)..px(900.)).child(body))
            .into_any_element()
    }

    // ── 명령 ────────────────────────────────────────────────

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

    fn commands(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (request_tab, request_pane) = (self.request_tab(cx), self.request_pane(cx));
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let dot = |s: &JobState| match s {
            JobState::Running => t.success,
            JobState::Waiting(_) | JobState::Ending(_) => t.warning,
            JobState::Done(End::Success | End::Stopped) => muted,
            JobState::Done(_) => t.danger,
        };
        let n = self.settings.max_agents;
        let tabs = self
            .jobs
            .iter()
            .map(|j| {
                let id = j.id;
                let on = self.job == Some(id) && !self.request.as_ref().is_some_and(|r| r.shown);
                let done = matches!(j.state, JobState::Done(_));
                h_flex()
                    .id(("job", id as usize))
                    .px_2()
                    .h(px(28.))
                    .gap_2()
                    .items_center()
                    .flex_none()
                    .max_w(px(220.))
                    .rounded(t.radius)
                    .when(on, |d| d.bg(t.list_active))
                    .hover(|d| d.bg(t.list_hover))
                    .cursor_pointer()
                    .on_click(cx.listener(move |t, _, w, cx| t.show_job(id, w, cx)))
                    .child(div().size(px(7.)).flex_none().rounded_full().bg(dot(&j.state)))
                    .child(div().truncate().child(j.title.clone()))
                    .child(
                        Button::new(("close", id as usize))
                            .ghost()
                            .xsmall()
                            .icon(if done { IconName::Close } else { IconName::Square })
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
        let current = self.job.and_then(|id| self.jobs.iter().find(|j| j.id == id));
        let info = current.map(|j| {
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
            !current.is_some_and(|j| matches!(j.state, JobState::Waiting(_) | JobState::Done(End::CouldNotStart(_))))
        });
        let mut panel = v_flex().size_full();
        panel = panel.child(
            h_flex()
                .px_2()
                .py_1p5()
                .gap_1()
                .border_b_1()
                .border_color(border)
                .child(
                    h_flex()
                        .id("jobs")
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .overflow_x_scroll()
                        .track_scroll(&self.job_tabs)
                        .children(tabs)
                        .children(request_tab),
                )
                .child(
                    Button::new("terminal")
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .label(self.t("터미널", "Terminal").to_string())
                        .on_click(cx.listener(|t, _, w, cx| t.start_job(String::new(), JobKind::Command, w, cx))),
                ),
        );
        // 소스를 숨기면 안내를 볼 곳이 여기뿐이다.
        if self.settings.layout == Layout::Command {
            let say =
                |m: &String, c: Hsla| div().px_3().py_1p5().bg(c.opacity(0.12)).text_size(px(12.)).child(m.clone());
            panel = panel
                .children(self.notice.as_ref().map(|m| say(m, t.danger)))
                .children(self.hint.as_ref().map(|m| say(m, t.info)));
        }
        if let Some(pane) = request_pane {
            return panel.child(div().flex_1().min_h_0().child(pane));
        }
        if let Some(i) = info {
            panel = panel.child(div().px_3().py_1().text_size(px(12.)).text_color(muted).child(i));
        }
        panel = panel.child(div().flex_1().min_h_0().map(|d| {
            match term {
                Some(t) => d.child(t.clone()),
                None => d.flex().items_center().justify_center().p_6().text_color(muted).child(match current {
                    Some(j) => self.job_state(&j.state),
                    None => self
                        .t("아래에 명령을 적거나 터미널을 여세요", "Type a command below or open a terminal")
                        .to_string(),
                }),
            }
        }));
        let kinds = [(JobKind::Agent, self.t("에이전트", "Agent")), (JobKind::Command, self.t("명령", "Command"))];
        panel.child(
            v_flex()
                .p_2()
                .gap_2()
                .border_t_1()
                .border_color(border)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            TabBar::new("kind")
                                .segmented()
                                .small()
                                .selected_index(if agent { 0 } else { 1 })
                                .children(kinds.iter().map(|(_, n)| Tab::new().label(n.to_string())))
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
                                .label(self.t("실행", "Run").to_string())
                                .on_click(cx.listener(|t, _, w, cx| t.run_command(w, cx))),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(self.t("동시에 실행할 에이전트", "Agents at once").to_string())
                        .child(
                            Button::new("fewer")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Minus)
                                .disabled(n <= 1)
                                .on_click(cx.listener(move |t, _, _, cx| t.set_agents(n - 1, cx))),
                        )
                        .child(div().min_w(px(16.)).text_center().text_color(t.foreground).child(n.to_string()))
                        .child(
                            Button::new("more")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Plus)
                                .disabled(n >= 32)
                                .on_click(cx.listener(move |t, _, _, cx| t.set_agents(n + 1, cx))),
                        )
                        .when(n > 1, |d| {
                            d.child(
                                div().flex_1().min_w_0().truncate().child(
                                    self.t(
                                        "같은 파일을 함께 고치면 서로 덮어쓸 수 있습니다",
                                        "Agents editing the same file can overwrite each other",
                                    )
                                    .to_string(),
                                ),
                            )
                        }),
                ),
        )
    }

    // ── 아래쪽 줄 ───────────────────────────────────────────

    fn bottom(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let left = match &self.model {
            _ if self.loading => self.t("읽는 중", "Reading").to_string(),
            Some(m) => {
                let api = m.index.entries.iter().filter(|e| e.kind == beanlens_core::index::EntryKind::Http).count();
                let mut v = vec![];
                v.extend(m.project.boot_version().map(|b| format!("Spring Boot {b}")));
                v.push(format!("API {api}"));
                v.push(format!("{} {}", self.t("쿼리", "queries"), m.index.queries.len()));
                v.push(format!("{} {:.2}{}", self.t("읽는 데", "read in"), m.took.as_secs_f32(), self.t("초", "s")));
                v.join("   ")
            }
            None => String::new(),
        };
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
            .h(px(24.))
            .px_3()
            .flex_none()
            .border_t_1()
            .border_color(t.border)
            .bg(t.sidebar)
            .text_size(px(12.))
            .text_color(t.muted_foreground)
            .child(div().flex_1().child(left))
            .children(right)
    }
}

/// 한 줄. 왼쪽의 세로선이 API에서 테이블까지 이어지는 흐름을 보여준다.
fn render_row(ix: usize, depth: usize, folder: bool, open: bool, row: Option<Row>, cx: &App) -> ListItem {
    let t = cx.theme();
    let item = ListItem::new(ix).h(ROW).py_0().pl_1().pr_2().text_size(px(13.));
    let Some(r) = row else { return item };
    let color = r.status.map(|s| match s {
        Status::Added => t.success,
        Status::Removed => t.danger,
        Status::Changed => t.warning,
        Status::Affected => t.info,
    });
    if r.kind == Kind::Section {
        return item.child(
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(chevron(open, cx))
                .child(div().font_semibold().child(r.label))
                .child(div().text_color(t.muted_foreground).text_size(px(12.)).child(r.note)),
        );
    }
    let in_flow = matches!(r.kind, Kind::Method | Kind::Query);
    let line = t.muted_foreground.opacity(0.35);
    // 흐름 안에서는 깊이마다 세로선을 긋고, 밖에서는 자리만 비운다.
    let rails = r.level.saturating_sub(1);
    let blank = div().flex_none().w(px(if in_flow { 18. } else { 14. * depth.saturating_sub(1) as f32 }));
    let guides = (0..rails)
        .map(|_| h_flex().w(px(14.)).h(ROW).flex_none().pl(px(3.5)).child(div().w(px(1.)).h(ROW).flex_none().bg(line)));
    // 채운 점은 바뀐 것, 빈 점은 그대로인 것. 네모는 쿼리.
    let marker = if in_flow {
        div()
            .size(px(8.))
            .flex_none()
            .when(r.kind == Kind::Method, |d| d.rounded_full())
            .when(r.kind == Kind::Query, |d| d.rounded(px(1.)))
            .map(|d| match color {
                Some(c) => d.bg(c),
                None => d.border_1().border_color(t.muted_foreground),
            })
            .into_any_element()
    } else if folder {
        chevron(open, cx).into_any_element()
    } else {
        div().w(px(12.)).flex_none().into_any_element()
    };
    let strong = matches!(r.status, Some(Status::Added | Status::Changed | Status::Removed));
    let has_lead = !r.lead.is_empty();
    let lead = has_lead.then(|| {
        div()
            .flex_none()
            .text_size(px(11.))
            .font_semibold()
            .text_color(color.filter(|_| r.kind != Kind::Entry || strong).unwrap_or(t.muted_foreground))
            .when(r.kind == Kind::Entry, |d| d.min_w(px(38.)))
            .child(r.lead)
    });
    item.child(
        h_flex()
            .w_full()
            .h_full()
            .gap_1p5()
            .items_center()
            .child(h_flex().flex_none().child(blank).children(guides))
            .child(marker)
            .children(lead)
            .when(r.kind == Kind::Hint, |d| d.child(div().size(px(6.)).flex_none().rounded_full().bg(t.warning)))
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(relative(0.8))
                    .truncate()
                    .when(strong, |d| d.font_semibold())
                    .when(r.status == Some(Status::Removed), |d| d.line_through())
                    .when_some(color.filter(|_| !in_flow && !has_lead), |d, c| d.text_color(c))
                    .child(r.label),
            )
            .when(r.unsure, |d| d.child(div().flex_none().text_color(t.warning).child("?")))
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(t.muted_foreground).child(r.note)),
    )
}

fn chevron(open: bool, cx: &App) -> impl IntoElement {
    let i = if open { IconName::ChevronDown } else { IconName::ChevronRight };
    gpui_kit::component::Icon::new(i).size(px(12.)).flex_none().text_color(cx.theme().muted_foreground)
}
