//! 떠 있는 서버를 끄지 않고 고친 것으로 바꾼다.

use super::debug::{fill_of, step_of};
use super::*;
use beanlens_core::run::Live;
use beanlens_core::run::server::Update;
use beanlens_debug::{Command, Refused};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::SystemTime;

/// 띄운 서버 하나
pub struct Served {
    pub live: Live,
    /// 요청에 답하기 시작했다. 그 전에는 처음 빌드가 끝나지 않았을 수 있다
    pub up: bool,
    /// 서버가 읽은 클래스
    classes: Option<Classes>,
    /// 마지막으로 띄우거나 반영한 때
    since: SystemTime,
    /// 처음 빌드할 때의 콘솔 인코딩
    code_page: Option<u32>,
}

impl Served {
    pub fn new(live: Live, code_page: Option<u32>) -> Self {
        Self { live, up: false, classes: None, since: SystemTime::now(), code_page }
    }
}

/// 반영하고 있는 것
pub struct Updating {
    server: JobId,
    /// 빌드하는 작업
    build: Option<JobId>,
    action: Update,
    /// 바꿔 끼워 달라고 보내고 답을 기다릴 때, 새 클래스
    sent: Option<Classes>,
}

/// class 파일마다 내용의 요약, 자바가 부르는 이름, 톰캣이 그 폴더를 그대로 읽는지
type Classes = HashMap<PathBuf, (u64, String, bool)>;

fn classes(watch: &[(PathBuf, bool)]) -> Classes {
    let mut all = Classes::new();
    for (root, served) in watch {
        let mut dirs = vec![root.clone()];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                    continue;
                }
                let Some(rest) = p.strip_prefix(root).ok().filter(|r| r.extension().is_some_and(|x| x == "class"))
                else {
                    continue;
                };
                let name = rest.with_extension("").to_string_lossy().replace(['/', '\\'], ".");
                let Ok(data) = std::fs::read(&p) else { continue };
                let mut h = DefaultHasher::new();
                data.hash(&mut h);
                all.insert(p, (h.finish(), name, *served));
            }
        }
    }
    all
}

/// 달라진 클래스의 이름과 내용. 참은 새로 읽게 하려면 다시 올려야 하는 것이 있다는 뜻이다.
fn changed(before: &Classes, after: &Classes) -> (Vec<(String, Vec<u8>)>, bool) {
    let mut all = vec![];
    let mut jar = false;
    for (p, (hash, name, served)) in after {
        let old = before.get(p).map(|c| c.0);
        if old == Some(*hash) {
            continue;
        }
        // 다른 모듈의 것은 jar로 붙어 있어, 아직 읽지 않은 것은 옛 jar에서 읽는다.
        jar |= !served;
        // 새 클래스는 처음 쓸 때 읽는다. 바꿔 끼울 것이 없다.
        if old.is_some()
            && let Ok(data) = std::fs::read(p)
        {
            all.push((name.clone(), data));
        }
    }
    (all, jar)
}

/// `since` 뒤에 고친 파일이 있는가
fn edited(root: &std::path::Path, files: &[String], since: SystemTime) -> bool {
    files.iter().any(|f| std::fs::metadata(root.join(f)).and_then(|m| m.modified()).is_ok_and(|t| t > since))
}

impl Workspace {
    /// 서버가 요청에 답할 때까지 기다린다. `open`이 있으면 그때 브라우저로 연다.
    pub(super) fn wait_until_up(&mut self, id: JobId, url: String, open: Option<String>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut first = true;
            loop {
                let asked = url.clone();
                let answered = cx.background_executor().spawn(async move { answers(&asked) }).await;
                if answered {
                    let _ = this.update(cx, |this, cx| {
                        // 띄우자마자 답하는 것은 다른 서버다.
                        if let Some(open) = open.filter(|_| !first) {
                            cx.open_url(&open);
                        }
                        this.server_is_up(id, cx);
                    });
                    return;
                }
                first = false;
                cx.background_executor().timer(Duration::from_millis(700)).await;
                let alive = this.update(cx, |t, _| t.jobs.iter().any(|j| j.id == id && !j.is_done()));
                if !alive.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn server_is_up(&mut self, id: JobId, cx: &mut Context<Self>) {
        let Some(s) = self.served.get_mut(&id) else { return };
        s.up = true;
        cx.notify();
        let watch = s.live.watch.clone();
        let read = cx.background_executor().spawn(async move { classes(&watch) });
        cx.spawn(async move |this, cx| {
            let all = read.await;
            let _ = this.update(cx, |this, _| {
                if let Some(s) = this.served.get_mut(&id) {
                    s.classes.get_or_insert(all);
                }
            });
        })
        .detach();
    }

    /// 지금 고른 구성의 서버
    pub(super) fn served_now(&self) -> Option<(JobId, &Served)> {
        let id = self.config_job()?;
        self.served.get(&id).map(|s| (id, s))
    }

    pub(super) fn update_selected(&mut self, _: &UpdateServer, window: &mut Window, cx: &mut Context<Self>) {
        self.update_server(None, window, cx);
    }

    /// `asked`가 없으면 구성에 정한 것을 한다.
    pub(super) fn update_server(&mut self, asked: Option<Update>, window: &mut Window, cx: &mut Context<Self>) {
        let debugger = self.debug.as_ref().filter(|d| d.connected).and_then(|d| d.job);
        let Some((id, s)) = self.served_now() else { return };
        let mut action = asked.unwrap_or(s.live.update);
        // war로 올린 것은 화면 파일만 바꿀 길이 없고, 클래스는 디버거로만 바꿔 끼운다.
        let swaps = action == Update::Classes && debugger == Some(id);
        if s.live.packed && matches!(action, Update::Resources | Update::Classes) && !swaps {
            action = Update::Redeploy;
        }
        match action {
            Update::Nothing => return,
            Update::Restart => return self.run_again(id, window, cx),
            _ => {}
        }
        if !s.up {
            let why = self.t("서버가 다 뜬 뒤에 업데이트할 수 있습니다", "Update once the server has started");
            self.notice = Some(why.into());
            return cx.notify();
        }
        if self.updating.is_some() {
            return;
        }
        let live = s.live.clone();
        let unread = s.classes.is_none();
        self.autosave(cx);
        if let Some(s) = self.served.get_mut(&id) {
            s.since = SystemTime::now();
        }
        self.updating = Some(Updating { server: id, build: None, action, sent: None });
        self.notice = None;
        self.hint = Some(self.t("업데이트하는 중…", "Updating…").into());
        cx.notify();
        let watch = live.watch.clone();
        let before = cx.background_executor().spawn(async move { unread.then(|| classes(&watch)) });
        cx.spawn_in(window, async move |this, cx| {
            let before = before.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let (Some(b), Some(s)) = (before, this.served.get_mut(&id)) {
                    s.classes.get_or_insert(b);
                }
                let steps = match action {
                    Update::Resources => &live.resources,
                    Update::Classes => &live.classes,
                    _ => &live.redeploy,
                };
                if steps.is_empty() {
                    return this.apply_update(cx);
                }
                this.build_for_update(steps.iter().map(step_of).collect(), window, cx);
            });
        })
        .detach();
    }

    /// 보고 있는 화면을 뺏지 않고 뒤에서 빌드한다. 실패하면 그때 보여준다.
    fn build_for_update(&mut self, steps: Vec<beanlens_run::Step>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(old) = self.update_tab.take() {
            self.close_job(old, window, cx);
        }
        let Some(u) = &self.updating else { return };
        let Some(name) = self.jobs.iter().find(|j| j.id == u.server).map(|j| j.title.clone()) else {
            self.updating = None;
            return;
        };
        let title = format!("{} · {name}", self.t("업데이트", "Update"));
        let cwd = steps.first().map(|s| s.cwd.clone()).unwrap_or_default();
        let code_page = self.served.get(&u.server).and_then(|s| s.code_page);
        let spec = JobSpec { title, cwd, steps, code_page, ..Default::default() };
        let id = self.add_job(spec, None, cx);
        if let Some(u) = &mut self.updating {
            u.build = Some(id);
        }
        self.update_tab = Some(id);
        self.follow_jobs(cx);
    }

    /// 작업의 상태가 달라질 때마다 부른다.
    pub(super) fn follow_update(&mut self, cx: &mut Context<Self>) {
        let jobs = &self.jobs;
        self.served.retain(|id, _| jobs.iter().any(|j| j.id == *id && !j.is_done()));
        let Some(u) = &self.updating else { return };
        let build = u.build.and_then(|b| self.jobs.iter().find(|j| j.id == b));
        if !self.served.contains_key(&u.server) {
            let stop = build.map(|j| j.id);
            self.updating = None;
            stop.into_iter().for_each(|b| self.sup.stop(b));
            return;
        }
        if u.sent.is_some() {
            return;
        }
        let Some(j) = build else { return };
        match &j.state {
            JobState::Done(End::Success) => {
                let done = j.id;
                self.sup.remove(done);
                self.terms.remove(&done);
                self.update_tab = None;
                if self.job == Some(done) {
                    self.job = Some(u.server);
                }
                self.updating.as_mut().into_iter().for_each(|u| u.build = None);
                self.read_jobs();
                self.apply_update(cx);
            }
            JobState::Done(_) => {
                self.job = Some(j.id);
                let why = self.t("빌드하지 못해 업데이트하지 않았습니다", "Not updated: the build failed");
                self.warned(why.into(), cx);
            }
            _ => {}
        }
    }

    /// 빌드가 끝났다.
    fn apply_update(&mut self, cx: &mut Context<Self>) {
        let Some(u) = &self.updating else { return };
        let (id, action) = (u.server, u.action);
        let Some(s) = self.served.get(&id) else {
            self.updating = None;
            return;
        };
        if action == Update::Resources {
            return self.updated(self.t("화면과 설정 파일을 반영했습니다", "Resources updated").into(), cx);
        }
        let watch = s.live.watch.clone();
        let fill: Vec<_> = if action == Update::Redeploy { s.live.fill.iter().map(fill_of).collect() } else { vec![] };
        // 새 것을 읽기 시작하면 중단점의 줄도 새 소스의 것이어야 한다.
        if action == Update::Redeploy {
            self.breakpoints_match_the_source(cx);
        }
        let work = cx.background_executor().spawn(async move {
            fill.iter().try_for_each(beanlens_run::redeploy)?;
            Ok::<_, String>(classes(&watch))
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| match done {
                Ok(after) if action == Update::Redeploy => {
                    if let Some(s) = this.served.get_mut(&id) {
                        s.classes = Some(after);
                    }
                    let said = this.t("다시 올렸습니다. 결과는 톰캣 로그에 나옵니다", "Redeployed. See the Tomcat log");
                    this.updated(said.into(), cx);
                }
                Ok(after) => this.swap(id, after, cx),
                Err(e) => {
                    let why = this.t("다시 올리지 못했습니다", "Could not redeploy");
                    this.warned(format!("{why}: {e}"), cx);
                }
            });
        })
        .detach();
    }

    fn swap(&mut self, id: JobId, after: Classes, cx: &mut Context<Self>) {
        let Some(before) = self.served.get(&id).and_then(|s| s.classes.as_ref()) else {
            return self.updated(self.t("컴파일했습니다", "Compiled").into(), cx);
        };
        let (new, jar) = changed(before, &after);
        let redeploy = self.t(
            "다른 모듈의 클래스는 다시 배포해야 모두 바뀝니다",
            "Redeploy to pick up all of another module's classes",
        );
        if new.is_empty() {
            let mut said = self
                .t("바뀐 클래스가 없습니다. 화면과 설정 파일은 반영했습니다", "No class changed. Resources are updated")
                .to_string();
            if jar {
                said = format!("{said}. {redeploy}");
            }
            if let Some(s) = self.served.get_mut(&id) {
                s.classes = Some(after);
            }
            return self.updated(said, cx);
        }
        let Some(d) = self.debug.as_ref().filter(|d| d.connected && d.job == Some(id)) else {
            let said = self.t(
                "컴파일했습니다. 클래스는 디버그로 띄운 서버에서만 바로 바뀝니다. 지금 서버에는 재배포하세요",
                "Compiled. Classes change in place only on a server started with Debug. Redeploy this one",
            );
            return self.warned(said.into(), cx);
        };
        d.d.send(Command::Redefine(new));
        if let Some(u) = &mut self.updating {
            u.sent = Some(after);
        }
    }

    pub(super) fn on_redefined(&mut self, r: std::result::Result<usize, Refused>, cx: &mut Context<Self>) {
        let Some(u) = self.updating.take() else { return };
        match r {
            Ok(n) => {
                if let Some(s) = self.served.get_mut(&u.server) {
                    s.classes = u.sent;
                }
                self.breakpoints_match_the_source(cx);
                let said = format!("{} ({n})", self.t("클래스를 바꿔 끼웠습니다", "Classes swapped in"));
                self.updated(said, cx);
            }
            Err(Refused::Shape) => {
                let why = self.t(
                    "메서드나 필드가 달라져 바꿔 끼울 수 없습니다. 재배포하세요",
                    "Methods or fields changed, so they cannot be swapped in. Redeploy",
                );
                self.warned(why.into(), cx);
            }
            Err(Refused::Other(e)) => {
                let why = self.t("바꿔 끼우지 못했습니다", "Could not swap classes");
                self.warned(format!("{why}: {e}"), cx);
            }
        }
    }

    fn updated(&mut self, said: String, cx: &mut Context<Self>) {
        self.updating = None;
        self.hint = Some(said);
        cx.notify();
    }

    /// 손을 더 써야 반영되는 것
    fn warned(&mut self, why: String, cx: &mut Context<Self>) {
        self.updating = None;
        self.hint = None;
        self.notice = Some(why);
        cx.notify();
    }

    /// 창을 벗어날 때. 고친 것이 있을 때만 한다.
    pub(super) fn update_on_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, s)) = self.served_now() else { return };
        let action = s.live.leave;
        if action == Update::Nothing || !s.up || self.updating.is_some() {
            return;
        }
        let since = s.since;
        let Some(m) = self.model.clone() else { return };
        let look = cx.background_executor().spawn(async move {
            let p = &m.project;
            let sources: Vec<String> = p.files.iter().map(|f| f.path.clone()).collect();
            edited(&p.root, &sources, since) || edited(&p.root, &p.others, since)
        });
        cx.spawn_in(window, async move |this, cx| {
            if look.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.served_now().is_some_and(|(now, _)| now == id) {
                        this.update_server(Some(action), window, cx);
                    }
                });
            }
        })
        .detach();
    }
}

/// 주소의 서버가 요청에 답하는지. 톰캣은 다 뜨기 전에도 접속은 받는다.
pub(super) fn answers(url: &str) -> bool {
    use std::io::{Read as _, Write as _};
    use std::net::{TcpStream, ToSocketAddrs as _};
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let (at, path) = rest.split_once('/').unwrap_or((rest, ""));
    let usual = if scheme == "https" { 443 } else { 80 };
    let at = if at.contains(':') { at.to_string() } else { format!("{at}:{usual}") };
    let wait = Duration::from_secs(2);
    let Some(mut s) =
        at.to_socket_addrs().ok().and_then(|mut a| a.find_map(|a| TcpStream::connect_timeout(&a, wait).ok()))
    else {
        return false;
    };
    // https는 접속되는 것까지만 본다.
    if scheme == "https" {
        return true;
    }
    let ask = format!("GET /{path} HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n");
    let mut first = [0; 5];
    s.set_read_timeout(Some(wait)).is_ok()
        && s.write_all(ask.as_bytes()).is_ok()
        && s.read_exact(&mut first).is_ok()
        && first == *b"HTTP/"
}

#[cfg(test)]
mod tests {
    use super::{changed, classes};
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;

    #[test]
    fn only_classes_that_differ_are_swapped() {
        let d = tempfile::tempdir().unwrap();
        let (own, lib) = (d.path().join("web"), d.path().join("lib"));
        let write = |p: std::path::PathBuf, s: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, s).unwrap();
        };
        write(own.join("com/shop/A.class"), "1");
        write(own.join("com/shop/B$In.class"), "1");
        write(own.join("com/shop/app.properties"), "1");
        let watch = [(own.clone(), true), (lib.clone(), false)];
        let before = classes(&watch);
        assert_eq!(before.len(), 2);
        write(own.join("com/shop/B$In.class"), "2");
        write(own.join("com/shop/New.class"), "1");
        let (new, jar) = changed(&before, &classes(&watch));
        assert_eq!(
            (new, jar),
            (vec![("com.shop.B$In".to_string(), b"2".to_vec())], false),
            "새 클래스는 보내지 않는다"
        );
        write(lib.join("com/shop/L.class"), "1");
        assert!(changed(&before, &classes(&watch)).1, "다른 모듈의 것이 바뀌면 알린다");
    }

    #[test]
    fn the_server_is_up_when_it_answers_not_when_it_accepts() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/shop/", server.local_addr().unwrap());
        let serve = std::thread::spawn(move || {
            // 처음 것은 답 없이 끊는다. 다 뜨기 전의 톰캣처럼.
            drop(server.accept().unwrap());
            let mut s = server.accept().unwrap().0;
            let mut asked = [0; 14];
            s.read_exact(&mut asked).unwrap();
            s.write_all(b"HTTP/1.1 404 Not Found\r\n\r\n").unwrap();
            asked
        });
        assert!(!super::answers(&url));
        assert!(super::answers(&url));
        assert_eq!(&serve.join().unwrap(), b"GET /shop/ HTT");
    }
}
