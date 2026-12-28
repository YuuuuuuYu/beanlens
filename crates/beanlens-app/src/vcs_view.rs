//! git 화면 그리기: 브랜치 단추, 히스토리 위쪽 줄, 비교, 줄의 마지막 커밋.

use super::vcs::{Patch, now};
use super::*;
use beanlens_core::git::history::Scope;
use beanlens_core::git::work::Pull;
use gpui_kit::component::menu::PopupMenu;
use look::icon;

fn small(name: &str) -> gpui_kit::component::Icon {
    icon(name).size(px(13.)).flex_none()
}

type OnBranch = Rc<dyn Fn(&mut Workspace, String, &mut Window, &mut Context<Workspace>)>;
type Do = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);

impl Workspace {
    /// 위쪽 줄의 브랜치 이름과, 저장소에서 자주 하는 일
    pub(super) fn branch_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.repo()?;
        let l = self.lang;
        let view = cx.entity();
        let mut label = s.branch.clone().or_else(|| s.detached.clone())?;
        if s.ahead > 0 {
            label.push_str(&format!("  ↑{}", s.ahead));
        }
        if s.behind > 0 {
            label.push_str(&format!("  ↓{}", s.behind));
        }
        if let Some(b) = s.busy {
            label.push_str(&format!("  ({b})"));
        }
        let button = Button::new("branch")
            .ghost()
            .small()
            .max_w(px(240.))
            .label(label)
            .icon(small("git-branch").text_color(Tone::Green.color(cx)))
            .dropdown_caret(true)
            .tooltip(l.pick("커밋, 올리기, 받기, 브랜치", "Commit, push, pull, branches").to_string())
            .dropdown_menu(move |menu, window, cx| {
                let act = |picture: &str, name: String, f: Do| {
                    let view = view.clone();
                    PopupMenuItem::new(name)
                        .icon(icon(picture))
                        .on_click(move |_, w, cx| view.update(cx, |t, cx| f(t, w, cx)))
                };
                let n = view.read(cx).uncommitted();
                let count = |n: usize| if n > 0 { format!("   {n}") } else { String::new() };
                let mut menu = menu.max_h(px(560.)).scrollable(true);
                menu = menu
                    .item(act(
                        "git-commit-horizontal",
                        format!("{}{}", l.pick("커밋…", "Commit…"), count(n)),
                        |t, w, cx| t.open_commit_sheet(w, cx),
                    ))
                    .item(act("history", l.pick("히스토리 보기", "Show history").into(), |t, w, cx| {
                        t.show_history(Scope::default(), w, cx)
                    }));
                if !s.remotes.is_empty() {
                    menu = menu
                        .separator()
                        .item(act(
                            "arrow-up-from-line",
                            format!("{}{}", l.pick("올리기 (push)", "Push"), count(s.ahead)),
                            |t, w, cx| t.push(w, cx),
                        ))
                        .item(act(
                            "arrow-down-to-line",
                            format!("{}{}", l.pick("받기 (pull)", "Pull"), count(s.behind)),
                            |t, w, cx| t.pull(Pull::FastForward, w, cx),
                        ));
                    if s.ahead > 0 {
                        // 서로 다른 커밋이 있으면 그냥 받을 수 없다. 어떻게 합칠지 고른다.
                        menu = menu
                            .item(act(
                                "arrow-down-to-line",
                                l.pick("받아서 내 커밋을 그 위에 얹기 (rebase)", "Pull and rebase").into(),
                                |t, w, cx| t.pull(Pull::Rebase, w, cx),
                            ))
                            .item(act(
                                "git-merge",
                                l.pick("받아서 합치기 (merge)", "Pull and merge").into(),
                                |t, w, cx| t.pull(Pull::Merge, w, cx),
                            ));
                    }
                    menu = menu.item(act(
                        "refresh-cw",
                        l.pick("원격의 새 커밋 확인 (fetch)", "Fetch").into(),
                        |t, w, cx| t.fetch(w, cx),
                    ));
                }
                menu = menu.separator().item(act(
                    "git-branch-plus",
                    l.pick("새 브랜치…", "New branch…").into(),
                    |t, w, cx| t.open_branch_sheet(None, w, cx),
                ));
                if n > 0 {
                    menu = menu.item(act(
                        "archive",
                        l.pick("변경 잠시 치우기 (stash)", "Stash changes").into(),
                        |t, w, cx| t.stash(false, w, cx),
                    ));
                }
                if s.stashes > 0 {
                    let name = format!("{}   {}", l.pick("치워 둔 변경 되살리기", "Unstash"), s.stashes);
                    menu = menu.item(act("archive-restore", name, |t, w, cx| t.stash(true, w, cx)));
                }
                menu = menu.separator().label(l.pick("브랜치", "Branches"));
                // 하위 메뉴는 미리 만들어지므로 최근 것만 담는다.
                for b in s.local.iter().take(20) {
                    menu = branch_item(&view, menu, b, s.branch.as_ref() == Some(b), window, cx);
                }
                if !s.remote.is_empty() {
                    let (view, remote) = (view.clone(), s.remote.clone());
                    menu = menu.submenu_with_icon(
                        Some(icon("git-branch")),
                        l.pick("원격 브랜치", "Remote branches"),
                        window,
                        cx,
                        move |mut m, window, cx| {
                            m = m.max_h(px(420.)).scrollable(true);
                            for b in remote.iter().take(40) {
                                m = branch_item(&view, m, b, false, window, cx);
                            }
                            m
                        },
                    );
                }
                menu
            });
        Some(button.into_any_element())
    }

    /// 히스토리 탭의 위쪽: 자주 쓰는 단추와, 무엇의 히스토리인지
    pub(super) fn history_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.repo()?;
        let l = self.lang;
        let n = self.uncommitted();
        let with = |name: &str, n: usize| if n > 0 { format!("{name} {n}") } else { name.to_string() };
        let h = &self.history;
        let what = match (&h.scope.path, &h.scope.rev) {
            (Some(p), _) => {
                let name = p.trim_end_matches('/').rsplit('/').next().unwrap_or(p);
                match h.scope.lines {
                    Some((a, b)) => format!("{name}:{a}-{b}"),
                    None => name.to_string(),
                }
            }
            (None, Some(r)) => match r.split_once("..") {
                Some((_, b)) => format!("{b}{}", l.pick("에만 있는 커밋", " only")),
                None => r.clone(),
            },
            (None, None) => String::new(),
        };
        let buttons = h_flex()
            .gap_1p5()
            .child(
                Button::new("open-commit")
                    .small()
                    .primary()
                    .icon(small("git-commit-horizontal"))
                    .label(with(l.pick("커밋", "Commit"), n))
                    .tooltip(l.pick("바뀐 파일을 골라 커밋합니다", "Choose files and commit").to_string())
                    .on_click(cx.listener(|t, _, w, cx| t.open_commit_sheet(w, cx))),
            )
            .when(!s.remotes.is_empty(), |d| {
                d.child(
                    Button::new("push")
                        .small()
                        .outline()
                        .icon(small("arrow-up-from-line").text_color(Tone::Green.color(cx)))
                        .label(with(l.pick("올리기", "Push"), s.ahead))
                        .tooltip(l.pick("내 커밋을 원격에 올립니다 (push)", "Push my commits").to_string())
                        .on_click(cx.listener(|t, _, w, cx| t.push(w, cx))),
                )
                .child(
                    Button::new("pull")
                        .small()
                        .outline()
                        .icon(small("arrow-down-to-line").text_color(Tone::Blue.color(cx)))
                        .label(with(l.pick("받기", "Pull"), s.behind))
                        .tooltip(
                            l.pick(
                                "원격의 커밋을 받습니다 (pull). 내 커밋과 갈라졌으면 위쪽 브랜치 메뉴에서 합치는 방법을 고르세요",
                                "Pull from the remote. If the branches diverged, pick how to join them in the branch menu",
                            )
                            .to_string(),
                        )
                        .on_click(cx.listener(|t, _, w, cx| t.pull(Pull::FastForward, w, cx))),
                )
                .child(
                    Button::new("fetch")
                        .small()
                        .ghost()
                        .icon(small("refresh-cw"))
                        .tooltip(l.pick("원격에 새 커밋이 있는지 확인 (fetch)", "Fetch").to_string())
                        .on_click(cx.listener(|t, _, w, cx| t.fetch(w, cx))),
                )
            });
        Some(
            v_flex()
                .px_3()
                .pt_2()
                .gap_2()
                .child(buttons)
                .when(h.scoped(), |d| {
                    d.child(
                        h_flex()
                            .px_2()
                            .h(px(26.))
                            .gap_1p5()
                            .items_center()
                            .rounded(px(5.))
                            .bg(Tone::Blue.soft(cx))
                            .text_size(px(12.))
                            .child(small("list-filter").text_color(Tone::Blue.color(cx)))
                            .child(div().flex_1().min_w_0().truncate().font_semibold().child(what))
                            .child(
                                Button::new("all-history")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Close)
                                    .tooltip(l.pick("전체 히스토리 보기", "Show the whole history").to_string())
                                    .on_click(cx.listener(|t, _, w, cx| t.show_history(Scope::default(), w, cx))),
                            ),
                    )
                })
                .into_any_element(),
        )
    }

    /// 나란히 보기와 이어 보기를 오가는 단추
    pub(super) fn split_button(&self, cx: &mut Context<Self>) -> Button {
        let on = self.settings.split_diff;
        let l = self.lang;
        Button::new("split-diff")
            .xsmall()
            .ghost()
            .icon(small(if on { "rows-2" } else { "columns-2" }))
            .label(if on {
                l.pick("한 줄로 이어 보기", "Unified")
            } else {
                l.pick("나란히 보기", "Side by side")
            })
            .on_click(cx.listener(move |t, _, _, cx| t.set_split_diff(!on, cx)))
    }

    /// 커밋 하나나 두 지점의 비교
    pub(super) fn patch_pane(&self, p: &Patch, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let picture = if p.commit.is_some() { "git-commit-horizontal" } else { "git-compare" };
        let tone = if p.commit.is_some() { Tone::Blue } else { Tone::Orange };
        let one = match p.paths.first() {
            Some(x) if p.paths.len() == 1 || p.commit.is_some() => Some(x.clone()),
            _ => None,
        };
        let head = v_flex()
            .px_3()
            .py_2()
            .gap_1()
            .bg(t.sidebar)
            .border_b_1()
            .border_color(border)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(icon(picture).size(px(15.)).flex_none().text_color(tone.color(cx)))
                    .child(div().flex_1().min_w_0().truncate().font_semibold().child(p.title.clone()))
                    .child(self.split_button(cx))
                    .child(
                        Button::new("close-patch")
                            .xsmall()
                            .ghost()
                            .icon(IconName::Close)
                            .tooltip(l.pick("비교 닫기", "Close").to_string())
                            .on_click(cx.listener(|t, _, _, cx| t.close_patch(cx))),
                    ),
            )
            .children(p.commit.as_ref().map(|c| {
                let id = c.id.clone();
                h_flex()
                    .gap_3()
                    .items_center()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(h_flex().gap_1().items_center().child(small("user")).child(c.author.clone()))
                    .child(c.date.clone())
                    .child(
                        Button::new("copy-id")
                            .xsmall()
                            .ghost()
                            .icon(small("copy"))
                            .label(c.short().to_string())
                            .tooltip(l.pick("커밋 번호 복사", "Copy commit id").to_string())
                            .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(id.clone()))),
                    )
                    .children(c.refs.iter().take(3).map(|r| look::chip(r.clone(), Tone::Green, cx)))
            }))
            .when(!p.body.is_empty(), |d| {
                d.child(
                    div()
                        .id("commit-body")
                        .max_h(px(110.))
                        .overflow_y_scroll()
                        .pt_1()
                        .text_size(px(12.5))
                        .children(p.body.lines().map(|l| div().min_h(px(16.)).child(l.to_string()))),
                )
            })
            .children(one.map(|path| {
                let exists = self.root.as_ref().is_some_and(|r| r.join(&path).is_file());
                let g = Goto { path: path.clone(), line: 1, end_line: 1, removed: false };
                h_flex()
                    .gap_2()
                    .items_center()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(div().min_w_0().truncate().child(path))
                    .child(div().flex_1())
                    .when(exists, |d| {
                        d.child(
                            Button::new("open-now")
                                .xsmall()
                                .outline()
                                .icon(small("file-code"))
                                .label(l.pick("지금 파일 열기", "Open the file"))
                                .on_click(cx.listener(move |t, _, w, cx| {
                                    t.title = None;
                                    t.open_file(&g, w, cx);
                                })),
                        )
                    })
            }))
            .when(p.commit.is_none() && p.files > 0, |d| {
                let part = |sign: &'static str, text: String, tone: Tone| {
                    h_flex().gap_1p5().items_center().child(look::chip(sign, tone, cx)).child(text)
                };
                d.child(
                    h_flex()
                        .gap_4()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(part("−", p.from_name.clone(), Tone::Red))
                        .child(part("+", p.to_name.clone(), Tone::Green)),
                )
            });
        let say = |text: String| div().p_4().text_color(muted).child(text).into_any_element();
        let body = match (&p.state, &p.error) {
            (_, Some(e)) => div().p_4().text_color(Tone::Red.color(cx)).child(e.clone()).into_any_element(),
            (None, None) => say(l.pick("읽는 중입니다", "Reading").into()),
            (Some(_), None) if p.files == 0 => say(l.pick("다른 곳이 없습니다", "No differences").into()),
            (Some(d), None) => Diff::new(d).header_visible(p.files > 1).size_full().into_any_element(),
        };
        v_flex()
            .size_full()
            .child(head)
            .children(self.banners(cx))
            .when(p.cut, |d| {
                d.child(div().px_3().py_1p5().bg(Tone::Orange.soft(cx)).text_size(px(12.)).child(l.pick(
                    "너무 커서 앞의 파일들만 보여줍니다. 왼쪽에서 파일을 고르면 그 파일을 볼 수 있습니다",
                    "Too large, so only the first files are shown. Pick a file on the left to see it",
                )))
            })
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    /// 커서가 있는 줄을 마지막으로 바꾼 커밋
    pub(super) fn blame_line(&self, c: &Code, cx: &mut Context<Self>) -> Option<AnyElement> {
        let b = c.blame.as_ref().filter(|_| !c.removed && !c.show_diff)?;
        let l = self.lang;
        let line = c.editor.read(cx).cursor_position().line;
        let muted = cx.theme().muted_foreground;
        let row = h_flex()
            .px_2()
            .h(px(25.))
            .flex_none()
            .gap_1()
            .items_center()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .text_size(px(12.))
            .text_color(muted);
        // 고치는 중이면 줄이 어긋날 수 있다. 저장하면 다시 읽는다.
        if c.dirty {
            return Some(row.into_any_element());
        }
        let n = format!("{}{}", line + 1, l.pick("번째 줄", ""));
        let Some(k) = b.at(line).cloned() else {
            return Some(
                row.px_3()
                    .child(small("git-commit-horizontal"))
                    .child(format!("{n}: {}", l.pick("아직 커밋하지 않음", "not committed yet")))
                    .into_any_element(),
            );
        };
        let text = format!("{n}: {}, {}, {}", k.author, nav::ago(l, now(), k.time, &day(k.time)), k.subject);
        let path = c.path.clone();
        Some(
            row.child(
                Button::new("blame")
                    .xsmall()
                    .ghost()
                    .max_w(relative(1.))
                    .icon(small("git-commit-horizontal").text_color(Tone::Blue.color(cx)))
                    .label(text)
                    .tooltip(
                        l.pick("이 줄을 마지막으로 바꾼 커밋 보기", "Show the commit that last changed this line")
                            .to_string(),
                    )
                    .on_click(cx.listener(move |t, _, w, cx| {
                        let found = t.root.as_ref().and_then(|r| beanlens_core::git::history::find(r, &k.id));
                        if let Some(c) = found {
                            t.show_commit(c, Some(path.clone()), w, cx);
                        }
                    })),
            )
            .into_any_element(),
        )
    }
}

/// 1970년부터 센 초를 날짜로 바꾼다. 오래된 줄의 때만 어림으로 보이므로 시간대는 따지지 않는다.
fn day(t: i64) -> String {
    let z = t.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

fn branch_item(
    view: &Entity<Workspace>,
    menu: PopupMenu,
    name: &str,
    here: bool,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let l = view.read(cx).lang;
    let (view, b) = (view.clone(), name.to_string());
    let picture = icon(if here { "check" } else { "git-branch" });
    menu.submenu_with_icon(Some(picture), name.to_string(), window, cx, move |mut m, _, _| {
        let item = |picture: &str, label: &str, f: OnBranch| {
            let (view, b) = (view.clone(), b.clone());
            PopupMenuItem::new(label.to_string())
                .icon(icon(picture))
                .on_click(move |_, w, cx| view.update(cx, |t, cx| f(t, b.clone(), w, cx)))
        };
        if !here {
            m = m
                .item(item(
                    "arrow-right",
                    l.pick("이 브랜치로 옮기기", "Switch to this branch"),
                    Rc::new(|t, b, w, cx| t.switch_branch(b, w, cx)),
                ))
                .separator()
                .item(item(
                    "git-compare",
                    l.pick("지금 코드와 비교", "Compare with current code"),
                    Rc::new(|t, b, w, cx| t.compare(b, None, vec![], w, cx)),
                ))
                .item(item(
                    "list-filter",
                    l.pick("여기에만 있는 커밋 보기", "Commits only in this branch"),
                    Rc::new(|t, b, w, cx| {
                        t.show_history(Scope { rev: Some(format!("HEAD..{b}")), ..Default::default() }, w, cx)
                    }),
                ))
                .item(item(
                    "route",
                    l.pick("이 브랜치를 '변경' 탭의 기준으로", "Use as the base of the Changes tab"),
                    Rc::new(|t, b, w, cx| t.set_base(b, w, cx)),
                ));
        }
        m.item(item(
            "history",
            l.pick("히스토리 보기", "Show history"),
            Rc::new(|t, b, w, cx| t.show_history(Scope { rev: Some(b), ..Default::default() }, w, cx)),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::day;

    #[test]
    fn days() {
        assert_eq!([day(0), day(951_782_400), day(1_798_416_000)], ["1970-01-01", "2000-02-29", "2026-12-28"]);
    }
}
