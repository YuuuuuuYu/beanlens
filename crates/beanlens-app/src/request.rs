//! API 호출 (선택 기능): 요청을 글로 적고, 응답을 그 아래에서 본다.

use super::*;
use beanlens_core::http::{self, Response, SendError, Sending};
use beanlens_core::index::{Entry, EntryKind};

pub struct Request {
    /// `POST /orders`
    pub label: String,
    /// 코드에서 만든 초안. 고친 글과 다르면 되돌리는 단추가 나온다
    draft: String,
    editor: Entity<EditorState>,
    out: Entity<EditorState>,
    /// 보내는 중인 요청과 번호. 멈춘 요청의 늦은 응답을 버리는 데 쓴다
    sending: Option<(u64, Sending)>,
    result: Option<Result<Response, SendError>>,
    /// 보내기 전에 알 수 있는 잘못
    problem: Option<String>,
    headers: bool,
    actuator: Vec<(&'static str, String)>,
    /// 명령 쪽에서 이 화면을 보고 있다
    pub shown: bool,
    _watch: Subscription,
}

#[cfg(test)]
impl Request {
    pub fn text(&self, cx: &App) -> String {
        self.editor.read(cx).value().to_string()
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn answered(&self) -> bool {
        self.result.is_some()
    }
}

impl Workspace {
    /// 지금 보고 있는 코드의 API. 목록에서 고른 것이 없으면 커서가 있는 메서드를 본다.
    pub(super) fn current_entry(&self, cx: &App) -> Option<&Entry> {
        let m = self.model.as_ref().filter(|_| self.settings.api_call)?;
        let c = self.active.map(|a| &self.codes[a]).filter(|c| !c.removed)?;
        let http = |e: &&Entry| e.kind == EntryKind::Http && m.index.method_path(e.method) == c.path;
        let mut all = m.index.entries.iter().filter(http);
        match self.title.as_ref() {
            Some(row) if row.kind == Kind::Entry => {
                let label = format!("{} {}", row.lead, row.label);
                all.find(|e| e.label == label)
            }
            Some(row) => {
                let line = row.goto.as_ref()?.line;
                all.find(|e| m.index.method(e.method).line == line)
            }
            None => {
                let line = c.editor.read(cx).cursor_position().line + 1;
                all.find(|e| {
                    let d = m.index.method(e.method);
                    (d.line..=d.end_line).contains(&line)
                })
            }
        }
    }

    pub(super) fn open_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.model.clone() else { return };
        let Some(e) = self.current_entry(cx).cloned() else { return };
        self.keep_request(cx);
        let path = m.index.method_path(e.method);
        let draft = http::draft(self.lang, &m.project, &m.index, &e, self.config());
        let text = self.drafts.get(&e.label).cloned().unwrap_or_else(|| draft.clone());
        let actuator = http::actuator(&m.project, path, self.config());
        let area = |lang: &'static str, text: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                EditorState::new(window, cx)
                    .language(lang)
                    .tab_size(TabSize { tab_size: 2, hard_tabs: false })
                    .default_value(text)
            })
        };
        let editor = area("text", text, window, cx);
        let out = area("json", String::new(), window, cx);
        // 주소를 고치면 옆의 경고도 바뀐다.
        let watch = cx.subscribe(&editor, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                if let Some(r) = &mut this.request {
                    r.problem = None;
                }
                cx.notify();
            }
        });
        editor.update(cx, |e, cx| e.focus(window, cx));
        self.request = Some(Request {
            label: e.label,
            draft,
            editor,
            out,
            sending: None,
            result: None,
            problem: None,
            headers: false,
            actuator,
            shown: true,
            _watch: watch,
        });
        if self.settings.layout == Layout::Source {
            self.set_layout(Layout::Split, window, cx);
        }
        cx.notify();
    }

    /// 고친 요청은 다른 API를 보고 와도 남아 있다. 토큰이 들어 있을 수 있어 파일에는 적지 않는다.
    fn keep_request(&mut self, cx: &App) {
        if let Some(r) = &self.request {
            let text = r.editor.read(cx).value().to_string();
            if text == r.draft {
                self.drafts.remove(&r.label);
            } else {
                self.drafts.insert(r.label.clone(), text);
            }
        }
    }

    pub(super) fn close_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_request(cx);
        self.request = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn send_request(&mut self, _: &SendRequest, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.lang;
        let Some(r) = self.request.as_mut().filter(|r| r.sending.is_none()) else { return };
        r.problem = None;
        let req = match http::parse(&r.editor.read(cx).value()) {
            Ok(q) => q,
            Err(e) => {
                r.problem = Some(e.text(l));
                return cx.notify();
            }
        };
        let (tx, rx) = async_channel::bounded(1);
        self.next_request += 1;
        let no = self.next_request;
        let sent = http::send(&req, move |x| {
            // 테스트용 실행기는 다른 스레드가 깨우는 것을 허용하지 않는다.
            if !cfg!(test) {
                let _ = tx.send_blocking(x);
            }
        });
        match sent {
            Ok(s) => {
                (r.sending, r.result) = (Some((no, s)), None);
                cx.spawn_in(window, async move |this, cx| {
                    if let Ok(x) = rx.recv().await {
                        let _ = this.update_in(cx, |this, window, cx| this.on_response(no, x, window, cx));
                    }
                })
                .detach();
            }
            Err(e) => r.result = Some(Err(e)),
        }
        cx.notify();
    }

    pub(super) fn on_response(
        &mut self,
        no: u64,
        x: Result<Response, SendError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(r) = self.request.as_mut().filter(|r| r.sending.as_ref().is_some_and(|s| s.0 == no)) else { return };
        r.sending = None;
        r.result = Some(x);
        self.show_response(window, cx);
    }

    fn show_response(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.lang;
        let Some(r) = &self.request else { return };
        let Some(Ok(x)) = &r.result else { return cx.notify() };
        let (text, lang) = if r.headers {
            (x.headers.iter().map(|(k, v)| format!("{k}: {v}\n")).collect(), "text")
        } else {
            match x.text() {
                Some(t) => (t, if x.is_json() { "json" } else { "text" }),
                None => {
                    (format!("{}: {} bytes", l.pick("글이 아닌 응답", "Not a text response"), x.body.len()), "text")
                }
            }
        };
        r.out.update(cx, |o, cx| {
            if o.language_name() != lang {
                o.set_highlighter(lang, cx);
            }
            o.set_value(text, window, cx);
        });
        cx.notify();
    }

    // ── 그리기 ──────────────────────────────────────────────

    pub(super) fn request_tab(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let r = self.request.as_ref()?;
        let t = cx.theme();
        Some(
            h_flex()
                .id("request-tab")
                .px_2()
                .h(px(28.))
                .gap_2()
                .items_center()
                .flex_none()
                .max_w(px(260.))
                .rounded(t.radius)
                .when(r.shown, |d| d.bg(t.list_active))
                .hover(|d| d.bg(t.list_hover))
                .cursor_pointer()
                .on_click(cx.listener(|t, _, w, cx| {
                    if let Some(r) = &mut t.request {
                        r.shown = true;
                        r.editor.update(cx, |e, cx| e.focus(w, cx));
                    }
                    cx.notify();
                }))
                .child(div().truncate().child(r.label.clone()))
                .child(
                    Button::new("close-request")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip(self.t("닫기", "Close").to_string())
                        .on_click(cx.listener(|t, _, w, cx| {
                            cx.stop_propagation();
                            t.close_request(w, cx)
                        })),
                )
                .into_any_element(),
        )
    }

    pub(super) fn request_pane(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let r = self.request.as_ref().filter(|r| r.shown)?;
        let l = self.lang;
        let t = cx.theme();
        let (muted, border, warning, danger, success) = (t.muted_foreground, t.border, t.warning, t.danger, t.success);
        let text = r.editor.read(cx).value();
        let remote = http::parse(&text).ok().and_then(|q| q.remote_host().map(str::to_string));
        let edited = text.as_ref() != r.draft;
        let send = if r.sending.is_some() {
            Button::new("cancel-request").outline().small().label(l.pick("멈추기", "Cancel")).on_click(cx.listener(
                |t, _, _, cx| {
                    if let Some((_, s)) = t.request.as_ref().and_then(|r| r.sending.as_ref()) {
                        s.cancel();
                    }
                    cx.notify();
                },
            ))
        } else {
            Button::new("send-request")
                .primary()
                .small()
                .label(l.pick("보내기", "Send"))
                .tooltip_with_action(l.pick("보내기", "Send").to_string(), &SendRequest, Some("Request > Input"))
                .on_click(cx.listener(|t, _, w, cx| t.send_request(&SendRequest, w, cx)))
        };
        let put = |text: String| {
            let editor = r.editor.clone();
            move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                let text = text.clone();
                editor.update(cx, |e, cx| e.replace_all(text, w, cx));
            }
        };
        let list = r.actuator.iter().map(|(n, t)| (*n, put(t.clone()))).collect::<Vec<_>>();
        let head = h_flex()
            .px_2()
            .py_1p5()
            .gap_2()
            .items_center()
            .child(send)
            .when(edited, |d| {
                d.child(
                    Button::new("redraft")
                        .ghost()
                        .small()
                        .label(l.pick("초안으로", "Reset"))
                        .tooltip(l.pick("코드에서 만든 초안으로 되돌리기", "Back to the draft made from the code"))
                        .on_click(put(r.draft.clone())),
                )
            })
            .when(!list.is_empty(), |d| {
                d.child(
                    Button::new("actuator")
                        .ghost()
                        .small()
                        .label("Actuator")
                        .icon(IconName::ChevronDown)
                        .dropdown_menu(move |mut menu, _, _| {
                            for (n, f) in &list {
                                menu = menu.item(PopupMenuItem::new(*n).on_click(f.clone()));
                            }
                            menu
                        }),
                )
            })
            .child(div().flex_1())
            .when_some(remote, |d, h| {
                let say = l.pick("이 컴퓨터가 아닌 주소", "Not this computer");
                d.child(div().min_w_0().truncate().text_size(px(12.)).text_color(warning).child(format!("{say}: {h}")))
            });
        let stopped = self.debug.as_ref().is_some_and(|d| d.stop.is_some());
        let (status, color) = match (&r.problem, &r.result, &r.sending) {
            (Some(p), ..) => (p.clone(), danger),
            (_, _, Some(_)) if stopped => (
                l.pick("중단점에서 멈춰 있어 응답을 기다립니다", "Waiting, the program is stopped at a breakpoint")
                    .into(),
                warning,
            ),
            (_, _, Some(_)) => (l.pick("응답을 기다립니다", "Waiting for the response").into(), muted),
            (_, Some(Err(e)), _) => (e.text(l), danger),
            (_, Some(Ok(x)), _) => {
                let mut s = format!("{}   {}ms   {}", x.status, x.took.as_millis(), size(x.body.len()));
                if x.cut {
                    s.push_str(l.pick("   뒤가 잘림", "   cut off"));
                }
                (s, if x.status < 400 { success } else { danger })
            }
            _ => (l.pick("응답이 여기에 나옵니다", "The response appears here").into(), muted),
        };
        let answered = matches!(r.result, Some(Ok(_)));
        let result = v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_3()
                    .h(px(32.))
                    .flex_none()
                    .gap_2()
                    .items_center()
                    .border_t_1()
                    .border_b_1()
                    .border_color(border)
                    .text_size(px(12.))
                    .child(div().flex_1().min_w_0().truncate().text_color(color).child(status))
                    .when(answered, |d| {
                        d.child(
                            Button::new("headers")
                                .xsmall()
                                .outline()
                                .label(l.pick("헤더", "Headers"))
                                .selected(r.headers)
                                .on_click(cx.listener(|t, _, w, cx| {
                                    if let Some(r) = &mut t.request {
                                        r.headers = !r.headers;
                                    }
                                    t.show_response(w, cx);
                                })),
                        )
                    }),
            )
            .child(div().flex_1().min_h_0().when(answered, |d| {
                d.child(Editor::new(&r.out).h(relative(1.)).appearance(false).bordered(false).readonly(true))
            }));
        let ask = v_flex().size_full().child(head).child(
            div().flex_1().min_h_0().child(Editor::new(&r.editor).h(relative(1.)).appearance(false).bordered(false)),
        );
        Some(
            div()
                .size_full()
                .key_context("Request")
                .on_action(cx.listener(Self::send_request))
                .child(
                    v_resizable("request")
                        .child(resizable_panel().size(px(320.)).size_range(px(120.)..px(900.)).child(ask))
                        .child(resizable_panel().size_range(px(120.)..Pixels::MAX).child(result)),
                )
                .into_any_element(),
        )
    }
}

fn size(n: usize) -> String {
    match n {
        0..1024 => format!("{n}B"),
        1024..1_048_576 => format!("{:.1}KB", n as f64 / 1024.),
        _ => format!("{:.1}MB", n as f64 / 1_048_576.),
    }
}
