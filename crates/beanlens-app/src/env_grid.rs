//! 톰캣의 환경 변수를 표로 고치는 창. 설정 창 위에 겹쳐 뜬다.

use super::sheets::Sheet;
use super::*;
use beanlens_core::run::server::pasted_env;
use look::icon;

/// IDE에 적힌 값은 비밀일 수 있어 보여주지 않는다.
const HIDDEN: &str = "••••••";

pub struct EnvGrid {
    pub rows: Vec<EnvRow>,
    pub scroll: ScrollHandle,
    pub error: Option<String>,
}

pub struct EnvRow {
    pub name: Entity<InputState>,
    pub value: Entity<InputState>,
    /// IDE의 실행 구성에 있는 이름. 값을 비워 두면 IDE의 값을 쓴다
    pub ide: bool,
}

/// 같은 이름은 뒤의 값만 남긴다. 순서는 처음 나온 자리를 따른다.
pub fn once(all: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for (k, v) in all {
        match out.iter_mut().find(|(n, _)| n == k) {
            Some(x) => x.1 = v.clone(),
            None => out.push((k.clone(), v.clone())),
        }
    }
    out
}

fn row(name: String, value: String, hint: &str, ide: bool, window: &mut Window, cx: &mut App) -> EnvRow {
    let hint = hint.to_string();
    EnvRow {
        name: cx.new(|cx| InputState::new(window, cx).default_value(name)),
        value: cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(value)),
        ide,
    }
}

impl Workspace {
    /// 열려 있는 환경 변수 표를 고친다.
    fn env_grid(&mut self) -> Option<&mut EnvGrid> {
        match &mut self.sheet {
            Some(Sheet::Server(s)) => s.grid.as_mut(),
            _ => None,
        }
    }

    pub(super) fn open_env_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Sheet::Server(s)) = &mut self.sheet else { return };
        let mut vars = s.vars.clone();
        let mut rows = vec![];
        for (name, hidden) in &s.ide_env {
            // 빈 값으로 바꾼 것은 IDE의 줄에 담을 수 없어 따로 적는다.
            let at = vars.iter().position(|(n, v)| n == name && !v.is_empty());
            let value = at.map(|i| vars.remove(i).1).unwrap_or_default();
            let hint = if hidden.is_empty() { "" } else { HIDDEN };
            rows.push(row(name.clone(), value, hint, true, window, cx));
        }
        for (name, value) in vars {
            rows.push(row(name, value, "", false, window, cx));
        }
        if rows.is_empty() {
            rows.push(row(String::new(), String::new(), "", false, window, cx));
        }
        if let Some(first) = rows.first() {
            let into = if first.ide { &first.value } else { &first.name };
            into.update(cx, |i, cx| i.focus(window, cx));
        }
        s.grid = Some(EnvGrid { rows, scroll: ScrollHandle::new(), error: None });
        cx.notify();
    }

    /// 고친 것을 버리고 표를 닫는다. 닫을 것이 있었으면 참.
    pub(super) fn close_env_grid(&mut self) -> bool {
        match &mut self.sheet {
            Some(Sheet::Server(s)) => s.grid.take().is_some(),
            _ => false,
        }
    }

    pub(super) fn add_env_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let new = row(String::new(), String::new(), "", false, window, cx);
        new.name.update(cx, |i, cx| i.focus(window, cx));
        if let Some(g) = self.env_grid() {
            g.rows.push(new);
            g.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    pub(super) fn remove_env_row(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(g) = self.env_grid()
            && at < g.rows.len()
        {
            g.rows.remove(at);
            g.error = None;
        }
        // 지운 칸에 커서가 있었으면 Esc가 닿지 않는다.
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// 클립보드의 `.env` 줄이나 `이름=값;이름=값`을 표에 넣는다. 있는 이름은 값을 바꾼다.
    pub(super) fn paste_env(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
        let pairs = once(&pasted_env(&text));
        let why = self.t("클립보드에 환경 변수가 없습니다", "No variables on the clipboard");
        let Some(g) = self.env_grid() else { return };
        g.error = pairs.is_empty().then(|| why.to_string());
        if pairs.is_empty() {
            return cx.notify();
        }
        g.rows.retain(|r| r.ide || !(r.name.read(cx).value().is_empty() && r.value.read(cx).value().is_empty()));
        for (name, value) in pairs {
            match g.rows.iter().find(|r| r.name.read(cx).value().trim() == name) {
                Some(r) => r.value.update(cx, |i, cx| i.set_value(value, window, cx)),
                None => g.rows.push(row(name, value, "", false, window, cx)),
            }
        }
        g.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// 표의 내용을 설정 창에 담는다. 파일에 적는 것은 설정 창의 저장이다.
    pub(super) fn apply_env_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.lang;
        let Some(g) = self.env_grid() else { return };
        let mut vars: Vec<(String, String)> = vec![];
        let mut wrong = None;
        for r in &g.rows {
            let name = r.name.read(cx).value().trim().to_string();
            let value = r.value.read(cx).value().to_string();
            // IDE의 줄은 값을 적었을 때만, 더한 줄은 빈 줄이 아니면 담는다.
            if value.is_empty() && (r.ide || name.is_empty()) {
                continue;
            }
            if name.is_empty() {
                wrong = Some(l.pick("이름이 빈 줄이 있습니다", "A row has no name").to_string());
            } else if name.contains('=') {
                wrong = Some(format!("{}: {name}", l.pick("이름에 =는 쓸 수 없습니다", "A name cannot contain =")));
            } else if vars.iter().any(|(n, _)| *n == name) {
                wrong = Some(format!("{}: {name}", l.pick("이름이 겹칩니다", "Name used twice")));
            }
            vars.push((name, value));
        }
        if wrong.is_some() {
            g.error = wrong;
            return cx.notify();
        }
        if let Some(Sheet::Server(s)) = &mut self.sheet {
            (s.vars, s.grid) = (vars, None);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// 설정 창의 환경 변수 줄: 이름들과 표를 여는 단추.
    pub(super) fn env_summary(&self, s: &sheets::ServerSheet, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let mut names: Vec<&str> = s.ide_env.iter().map(|(k, _)| k.as_str()).collect();
        names.extend(s.vars.iter().map(|(k, _)| k.as_str()).filter(|k| !s.ide_env.iter().any(|(n, _)| n == k)));
        let shown = if names.is_empty() {
            l.pick("없음", "None").to_string()
        } else {
            format!("{}  ·  {}", names.len(), names.join(", "))
        };
        h_flex()
            .gap_2()
            .items_center()
            .child(div().flex_1().min_w_0().truncate().text_color(cx.theme().muted_foreground).child(shown))
            .child(
                Button::new("env-edit")
                    .outline()
                    .small()
                    .icon(icon("table-2"))
                    .label(l.pick("편집", "Edit"))
                    .on_click(cx.listener(|t, _, w, cx| t.open_env_grid(w, cx))),
            )
            .into_any_element()
    }

    pub(super) fn env_grid_body(&self, g: &EnvGrid, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let (line, muted, head) = (cx.theme().border, cx.theme().muted_foreground, cx.theme().sidebar);
        // 이름 칸, 값 칸, 지우기 칸
        let name_cell = || div().w(px(250.)).flex_none().border_r_1().border_color(line);
        let value_cell = || div().flex_1().min_w_0().border_r_1().border_color(line);
        let end_cell = || h_flex().w(px(34.)).flex_none().justify_center();
        let rows = g.rows.iter().enumerate().map(|(i, r)| {
            let name = if r.ide {
                h_flex()
                    .px_3()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w_0().truncate().child(r.name.read(cx).value()))
                    .child(div().flex_none().text_size(px(10.5)).text_color(Tone::Teal.color(cx)).child("IDE"))
                    .into_any_element()
            } else {
                Input::new(&r.name).appearance(false).small().into_any_element()
            };
            h_flex()
                .h(px(30.))
                .flex_none()
                .items_center()
                .border_b_1()
                .border_color(line)
                .child(name_cell().child(name))
                .child(value_cell().child(Input::new(&r.value).appearance(false).small()))
                .child(end_cell().children((!r.ide).then(|| {
                    Button::new(("env-remove", i))
                        .ghost()
                        .xsmall()
                        .icon(icon("x"))
                        .tooltip(l.pick("지우기", "Remove").to_string())
                        .on_click(cx.listener(move |t, _, w, cx| t.remove_env_row(i, w, cx)))
                })))
        });
        let rows: Vec<_> = rows.collect();
        let title =
            |name: &str| div().px_3().text_size(px(11.5)).font_semibold().text_color(muted).child(name.to_string());
        v_flex()
            .child(self.sheet_head(
                "table-2",
                Tone::Teal,
                l.pick("환경 변수", "Environment variables").into(),
                None,
                cx,
            ))
            .child(
                h_flex()
                    .px_5()
                    .pb_2()
                    .gap_2()
                    .child(
                        Button::new("env-add")
                            .outline()
                            .small()
                            .icon(icon("plus"))
                            .label(l.pick("추가", "Add"))
                            .on_click(cx.listener(|t, _, w, cx| t.add_env_row(w, cx))),
                    )
                    .child(
                        Button::new("env-paste")
                            .outline()
                            .small()
                            .icon(icon("clipboard-paste"))
                            .label(l.pick("붙여넣기", "Paste"))
                            .on_click(cx.listener(|t, _, w, cx| t.paste_env(w, cx))),
                    ),
            )
            .child(
                v_flex()
                    .mx_5()
                    .mb_3()
                    .border_1()
                    .border_color(line)
                    .rounded(px(6.))
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .h(px(28.))
                            .items_center()
                            .bg(head)
                            .border_b_1()
                            .border_color(line)
                            .child(name_cell().child(title(l.pick("이름", "Name"))))
                            .child(value_cell().child(title(l.pick("값", "Value"))))
                            .child(end_cell()),
                    )
                    .child(
                        v_flex().id("env-rows").h(px(300.)).overflow_y_scroll().track_scroll(&g.scroll).children(rows),
                    ),
            )
            .children(
                g.error
                    .clone()
                    .map(|e| div().px_5().pb_2().text_size(px(12.5)).text_color(Tone::Red.color(cx)).child(e)),
            )
            .child(
                self.sheet_foot(cx)
                    .child(div().flex_1())
                    .child(
                        Button::new("env-cancel")
                            .ghost()
                            .small()
                            .label(l.pick("취소", "Cancel"))
                            .on_click(cx.listener(|t, _, w, cx| t.close_sheet(w, cx))),
                    )
                    .child(
                        Button::new("env-ok")
                            .primary()
                            .small()
                            .label(l.pick("확인", "OK"))
                            .on_click(cx.listener(|t, _, w, cx| t.apply_env_grid(w, cx))),
                    ),
            )
            .into_any_element()
    }
}
