//! git: 히스토리, 비교, 줄마다 마지막 커밋, 커밋과 브랜치. 상태와 동작.

use super::*;
use beanlens_core::git::history::{self, Commit, FileChange, Scope};
use beanlens_core::git::work::{self, CommitPlan, Pull, State};
use beanlens_run::Step;
use gpui_kit::component::diff::DiffMode;
use gpui_kit::component::input::TextareaState;

const PAGE: usize = 200;

/// 왼쪽 히스토리 탭
#[derive(Default)]
pub struct History {
    pub scope: Scope,
    pub commits: Vec<Commit>,
    pub files: HashMap<String, Vec<FileChange>>,
    pub unpushed: HashSet<String>,
    pub error: Option<git::Error>,
    pub loading: bool,
    count: usize,
    /// 그 사이 저장소가 바뀌어 다시 읽어야 한다
    stale: bool,
    asked: usize,
}

impl History {
    fn more(&self) -> bool {
        self.count > 0 && self.commits.len() >= self.count
    }

    /// 파일 하나의 히스토리
    pub fn single(&self) -> bool {
        self.scope.path.as_ref().is_some_and(|p| !p.ends_with('/'))
    }

    pub fn scoped(&self) -> bool {
        self.scope != Scope::default()
    }
}

/// 소스 자리에 보여주는 비교. 커밋 하나이거나 두 지점이다
pub struct Patch {
    pub title: String,
    pub commit: Option<Commit>,
    /// 제목을 뺀 커밋 설명
    pub body: String,
    pub from: String,
    pub from_name: String,
    /// 없으면 지금 작업 폴더
    pub to: Option<String>,
    pub to_name: String,
    /// 비어 있으면 바뀐 파일 전부
    pub paths: Vec<String>,
    pub files: usize,
    pub state: Option<Entity<DiffState>>,
    /// 너무 커서 앞부분만 담았다
    pub cut: bool,
    pub error: Option<git::Error>,
    no: usize,
}

/// 커밋 창
pub struct CommitSheet {
    pub files: Vec<(String, Status, bool)>,
    pub message: Entity<TextareaState>,
    pub amend: bool,
    /// 고치기를 켜기 전에 쓰던 글
    draft: String,
    /// 마지막 커밋의 메시지
    last: String,
}

pub struct BranchSheet {
    pub name: Entity<InputState>,
    /// 시작할 커밋. 없으면 지금 커밋
    pub from: Option<Commit>,
    pub error: Option<git::Error>,
}

pub(super) fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl Workspace {
    pub(super) fn repo(&self) -> Option<Arc<State>> {
        self.model.as_ref()?.git.clone()
    }

    // ── 히스토리 ────────────────────────────────────────────

    /// 커밋하지 않은 파일의 수. 비교 기준이 마지막 커밋일 때만 이미 알고 있다.
    pub(super) fn uncommitted(&self) -> usize {
        let r = self.model.as_ref().filter(|_| self.base == "HEAD").and_then(|m| m.review.as_ref().ok());
        r.map(|r| Self::changed_paths(r).len()).unwrap_or(self.work_files)
    }

    pub(super) fn changed_paths(r: &beanlens_core::review::Review) -> BTreeSet<&str> {
        let mut f: BTreeSet<&str> = r.changes.iter().map(|c| c.file.as_str()).collect();
        f.extend(r.others.iter().map(|o| o.path.as_str()));
        f
    }

    pub(super) fn history_nodes(&self) -> Vec<Node> {
        let h = &self.history;
        nav::history(
            self.lang,
            &nav::History {
                commits: &h.commits,
                files: &h.files,
                unpushed: &h.unpushed,
                changes: if h.scoped() { 0 } else { self.uncommitted() },
                more: h.more(),
                single: h.single(),
                now: now(),
            },
        )
    }

    pub(super) fn show_history(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.layout == Layout::Command {
            self.set_layout(Layout::Split, window, cx);
        }
        self.history = History { scope, stale: true, ..Default::default() };
        self.filter.update(cx, |f, cx| f.set_value("", window, cx));
        self.set_tab(NavTab::History, window, cx);
    }

    /// 저장소가 바뀌었다. 보고 있으면 바로, 아니면 다음에 볼 때 읽는다.
    pub(super) fn history_changed(&mut self, cx: &mut Context<Self>) {
        self.history.stale = true;
        self.look_at_history(cx);
    }

    pub(super) fn look_at_history(&mut self, cx: &mut Context<Self>) {
        let first = self.history.count == 0;
        if self.tab == NavTab::History && (first || self.history.stale) {
            self.load_history(self.history.count.max(PAGE), cx);
        }
    }

    fn load_history(&mut self, count: usize, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let h = &mut self.history;
        h.asked += 1;
        (h.loading, h.stale) = (true, false);
        let (asked, scope) = (h.asked, h.scope.clone());
        let whole = self.base != "HEAD";
        let job = cx.background_executor().spawn(async move {
            let commits = history::log(&root, &scope, count);
            let work = if whole { git::changed(&root, "HEAD").map(|c| c.len()).unwrap_or(0) } else { 0 };
            (commits, history::unpushed(&root), work)
        });
        cx.spawn(async move |this, cx| {
            let (commits, unpushed, work) = job.await;
            let _ = this.update(cx, |this, cx| {
                this.work_files = work;
                let h = &mut this.history;
                if h.asked != asked {
                    return;
                }
                (h.loading, h.count, h.unpushed) = (false, count, unpushed);
                match commits {
                    Ok(c) => (h.commits, h.error) = (c, None),
                    Err(e) => {
                        h.commits.clear();
                        h.error = Some(e);
                    }
                }
                this.rebuild(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// 커밋을 펼치면 그때 바뀐 파일을 읽는다.
    pub(super) fn load_commit_files(&mut self, id: &str, cx: &mut Context<Self>) {
        let (Some(root), Some(c)) = (self.root.clone(), self.commit_of(id)) else { return };
        if self.history.files.contains_key(id) {
            return;
        }
        let id = id.to_string();
        let job = cx
            .background_executor()
            .spawn(async move { history::files(&root, &c.before(), Some(&c.id)).unwrap_or_default() });
        cx.spawn(async move |this, cx| {
            let files = job.await;
            let _ = this.update(cx, |this, cx| {
                this.history.files.insert(id, files);
                this.rebuild(cx);
            });
        })
        .detach();
    }

    pub(super) fn commit_of(&self, id: &str) -> Option<Commit> {
        self.history.commits.iter().find(|c| c.id == id).cloned()
    }

    /// 히스토리의 줄을 골랐을 때. 다룬 줄이면 참
    pub(super) fn open_history_row(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(c) = id.strip_prefix("commit:").and_then(|c| self.commit_of(c)) {
            let path = c.path.clone().or_else(|| self.history.scope.path.clone().filter(|_| self.history.single()));
            self.show_commit(c, path, window, cx);
        } else if let Some((c, path)) = id.strip_prefix("cfile:").and_then(|r| r.split_once(':')) {
            if let Some(c) = self.commit_of(c) {
                let before =
                    self.history.files.get(&c.id).and_then(|f| f.iter().find(|f| f.path == path)?.before.clone());
                let mut paths = vec![path.to_string()];
                paths.extend(before);
                self.show_patch(commit_patch(self.lang, c, paths), window, cx);
            }
        } else if id == "work:" {
            self.compare("HEAD".into(), None, vec![], window, cx);
        } else if id == "more:" {
            self.selected = None;
            self.load_history(self.history.count + PAGE, cx);
        } else {
            return false;
        }
        true
    }

    // ── 비교 ────────────────────────────────────────────────

    pub(super) fn show_commit(&mut self, c: Commit, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.show_patch(commit_patch(self.lang, c, path.into_iter().collect()), window, cx);
    }

    /// 두 지점을 견준다. `to`가 없으면 지금 작업 폴더다.
    pub(super) fn compare(
        &mut self,
        from: String,
        to: Option<String>,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let l = self.lang;
        let name = |r: &str| match r {
            "HEAD" => l.pick("마지막 커밋", "last commit").to_string(),
            r if r.len() >= 40 && r.bytes().all(|b| b.is_ascii_hexdigit()) => r[..8].to_string(),
            r => r.to_string(),
        };
        let from_name = name(&from);
        let to_name = to.as_deref().map(name).unwrap_or_else(|| l.pick("지금 코드", "current code").into());
        let what = match paths.as_slice() {
            [p] => format!("{}   ", p.rsplit('/').next().unwrap_or(p)),
            _ => String::new(),
        };
        let p = Patch {
            title: format!("{what}{from_name} → {to_name}"),
            commit: None,
            body: String::new(),
            from,
            from_name,
            to,
            to_name,
            paths,
            files: 0,
            state: None,
            cut: false,
            error: None,
            no: 0,
        };
        self.show_patch(p, window, cx);
    }

    fn show_patch(&mut self, p: Patch, window: &mut Window, cx: &mut Context<Self>) {
        self.autosave(cx);
        if self.settings.layout == Layout::Command {
            self.set_layout(Layout::Split, window, cx);
        }
        (self.notice, self.hint, self.undo) = (None, None, None);
        self.patch = Some(p);
        self.read_patch(cx);
        cx.notify();
    }

    /// 지금 코드와의 비교는 파일이 바뀔 때마다 따라간다.
    pub(super) fn follow_patch(&mut self, cx: &mut Context<Self>) {
        if self.patch.as_ref().is_some_and(|p| p.to.is_none()) {
            self.read_patch(cx);
        }
    }

    fn read_patch(&mut self, cx: &mut Context<Self>) {
        self.next_patch += 1;
        let no = self.next_patch;
        let (Some(root), Some(p)) = (self.root.clone(), &mut self.patch) else { return };
        p.no = no;
        let (from, to, paths) = (p.from.clone(), p.to.clone(), p.paths.clone());
        let id = p.commit.as_ref().map(|c| c.id.clone());
        let job = cx.background_executor().spawn(async move {
            let only: Vec<&str> = paths.iter().map(String::as_str).collect();
            let mut diff = history::compare(&root, &from, to.as_deref(), &only);
            // 작업 폴더와 견줄 때는 아직 추적하지 않는 새 파일도 보여준다.
            if to.is_none()
                && let Ok((text, _)) = &mut diff
            {
                // 새 파일마다 git을 부르므로 수를 제한한다.
                let mut left = 200;
                for c in git::changed(&root, "HEAD").unwrap_or_default() {
                    let new = left > 0
                        && c.status == git::FileStatus::Added
                        && !text.contains(&format!("+++ b/{}\n", c.path));
                    if new && (only.is_empty() || only.contains(&c.path.as_str())) {
                        left -= 1;
                        text.push_str(&git::patch(&root, "HEAD", &c.path, 4).unwrap_or_default());
                    }
                }
            }
            let files =
                diff.and_then(|(t, cut)| Ok((DiffFile::parse(&t).map_err(|e| git::Error::Said(e.to_string()))?, cut)));
            (files, id.map(|id| history::body(&root, &id)).unwrap_or_default())
        });
        cx.spawn(async move |this, cx| {
            let (files, body) = job.await;
            let _ = this.update(cx, |this, cx| {
                let mode = this.diff_mode();
                let Some(p) = this.patch.as_mut().filter(|p| p.no == no) else { return };
                p.body = body;
                match files {
                    Ok((f, cut)) => {
                        (p.files, p.cut, p.error) = (f.len(), cut, None);
                        match &p.state {
                            Some(d) => d.update(cx, |d, cx| d.set_files(f, cx)),
                            None => p.state = Some(cx.new(|cx| DiffState::new(f, cx).with_mode(mode))),
                        }
                    }
                    Err(e) => p.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn close_patch(&mut self, cx: &mut Context<Self>) {
        self.patch = None;
        cx.notify();
    }

    pub(super) fn diff_mode(&self) -> DiffMode {
        if self.settings.split_diff { DiffMode::Split } else { DiffMode::Unified }
    }

    pub(super) fn set_split_diff(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.split_diff = on;
        self.settings.save();
        let mode = self.diff_mode();
        let open =
            self.patch.iter().filter_map(|p| p.state.clone()).chain(self.codes.iter().filter_map(|c| c.diff.clone()));
        for d in open.collect::<Vec<_>>() {
            d.update(cx, |d, cx| d.set_mode(mode, cx));
        }
        cx.notify();
    }

    // ── 줄마다 마지막 커밋 ──────────────────────────────────

    pub(super) fn load_blame(&mut self, cx: &mut Context<Self>) {
        let (Some(root), Some(c)) = (self.root.clone(), self.active.map(|a| &self.codes[a])) else { return };
        if c.removed || c.blame.is_some() || self.repo().is_none() {
            return;
        }
        let path = c.path.clone();
        let same = (path.clone(), c.disk.clone());
        let job = cx.background_executor().spawn(async move { history::blame(&root, &path) });
        self.blame_task = Some(cx.spawn(async move |this, cx| {
            let Ok(b) = job.await else { return };
            let _ = this.update(cx, |this, cx| {
                if let Some(c) = this.codes.iter_mut().find(|c| c.path == same.0 && !c.removed && c.disk == same.1) {
                    c.blame = Some(Rc::new(b));
                    cx.notify();
                }
            });
        }));
    }

    /// 지금 파일에서 고른 메서드나 줄의 히스토리. 마지막 커밋에서의 줄로 바꿔 묻는다.
    pub(super) fn lines_history(&mut self, g: &Goto, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let (path, first, last) = (g.path.clone(), g.line, g.end_line);
        let job = cx.background_executor().spawn(async move {
            let one = [path];
            let old = git::contents(&root, "HEAD", &one).ok().and_then(|mut m| m.remove(&one[0])).unwrap_or_default();
            let new = beanlens_core::project::read_lossy(&root.join(&one[0])).unwrap_or_default();
            let mapped = |l: u32| debug::map_line(&new, &old, l);
            // 처음과 끝에서 가장 가까운, 마지막 커밋에도 있는 줄
            let start = (first..=last).find_map(mapped);
            let [path] = one;
            Some((path, start?, (first..=last).rev().find_map(mapped)?))
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = job.await;
            let _ = this.update_in(cx, |this, window, cx| match found {
                Some((path, start, end)) => {
                    let scope = Scope { path: Some(path), lines: Some((start, end)), rev: None };
                    this.show_history(scope, window, cx);
                }
                None => {
                    let why = this.t("아직 커밋하지 않은 코드입니다", "Not committed yet");
                    this.notice = Some(why.into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ── 커밋 ────────────────────────────────────────────────

    pub(super) fn open_commit_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.autosave(cx);
        let Some(root) = self.root.clone() else { return };
        if self.settings.layout == Layout::Command {
            self.set_layout(Layout::Split, window, cx);
        }
        let job = cx.background_executor().spawn(async move { to_commit(&root) });
        cx.spawn_in(window, async move |this, cx| {
            let found = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match found {
                    Ok((files, last)) => {
                        let hint = this.t("커밋 메시지", "Commit message").to_string();
                        let message = cx.new(|cx| TextareaState::new(window, cx).placeholder(hint));
                        message.update(cx, |m, cx| m.focus(window, cx));
                        let files = files.into_iter().map(|f| (f.path, nav::file_status(f.status), true)).collect();
                        let sheet = CommitSheet { files, message, amend: false, draft: String::new(), last };
                        this.sheet = Some(Sheet::Commit(sheet));
                    }
                    Err(e) => this.notice = Some(e.text(this.lang)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 커밋할 파일을 고르는 동안에도 파일이 바뀐다. 고른 것은 그대로 두고 목록만 맞춘다.
    pub(super) fn follow_commit_files(&mut self, cx: &mut Context<Self>) {
        let (Some(root), Some(Sheet::Commit(_))) = (self.root.clone(), &self.sheet) else { return };
        let job = cx.background_executor().spawn(async move { to_commit(&root) });
        cx.spawn(async move |this, cx| {
            let Ok((files, last)) = job.await else { return };
            let _ = this.update(cx, |this, cx| {
                let Some(Sheet::Commit(s)) = &mut this.sheet else { return };
                let off: HashSet<String> = s.files.iter().filter(|f| !f.2).map(|f| f.0.clone()).collect();
                let keep = |f: git::ChangedFile| {
                    let on = !off.contains(&f.path);
                    (f.path, nav::file_status(f.status), on)
                };
                (s.files, s.last) = (files.into_iter().map(keep).collect(), last);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_amend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Sheet::Commit(s)) = &mut self.sheet else { return };
        s.amend = !s.amend;
        let now = s.message.read(cx).value().to_string();
        let text = if s.amend {
            let text = if now.trim().is_empty() { s.last.clone() } else { now.clone() };
            s.draft = now;
            text
        } else {
            std::mem::take(&mut s.draft)
        };
        s.message.update(cx, |m, cx| m.set_value(text, window, cx));
        cx.notify();
    }

    pub(super) fn commit(&mut self, push: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.autosave(cx);
        let (Some(root), Some(state), Some(Sheet::Commit(s))) = (self.root.clone(), self.repo(), &self.sheet) else {
            return;
        };
        let message = s.message.read(cx).value().trim().to_string();
        let paths: Vec<String> = s.files.iter().filter(|f| f.2).map(|f| f.0.clone()).collect();
        if message.is_empty() || (paths.is_empty() && !s.amend) {
            return;
        }
        let dir = Settings::file().and_then(|f| Some(f.parent()?.join("run"))).unwrap_or_else(std::env::temp_dir);
        let plan = CommitPlan { message: &message, paths: &paths, amend: s.amend, push };
        match work::commit(&state, &plan, &dir) {
            Ok(steps) => {
                let title = message.lines().next().unwrap_or("").to_string();
                let done = match (self.lang, push) {
                    (Lang::Ko, false) => format!("커밋했습니다: {title}"),
                    (Lang::Ko, true) => format!("커밋하고 올렸습니다: {title}"),
                    (Lang::En, false) => format!("Committed: {title}"),
                    (Lang::En, true) => format!("Committed and pushed: {title}"),
                };
                self.sheet = None;
                self.run_git(self.t("커밋", "Commit").into(), root, steps, done, window, cx);
            }
            Err(e) => {
                self.notice = Some(e.to_string());
                cx.notify();
            }
        }
    }

    // ── 브랜치와 원격 ───────────────────────────────────────

    /// 터미널에서 실행한다. 훅의 출력과 로그인 물음이 그대로 보인다. 잘 끝나면 탭을 닫고 알린다.
    fn run_git(
        &mut self,
        title: String,
        root: PathBuf,
        steps: Vec<Vec<String>>,
        done: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let intro: String =
            steps.iter().map(|s| format!("$ {}\n", beanlens_core::run::command_line(&s_short(s)))).collect();
        let steps = steps.into_iter().map(|argv| Step { argv, cwd: root.clone(), ..Default::default() }).collect();
        let spec = JobSpec { title, cwd: root, steps, ..Default::default() };
        let id = self.submit(spec, Some(&intro), window, cx);
        self.git_jobs.insert(id, done);
    }

    /// 잘 끝난 git 작업을 정리한다.
    pub(super) fn finish_git_jobs(&mut self, cx: &mut Context<Self>) {
        let done: Vec<(JobId, bool)> = self
            .jobs
            .iter()
            .filter(|j| j.is_done())
            .filter(|j| self.git_jobs.contains_key(&j.id))
            .map(|j| (j.id, matches!(j.state, JobState::Done(End::Success))))
            .collect();
        for (id, ok) in done {
            let say = self.git_jobs.remove(&id);
            let (this, handle) = (cx.weak_entity(), self.window);
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if ok {
                            this.close_job(id, window, cx);
                            (this.notice, this.hint, this.undo) = (None, say, None);
                        }
                        this.after_git(window, cx);
                    });
                });
            });
        }
    }

    /// 저장소를 바꾼 뒤에 화면을 맞춘다.
    fn after_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending.git = true;
        self.pending.all = true;
        self.load(window, cx);
        cx.notify();
    }

    pub(super) fn push(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let (Some(root), Some(s)) = (self.root.clone(), self.repo()) {
            let done = self.t("올렸습니다", "Pushed").to_string();
            self.run_git(self.t("올리기", "Push").into(), root, vec![work::push(&s)], done, window, cx);
        }
    }

    pub(super) fn pull(&mut self, how: Pull, window: &mut Window, cx: &mut Context<Self>) {
        self.autosave(cx);
        if let Some(root) = self.root.clone() {
            let done = self.t("받았습니다", "Pulled").to_string();
            self.run_git(self.t("받기", "Pull").into(), root, vec![work::pull(how)], done, window, cx);
        }
    }

    pub(super) fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(root) = self.root.clone() {
            let done = self.t("원격의 새 커밋을 확인했습니다", "Fetched").to_string();
            self.run_git(self.t("원격 확인", "Fetch").into(), root, vec![work::fetch()], done, window, cx);
        }
    }

    /// 지난 커밋을 옮겨 오거나 거꾸로 되돌리는 커밋을 만든다. 커밋이 하나 생기므로 먼저 묻는다.
    pub(super) fn apply_commit(&mut self, c: &Commit, undo: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.autosave(cx);
        let Some(root) = self.root.clone() else { return };
        let l = self.lang;
        let branch = self.repo().and_then(|s| s.branch.clone()).unwrap_or_else(|| "HEAD".into());
        let (title, step, done, ask) = if undo {
            (
                l.pick("커밋 되돌리기", "Revert"),
                work::revert(&c.id),
                l.pick("되돌리는 커밋을 만들었습니다", "Reverted"),
                match l {
                    Lang::Ko => format!("{branch}에 이 커밋을 되돌리는 새 커밋을 만들까요?"),
                    Lang::En => format!("Create a commit on {branch} that undoes this one?"),
                },
            )
        } else {
            (
                l.pick("커밋 가져오기", "Cherry-pick"),
                work::pick(&c.id),
                l.pick("이 브랜치로 가져왔습니다", "Cherry-picked"),
                match l {
                    Lang::Ko => format!("이 커밋을 {branch}로 가져올까요?"),
                    Lang::En => format!("Cherry-pick this commit onto {branch}?"),
                },
            )
        };
        let done = format!("{done}: {}", c.subject);
        let detail = format!("{}  {}", c.short(), c.subject);
        let answer = window.prompt(
            PromptLevel::Info,
            &ask,
            Some(&detail),
            &[l.pick("커밋 만들기", "Create the commit"), l.pick("취소", "Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.run_git(title.into(), root, vec![step], done, window, cx);
                });
            }
        })
        .detach();
    }

    /// 화면을 막지 않고 한 가지 일을 한 뒤 결과를 알린다.
    fn quick_git(
        &mut self,
        done: String,
        f: impl FnOnce(&std::path::Path) -> Result<(), git::Error> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.autosave(cx);
        let Some(root) = self.root.clone() else { return };
        let job = cx.background_executor().spawn(async move { f(&root) });
        cx.spawn_in(window, async move |this, cx| {
            let r = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                (this.notice, this.hint, this.undo) = (None, None, None);
                match r {
                    Ok(()) => this.hint = Some(done),
                    Err(e) => this.notice = Some(e.text(this.lang)),
                }
                this.after_git(window, cx);
            });
        })
        .detach();
    }

    pub(super) fn switch_branch(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.repo() else { return };
        let done = match self.lang {
            Lang::Ko => format!("브랜치를 옮겼습니다: {name}"),
            Lang::En => format!("Switched to {name}"),
        };
        self.quick_git(done, move |r| work::switch(r, &s, &name), window, cx);
    }

    pub(super) fn open_branch_sheet(&mut self, from: Option<Commit>, window: &mut Window, cx: &mut Context<Self>) {
        let hint = self.t("feat/order-cancel", "feat/order-cancel").to_string();
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        name.update(cx, |n, cx| n.focus(window, cx));
        cx.subscribe_in(&name, window, |this, _, e: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = e {
                this.create_branch(window, cx);
            }
        })
        .detach();
        self.sheet = Some(Sheet::Branch(BranchSheet { name, from, error: None }));
        cx.notify();
    }

    pub(super) fn create_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let Some(Sheet::Branch(b)) = &mut self.sheet else { return };
        let name = b.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let (from, new) = (b.from.as_ref().map(|c| c.id.clone()), name.clone());
        let job = cx.background_executor().spawn(async move { work::create(&root, &new, from.as_deref()) });
        cx.spawn_in(window, async move |this, cx| {
            let made = job.await;
            let _ = this.update_in(cx, |this, window, cx| match (made, &mut this.sheet) {
                (Ok(()), _) => {
                    this.sheet = None;
                    this.notice = None;
                    this.hint = Some(match this.lang {
                        Lang::Ko => format!("새 브랜치를 만들고 옮겼습니다: {name}"),
                        Lang::En => format!("Created and switched to {name}"),
                    });
                    this.after_git(window, cx);
                }
                (Err(e), Some(Sheet::Branch(b))) => {
                    b.error = Some(e);
                    cx.notify();
                }
                (Err(_), _) => {}
            });
        })
        .detach();
    }

    pub(super) fn stash(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let done = if back {
            self.t("치워 둔 변경을 되살렸습니다", "Restored the stashed changes")
        } else {
            self.t("변경을 치워 두었습니다 (stash)", "Stashed")
        };
        let f = if back { work::unstash } else { work::stash };
        self.quick_git(done.to_string(), f, window, cx);
    }
}

/// 커밋할 수 있는 파일과 마지막 커밋의 메시지
fn to_commit(root: &std::path::Path) -> Result<(Vec<git::ChangedFile>, String), git::Error> {
    Ok((git::changed(root, "HEAD")?, work::last_message(root)))
}

/// 화면에 보일 명령. 프로그램의 자리와 임시 파일의 이름은 뺀다.
fn s_short(argv: &[String]) -> Vec<String> {
    let mut v: Vec<String> = vec!["git".into()];
    v.extend(argv.iter().skip(1).filter(|a| *a != "--literal-pathspecs" && !a.starts_with("--pathspec")).cloned());
    v
}

fn commit_patch(l: Lang, c: Commit, paths: Vec<String>) -> Patch {
    Patch {
        title: c.subject.clone(),
        body: String::new(),
        from: c.before(),
        from_name: l.pick("바뀌기 전", "Before").into(),
        to: Some(c.id.clone()),
        to_name: l.pick("이 커밋", "This commit").into(),
        commit: Some(c),
        paths,
        files: 0,
        state: None,
        cut: false,
        error: None,
        no: 0,
    }
}
