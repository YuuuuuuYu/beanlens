//! 작업을 가진 스레드. 부탁을 받거나 때가 되면 프로세스를 훑고, 끝난 작업의 자손까지 정리한다.

#[cfg(windows)]
use crate::ShellKind;
use crate::command::{self, StartError};
use crate::{Ask, Board, End, Event, JobId, JobSpec, JobState, OnEvent, agent};
use portable_pty::{Child, MasterPty, PtySize, native_pty_system};
#[cfg(windows)]
use portable_pty::{CommandBuilder, SlavePty};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, Signal, System, UpdateKind};

/// 종료 신호를 보낸 뒤 강제로 끝내기까지 기다리는 시간. Windows에는 부드러운 신호가 없어 기다릴 것도 없다
const GRACE: Duration = Duration::from_secs(if cfg!(windows) { 0 } else { 3 });

/// 프로세스를 훑는 간격. 정리하는 동안에는 끝난 것을 바로 알아야 한다
const PACE: Duration = Duration::from_secs(1);
const ENDING_PACE: Duration = Duration::from_millis(40);

/// 작업이 띄운 프로세스에 남기는 표식. 부모와 연결을 끊은 데몬(예: Gradle)도 이것으로 찾는다.
const MARK: &str = "BEANLENS_JOB";

fn mark(id: JobId) -> String {
    format!("{}-{id}", std::process::id())
}

/// 가짜 터미널에서 도는 프로그램 하나
struct Running {
    child: Box<dyn Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
    /// 쓰는 일은 따로 한다. 프로그램이 읽지 않으면 커널의 버퍼가 차서 기다리게 된다
    input: Sender<Vec<u8>>,
    /// 같은 콘솔에서 `cls`를 부를 때 쓴다
    #[cfg(windows)]
    slave: Box<dyn SlavePty + Send>,
}

/// 끝내기로 한 작업
struct Ending {
    end: End,
    kill_at: Instant,
    exit_seen: bool,
}

/// 떠 있는 작업. 끝난 작업은 여기에 없다
struct Job {
    id: JobId,
    spec: JobSpec,
    run: Running,
    /// 실행 중인 단계
    step: usize,
    /// 한 번이라도 본 자손. 시작 시각을 함께 두어 번호가 재사용된 다른 프로세스를 건드리지 않는다.
    seen: HashMap<Pid, u64>,
    ending: Option<Ending>,
    started: Instant,
    /// 유닉스 시각(초). 프로세스 시작 시각과 견주기 위한 값
    started_at: u64,
    memory: u64,
    /// 적은 명령이 에이전트를 부르는가
    named: bool,
    agent: bool,
}

pub(crate) struct Worker {
    jobs: Vec<Job>,
    sys: System,
    /// 표식이 있는지 이미 살펴본 프로세스
    checked: HashSet<(Pid, u64)>,
    board: Board,
    on: OnEvent,
    ask: Sender<Ask>,
}

impl Worker {
    pub(crate) fn new(board: Board, on: OnEvent, ask: Sender<Ask>) -> Self {
        Self { jobs: vec![], sys: System::new(), checked: HashSet::new(), board, on, ask }
    }

    /// 떠 있는 작업이 없으면 부탁이 올 때까지 잔다.
    pub(crate) fn run(mut self, asked: &Receiver<Ask>) {
        let mut due = Instant::now();
        loop {
            let got = if self.jobs.is_empty() {
                asked.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                asked.recv_timeout(due.saturating_duration_since(Instant::now()))
            };
            let look = match got {
                Ok(Ask::Quit) | Err(RecvTimeoutError::Disconnected) => return self.shutdown(),
                Ok(a) => self.answer(a),
                Err(RecvTimeoutError::Timeout) => true,
            };
            if look {
                self.look();
                let ending = self.jobs.iter().any(|j| j.ending.is_some());
                due = Instant::now() + if ending { ENDING_PACE } else { PACE };
            }
        }
    }

    fn job(&mut self, id: JobId) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|j| j.id == id)
    }

    /// 부탁을 들어준다. 바로 훑어봐야 하면 참.
    fn answer(&mut self, a: Ask) -> bool {
        match a {
            Ask::Start(id, spec) => self.start(id, *spec),
            Ask::Stop(id) => {
                self.refresh();
                let sys = &self.sys;
                if let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) {
                    match &mut j.ending {
                        Some(e) => e.kill_at = Instant::now(),
                        None => j.end(sys, End::Stopped),
                    }
                }
            }
            Ask::Write(id, b) => {
                if let Some(j) = self.job(id) {
                    let _ = j.run.input.send(b);
                }
                return false;
            }
            Ask::Clear(id) => {
                if let Some(j) = self.job(id) {
                    j.clear();
                }
                return false;
            }
            Ask::Resize(id, rows, cols) => {
                if let Some(j) = self.job(id) {
                    (j.spec.rows, j.spec.cols) = (rows, cols);
                    let _ = j.run.master.resize(size(rows, cols));
                }
                return false;
            }
            Ask::Look | Ask::Quit => {}
        }
        true
    }

    fn start(&mut self, id: JobId, spec: JobSpec) {
        match spawn(&spec, 0, id, &self.on, &self.ask) {
            Ok(run) => {
                // 초 단위로 잘리므로 조금 여유를 둔다.
                let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let named = agent::is_agent(&spec.command);
                self.jobs.push(Job {
                    id,
                    named,
                    agent: named,
                    spec,
                    run,
                    step: 0,
                    seen: HashMap::new(),
                    ending: None,
                    started: Instant::now(),
                    started_at: now.saturating_sub(2),
                    memory: 0,
                });
            }
            Err(e) => self.tell(id, |i| i.state = JobState::Done(End::CouldNotStart(e))),
        }
    }

    fn tell(&self, id: JobId, f: impl FnOnce(&mut crate::JobInfo)) {
        if let Some(i) = self.board.lock().iter_mut().find(|i| i.id == id) {
            f(i);
        }
    }

    /// 프로세스를 훑어 끝난 작업을 치우고, 달라진 것을 알린다.
    fn look(&mut self) {
        if !self.jobs.is_empty() {
            self.refresh();
        }
        let mut over = vec![];
        let (sys, on, ask) = (&self.sys, &self.on, &self.ask);
        self.jobs.retain_mut(|j| match j.check(sys, on, ask) {
            Some(end) => {
                over.push((j.id, end, j.started.elapsed(), j.named));
                false
            }
            None => true,
        });
        for (id, end, took, named) in over {
            self.tell(id, |i| {
                (i.state, i.elapsed) = (JobState::Done(end), took);
                (i.agent, i.memory, i.processes) = (named, 0, 0);
            });
        }
        for j in &self.jobs {
            self.tell(j.id, |i| {
                i.state = if j.ending.is_some() { JobState::Ending } else { JobState::Running };
                (i.agent, i.memory, i.processes) = (j.agent, j.memory, j.seen.len());
                i.elapsed = j.started.elapsed();
            });
        }
        (self.on)(Event::Changed);
    }

    fn refresh(&mut self) {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory().without_tasks().with_exe(UpdateKind::Never),
        );
        // 부모를 따라가며 자손을 찾는다. 한 번 본 자손은 부모가 바뀌어도(데몬) 놓치지 않는다.
        let mut kids: HashMap<Pid, Vec<Pid>> = HashMap::new();
        for (pid, p) in self.sys.processes() {
            // Windows는 부모가 끝나도 부모의 번호를 그대로 둔다. 그 번호를 우리 작업이 물려받으면
            // 상관없는 프로세스가 자식으로 보인다. 부모보다 먼저 태어난 자식은 없다.
            let real = |pp: &Pid| self.sys.process(*pp).is_none_or(|x| x.start_time() <= p.start_time());
            if let Some(pp) = p.parent().filter(real) {
                kids.entry(pp).or_default().push(*pid);
            }
        }
        self.find_detached();
        for j in &mut self.jobs {
            j.follow(&self.sys, &kids);
        }
    }

    /// 부모와 연결이 끊긴 프로세스를 표식으로 찾는다. 새로 생긴 프로세스만 한 번씩 살펴본다.
    fn find_detached(&mut self) {
        let Some(first) = self.jobs.iter().map(|j| j.started_at).min() else { return };
        let procs = self.sys.processes();
        self.checked.retain(|(pid, t)| procs.get(pid).is_some_and(|p| p.start_time() == *t));
        let fresh: Vec<Pid> = procs
            .iter()
            .filter(|(pid, p)| p.start_time() >= first && !self.checked.contains(&(**pid, p.start_time())))
            .map(|(pid, _)| *pid)
            .collect();
        if fresh.is_empty() {
            return;
        }
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&fresh),
            false,
            ProcessRefreshKind::nothing().without_tasks().with_environ(UpdateKind::Always).with_cmd(UpdateKind::Always),
        );
        for pid in fresh {
            let Some(p) = self.sys.process(pid) else { continue };
            // 막 생겨 아직 실행 파일로 바뀌지 않은 프로세스는 다음에 다시 본다.
            if p.environ().is_empty() {
                continue;
            }
            self.checked.insert((pid, p.start_time()));
            let found = p.environ().iter().find_map(|e| e.to_str()?.strip_prefix(MARK)?.strip_prefix('='));
            if let Some(j) = found.and_then(|m| self.jobs.iter_mut().find(|j| mark(j.id) == m)) {
                j.seen.insert(pid, p.start_time());
            }
        }
    }

    fn shutdown(mut self) {
        self.refresh();
        for j in self.jobs.iter_mut().filter(|j| j.ending.is_none()) {
            j.end(&self.sys, End::Stopped);
        }
        let limit = Instant::now() + GRACE + Duration::from_secs(2);
        while !self.jobs.is_empty() && Instant::now() < limit {
            std::thread::sleep(ENDING_PACE);
            self.look();
        }
    }
}

impl Job {
    /// 자손과 그 메모리를 다시 센다.
    fn follow(&mut self, sys: &System, kids: &HashMap<Pid, Vec<Pid>>) {
        let alive = |pid: Pid| sys.process(pid).filter(|p| p.status() != ProcessStatus::Zombie);
        self.seen.retain(|pid, t| alive(*pid).is_some_and(|p| p.start_time() == *t));
        let mut work: Vec<Pid> = self.seen.keys().copied().collect();
        work.extend(self.run.child.process_id().map(Pid::from_u32));
        while let Some(pid) = work.pop() {
            if let Some(p) = alive(pid) {
                self.seen.insert(pid, p.start_time());
            }
            work.extend(kids.get(&pid).into_iter().flatten().filter(|k| !self.seen.contains_key(k)));
        }
        let procs = || self.seen.keys().filter_map(|p| sys.process(*p));
        self.memory = procs().map(|p| p.memory()).sum();
        self.agent = self.named || procs().any(|p| agent::is_agent_process(p.name(), p.cmd()));
    }

    /// 끝났으면 어떻게 끝났는지 돌려준다.
    fn check(&mut self, sys: &System, on: &OnEvent, ask: &Sender<Ask>) -> Option<End> {
        let exited = self.run.child.try_wait().ok().flatten();
        if let Some(e) = &mut self.ending {
            // 끝나기 직전에 띄운 데몬을 놓치지 않도록, 종료를 확인한 다음 한 번 더 훑고 나서 마친다.
            if exited.is_some() && self.seen.is_empty() && std::mem::replace(&mut e.exit_seen, true) {
                return Some(e.end.clone());
            }
            if Instant::now() >= e.kill_at {
                self.signal(sys, Signal::Kill);
            }
            return None;
        }
        let s = exited?;
        let next = self.step + 1;
        if !s.success() {
            self.end(sys, End::Failed(s.exit_code()));
        } else if next < self.spec.steps.len() {
            // 앞 단계가 남긴 데몬(`seen`)도 끝까지 책임진다.
            match spawn(&self.spec, next, self.id, on, ask) {
                Ok(run) => (self.run, self.step) = (run, next),
                Err(e) => self.end(sys, End::CouldNotStart(e)),
            }
        } else {
            self.end(sys, End::Success);
        }
        None
    }

    fn end(&mut self, sys: &System, end: End) {
        self.signal(sys, Signal::Term);
        self.ending = Some(Ending { end, kill_at: Instant::now() + GRACE, exit_seen: false });
    }

    /// 자손부터 보낸다. Windows에는 신호가 없으므로 바로 끝낸다.
    fn signal(&self, sys: &System, s: Signal) {
        let root = self.run.child.process_id().map(Pid::from_u32);
        let mut pids: Vec<Pid> = self.seen.keys().copied().collect();
        pids.sort_by_key(|p| Some(*p) == root);
        for pid in pids {
            let Some(p) = sys.process(pid).filter(|p| self.seen.get(&pid) == Some(&p.start_time())) else { continue };
            #[cfg(windows)]
            kill(p.pid());
            #[cfg(not(windows))]
            if p.kill_with(s).is_none() {
                p.kill();
            }
        }
        // 대화형 셸은 TERM을 무시한다. HUP은 터미널이 닫혔다는 뜻이라 받아들인다.
        if s == Signal::Term
            && let Some(p) = root.and_then(|p| sys.process(p))
        {
            p.kill_with(Signal::Hangup);
        }
    }

    #[cfg(windows)]
    fn clear(&mut self) {
        // 입력을 기다리는 셸이면 직접 지우게 해야 프롬프트가 다시 나온다. 치던 글은 앞뒤로 지우고 부른다.
        if self.spec.command.is_empty() && self.spec.steps.is_empty() && self.seen.len() <= 1 {
            // cmd와 PowerShell은 Ctrl+End, Ctrl+Home이 줄의 뒤와 앞을 지운다. bash는 Ctrl+E, Ctrl+U다.
            let kind = self.spec.shell.clone().unwrap_or_else(crate::shell::system).kind;
            let keys: &[u8] = match kind {
                ShellKind::Cmd | ShellKind::PowerShell => b"\x1b[1;5F\x1b[1;5Hcls\r",
                ShellKind::Posix | ShellKind::Wsl => b"\x05\x15clear\r",
            };
            let _ = self.run.input.send(keys.to_vec());
        } else {
            let mut c = CommandBuilder::new("cmd.exe");
            c.args(["/D", "/C", "cls"]);
            let _ = self.run.slave.spawn_command(c);
        }
    }

    /// 콘솔이 따로 기억하는 화면은 Windows에만 있다.
    #[cfg(not(windows))]
    fn clear(&mut self) {}
}

/// 프로세스 하나를 바로 끝낸다. sysinfo는 하나마다 `taskkill.exe`를 띄우고 끝나기를 기다려서, 자식이 많은
/// 에이전트를 멈추면 그동안 화면이 굳는다.
#[cfg(windows)]
#[allow(unsafe_code)]
fn kill(pid: Pid) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    // SAFETY: 연 핸들은 여기서만 쓰고 닫는다.
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid.as_u32());
        if !h.is_null() {
            TerminateProcess(h, 1);
            CloseHandle(h);
        }
    }
}

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize { rows: rows.max(2), cols: cols.max(10), pixel_width: 0, pixel_height: 0 }
}

fn spawn(spec: &JobSpec, step: usize, id: JobId, on: &OnEvent, ask: &Sender<Ask>) -> Result<Running, StartError> {
    let mut c = command::build(spec, step)?;
    c.env(MARK, mark(id));
    let pty = native_pty_system().openpty(size(spec.rows, spec.cols)).map_err(StartError::system)?;
    let program = c.get_argv().first().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let child = pty.slave.spawn_command(c).map_err(|e| StartError::Program(program, e.to_string()))?;
    // 유닉스에서는 닫아야 프로그램이 끝났을 때 출력도 끝난다.
    #[cfg(not(windows))]
    drop(pty.slave);
    let mut reader = pty.master.try_clone_reader().map_err(StartError::system)?;
    let mut writer = pty.master.take_writer().map_err(StartError::system)?;
    let thread = |name: &str| std::thread::Builder::new().name(format!("{name}-{id}")).stack_size(128 * 1024);
    let (on, ask) = (on.clone(), ask.clone());
    thread("out")
        .spawn(move || {
            let mut b = [0; 16 * 1024];
            while let Ok(n @ 1..) = reader.read(&mut b) {
                on(Event::Output(id, &b[..n]));
            }
            let _ = ask.send(Ask::Look);
        })
        .map_err(StartError::system)?;
    let (input, typed) = channel::<Vec<u8>>();
    thread("in")
        .spawn(move || {
            for b in typed {
                if writer.write_all(&b).and_then(|()| writer.flush()).is_err() {
                    break;
                }
            }
        })
        .map_err(StartError::system)?;
    Ok(Running {
        child,
        master: pty.master,
        input,
        #[cfg(windows)]
        slave: pty.slave,
    })
}
