//! 에이전트와 명령을 정해진 만큼만 실행한다.
//!
//! - 동시에 실행할 에이전트 수를 넘으면 기다린다.
//! - 메모리 예산을 넘는 동안 새 작업을 시작하지 않는다.
//! - 작업이 끝나거나 멈추면 그 작업이 띄운 프로세스를 모두 정리한다.

#[cfg(windows)]
use portable_pty::SlavePty;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, Signal, System, UpdateKind};

pub type JobId = u64;

/// 번호가 표식에 들어가므로 프로그램 전체에서 겹치지 않아야 한다.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// 종료 신호를 보낸 뒤 강제로 끝내기까지 기다리는 시간. Windows에는 부드러운 신호가 없어 기다릴 것도 없다
const GRACE: Duration = Duration::from_secs(if cfg!(windows) { 0 } else { 3 });

/// 작업이 띄운 프로세스에 남기는 표식. 부모와 연결을 끊은 데몬(예: Gradle)도 이것으로 찾는다.
const MARK: &str = "BEANLENS_JOB";

/// Windows에서 셸에 명령을 넘기는 변수
const COMMAND: &str = "BEANLENS_COMMAND";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JobKind {
    /// 동시 실행 수에 포함된다
    Agent,
    /// 사용자가 직접 연 터미널이나 애플리케이션. 기다리지 않고 바로 시작한다
    #[default]
    Command,
}

/// 셸을 거치지 않고 직접 실행하는 프로그램 하나
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    /// 값은 실행하는 프로세스에만 넘긴다
    pub env: Vec<(String, String)>,
    /// `CLASSPATH`에 넣을 폴더
    pub classpath: Vec<PathBuf>,
    /// 앞 단계가 적어 둔 클래스패스 파일. 읽은 뒤에 지운다
    pub classpath_files: Vec<PathBuf>,
    /// 앞 단계가 만든 웹 애플리케이션의 자리를 적어 넣을 파일들
    pub fill: Vec<Fill>,
}

/// `file`에 적힌 `token`을, `target` 안에 만들어진 웹 애플리케이션의 경로로 바꾼다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fill {
    pub file: PathBuf,
    pub token: String,
    pub target: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct JobSpec {
    pub title: String,
    /// 셸에서 실행할 명령. 비어 있으면 셸을 연다
    pub command: String,
    /// 있으면 `command` 대신 차례로 실행한다. 하나라도 실패하면 멈춘다
    pub steps: Vec<Step>,
    pub cwd: PathBuf,
    pub kind: JobKind,
    /// 넘으면 작업을 끝낸다(바이트)
    pub memory_limit: Option<u64>,
    pub time_limit: Option<Duration>,
    /// Windows 콘솔의 코드 페이지. 없으면 시스템의 것을 쓴다. 다른 운영체제에서는 쓰지 않는다
    pub code_page: Option<u32>,
    pub rows: u16,
    pub cols: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// 동시에 실행할 에이전트 수. 1 이상
    pub max_agents: usize,
    /// 모든 작업을 합친 메모리 예산(바이트)
    pub memory_budget: Option<u64>,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_agents: 1, memory_budget: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Success,
    Failed(u32),
    /// 사용자가 멈춤
    Stopped,
    MemoryLimit,
    TimeLimit,
    CouldNotStart(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitReason {
    /// 앞선 에이전트가 끝나기를 기다린다
    Slot,
    /// 메모리 예산이 비기를 기다린다
    Memory,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobState {
    Waiting(WaitReason),
    Running,
    /// 남은 프로세스를 정리하는 중
    Ending(End),
    Done(End),
}

#[derive(Debug, Clone)]
pub struct JobInfo {
    pub id: JobId,
    pub title: String,
    pub command: String,
    pub kind: JobKind,
    pub state: JobState,
    /// 자식 프로세스까지 더한 메모리(바이트)
    pub memory: u64,
    pub processes: usize,
    pub elapsed: Duration,
}

/// 다른 스레드에서 불린다. 빈 바이트는 출력이 끝났다는 뜻이다.
pub type OnOutput = Arc<dyn Fn(JobId, &[u8]) + Send + Sync>;

struct Running {
    child: Box<dyn Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    /// 같은 콘솔에서 `cls`를 부를 때 쓴다
    #[cfg(windows)]
    slave: Box<dyn SlavePty + Send>,
    /// 한 번이라도 본 자손. 시작 시각을 함께 두어 번호가 재사용된 다른 프로세스를 건드리지 않는다.
    seen: HashMap<Pid, u64>,
    kill_at: Option<Instant>,
    exit_seen: bool,
}

struct Job {
    id: JobId,
    spec: JobSpec,
    state: JobState,
    run: Option<Running>,
    /// 실행 중인 단계
    step: usize,
    memory: u64,
    processes: usize,
    started: Option<Instant>,
    /// 유닉스 시각(초). 프로세스 시작 시각과 견주기 위한 값
    started_at: u64,
    took: Duration,
}

impl Job {
    fn mark(id: JobId) -> String {
        format!("{}-{id}", std::process::id())
    }
}

pub struct Supervisor {
    limits: Limits,
    jobs: Vec<Job>,
    sys: System,
    /// 표식이 있는지 이미 살펴본 프로세스
    checked: HashSet<(Pid, u64)>,
    on_output: OnOutput,
}

impl Supervisor {
    pub fn new(limits: Limits, on_output: OnOutput) -> Self {
        Self { limits: fix(limits), jobs: vec![], sys: System::new(), checked: HashSet::new(), on_output }
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// 줄여도 이미 실행 중인 작업은 멈추지 않는다.
    pub fn set_limits(&mut self, l: Limits) {
        self.limits = fix(l);
        self.start_waiting();
    }

    pub fn submit(&mut self, spec: JobSpec) -> JobId {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        self.jobs.push(Job {
            id,
            spec,
            state: JobState::Waiting(WaitReason::Slot),
            run: None,
            step: 0,
            memory: 0,
            processes: 0,
            started: None,
            started_at: 0,
            took: Duration::ZERO,
        });
        self.start_waiting();
        id
    }

    /// 정리하는 중에 또 부르면 더 기다리지 않고 끝낸다.
    pub fn stop(&mut self, id: JobId) {
        let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) else { return };
        match j.state {
            JobState::Waiting(_) => j.state = JobState::Done(End::Stopped),
            JobState::Running => {
                self.refresh();
                self.end(id, End::Stopped);
            }
            JobState::Ending(_) => {
                if let Some(r) = &mut j.run {
                    r.kill_at = Some(Instant::now());
                }
                self.refresh();
                self.check(id);
            }
            JobState::Done(_) => {}
        }
        self.start_waiting();
    }

    /// 끝난 작업을 목록에서 지운다.
    pub fn remove(&mut self, id: JobId) {
        self.jobs.retain(|j| j.id != id || !matches!(j.state, JobState::Done(_)));
    }

    pub fn write(&mut self, id: JobId, bytes: &[u8]) {
        if let Some(r) = self.jobs.iter_mut().find(|j| j.id == id).and_then(|j| j.run.as_mut()) {
            let _ = r.writer.write_all(bytes);
            let _ = r.writer.flush();
        }
    }

    /// 터미널의 화면을 지웠다고 알린다. Windows의 콘솔은 자기 화면을 따로 기억하고 커서의 자리를 절대 좌표로 말해서,
    /// 함께 지우지 않으면 다음 글이 엉뚱한 줄에 나온다.
    pub fn clear(&mut self, id: JobId) {
        #[cfg(windows)]
        if let Some((j, r)) = self.jobs.iter_mut().find(|j| j.id == id).and_then(|j| Some((&j.spec, j.run.as_mut()?))) {
            // 입력을 기다리는 셸이면 직접 지우게 해야 프롬프트가 다시 나온다. 치던 글은 앞뒤로 지우고 부른다.
            if j.command.is_empty() && j.steps.is_empty() && r.seen.len() <= 1 {
                let _ = r.writer.write_all(b"\x1b[1;5F\x1b[1;5Hcls\r").and_then(|_| r.writer.flush());
            } else {
                let mut c = CommandBuilder::new("cmd.exe");
                c.args(["/D", "/C", "cls"]);
                let _ = r.slave.spawn_command(c);
            }
        }
        #[cfg(not(windows))]
        let _ = id;
    }

    pub fn resize(&mut self, id: JobId, rows: u16, cols: u16) {
        if let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) {
            (j.spec.rows, j.spec.cols) = (rows, cols);
            if let Some(r) = &j.run {
                let _ = r.master.resize(size(rows, cols));
            }
        }
    }

    pub fn jobs(&self) -> Vec<JobInfo> {
        self.jobs
            .iter()
            .map(|j| JobInfo {
                id: j.id,
                title: j.spec.title.clone(),
                command: j.spec.command.clone(),
                kind: j.spec.kind,
                state: j.state.clone(),
                memory: j.memory,
                processes: j.processes,
                elapsed: j.started.map(|s| s.elapsed()).unwrap_or(j.took),
            })
            .collect()
    }

    /// 살펴볼 작업이 있는가. 없으면 `tick`을 부르지 않아도 된다.
    pub fn is_active(&self) -> bool {
        self.jobs.iter().any(|j| !matches!(j.state, JobState::Done(_)))
    }

    pub fn total_memory(&self) -> u64 {
        self.jobs.iter().map(|j| j.memory).sum()
    }

    /// 1초마다, 그리고 출력이 끝났을 때 부른다. 무언가 바뀌었으면 참.
    pub fn tick(&mut self) -> bool {
        if self.jobs.iter().any(|j| j.run.is_some()) {
            self.refresh();
        }
        let before: Vec<_> = self.jobs.iter().map(|j| j.state.clone()).collect();
        for id in self.jobs.iter().filter(|j| j.run.is_some()).map(|j| j.id).collect::<Vec<_>>() {
            self.check(id);
        }
        self.start_waiting();
        before != self.jobs.iter().map(|j| j.state.clone()).collect::<Vec<_>>()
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
            let Some(r) = &mut j.run else { continue };
            let sys = &self.sys;
            r.seen.retain(|pid, t| {
                sys.process(*pid).is_some_and(|p| p.start_time() == *t && p.status() != ProcessStatus::Zombie)
            });
            let mut work: Vec<Pid> = r.seen.keys().copied().collect();
            work.extend(r.child.process_id().map(Pid::from_u32));
            while let Some(pid) = work.pop() {
                if let Some(p) = sys.process(pid)
                    && p.status() != ProcessStatus::Zombie
                {
                    r.seen.insert(pid, p.start_time());
                }
                for k in kids.get(&pid).into_iter().flatten() {
                    if !r.seen.contains_key(k) {
                        work.push(*k);
                    }
                }
            }
            j.memory = r.seen.keys().filter_map(|p| sys.process(*p)).map(|p| p.memory()).sum();
            j.processes = r.seen.len();
        }
    }

    /// 부모와 연결이 끊긴 프로세스를 표식으로 찾는다. 새로 생긴 프로세스만 한 번씩 살펴본다.
    fn find_detached(&mut self) {
        let Some(first) = self.jobs.iter().filter(|j| j.run.is_some()).map(|j| j.started_at).min() else { return };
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
            ProcessRefreshKind::nothing().without_tasks().with_environ(UpdateKind::Always),
        );
        for pid in fresh {
            let Some(p) = self.sys.process(pid) else { continue };
            // 막 생겨 아직 실행 파일로 바뀌지 않은 프로세스는 다음에 다시 본다.
            if p.environ().is_empty() {
                continue;
            }
            self.checked.insert((pid, p.start_time()));
            let mark = p.environ().iter().find_map(|e| e.to_str()?.strip_prefix(MARK)?.strip_prefix('='));
            let job = mark.and_then(|m| self.jobs.iter_mut().find(|j| Job::mark(j.id) == m));
            if let Some(r) = job.and_then(|j| j.run.as_mut()) {
                r.seen.insert(pid, p.start_time());
            }
        }
    }

    fn check(&mut self, id: JobId) {
        let j = self.jobs.iter_mut().find(|j| j.id == id).expect("작업");
        let Some(r) = &mut j.run else { return };
        let exited = r.child.try_wait().ok().flatten();
        match j.state.clone() {
            JobState::Running => {
                if exited.as_ref().is_some_and(|s| s.success()) && j.step + 1 < j.spec.steps.len() {
                    j.step += 1;
                    match spawn(&j.spec, j.step, j.id, self.on_output.clone()) {
                        Ok(mut next) => {
                            // 앞 단계가 남긴 데몬도 끝까지 책임진다.
                            next.seen = std::mem::take(&mut r.seen);
                            j.run = Some(next);
                        }
                        Err(e) => self.end(id, End::CouldNotStart(e)),
                    }
                } else if let Some(s) = exited {
                    let end = if s.success() { End::Success } else { End::Failed(s.exit_code()) };
                    self.end(id, end);
                } else if j.spec.memory_limit.is_some_and(|m| j.memory > m) {
                    self.end(id, End::MemoryLimit);
                } else if let (Some(t), Some(s)) = (j.spec.time_limit, j.started)
                    && s.elapsed() > t
                {
                    self.end(id, End::TimeLimit);
                }
            }
            JobState::Ending(end) => {
                // 끝나기 직전에 띄운 데몬을 놓치지 않도록, 종료를 확인한 다음 한 번 더 훑고 나서 마친다.
                if exited.is_some() && r.seen.is_empty() && std::mem::replace(&mut r.exit_seen, true) {
                    j.took = j.started.take().map(|s| s.elapsed()).unwrap_or_default();
                    j.run = None;
                    (j.memory, j.processes) = (0, 0);
                    j.state = JobState::Done(end);
                } else if r.kill_at.is_some_and(|t| Instant::now() >= t) {
                    signal(&self.sys, r, Signal::Kill);
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, id: JobId, end: End) {
        let j = self.jobs.iter_mut().find(|j| j.id == id).expect("작업");
        let Some(r) = &mut j.run else { return };
        signal(&self.sys, r, Signal::Term);
        r.kill_at = Some(Instant::now() + GRACE);
        j.state = JobState::Ending(end);
    }

    fn start_waiting(&mut self) {
        loop {
            let agents = self.jobs.iter().filter(|j| j.run.is_some() && j.spec.kind == JobKind::Agent).count();
            let over = self.limits.memory_budget.is_some_and(|b| self.total_memory() >= b);
            let reason = if agents >= self.limits.max_agents {
                Some(WaitReason::Slot)
            } else if over {
                Some(WaitReason::Memory)
            } else {
                None
            };
            let mut start = None;
            for (i, j) in self.jobs.iter_mut().enumerate() {
                if !matches!(j.state, JobState::Waiting(_)) {
                    continue;
                }
                match (j.spec.kind, reason) {
                    (JobKind::Command, _) | (JobKind::Agent, None) => {
                        start = Some(i);
                        break;
                    }
                    (JobKind::Agent, Some(r)) => j.state = JobState::Waiting(r),
                }
            }
            let Some(i) = start else { break };
            let j = &mut self.jobs[i];
            match spawn(&j.spec, 0, j.id, self.on_output.clone()) {
                Ok(r) => {
                    j.run = Some(r);
                    j.started = Some(Instant::now());
                    // 초 단위로 잘리므로 조금 여유를 둔다.
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                    j.started_at = now.map(|d| d.as_secs()).unwrap_or(0).saturating_sub(2);
                    j.state = JobState::Running;
                }
                Err(e) => j.state = JobState::Done(End::CouldNotStart(e)),
            }
        }
    }

    /// 모든 작업을 끝내고 정리될 때까지 기다린다. 프로그램을 닫을 때 부른다.
    pub fn shutdown(&mut self) {
        for j in &mut self.jobs {
            if matches!(j.state, JobState::Waiting(_)) {
                j.state = JobState::Done(End::Stopped);
            }
        }
        self.refresh();
        for id in self.jobs.iter().filter(|j| j.state == JobState::Running).map(|j| j.id).collect::<Vec<_>>() {
            self.end(id, End::Stopped);
        }
        let limit = Instant::now() + GRACE + Duration::from_secs(2);
        while self.is_active() && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(50));
            self.tick();
        }
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        if self.is_active() {
            self.shutdown();
        }
    }
}

fn fix(l: Limits) -> Limits {
    Limits { max_agents: l.max_agents.max(1), ..l }
}

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize { rows: rows.max(2), cols: cols.max(10), pixel_width: 0, pixel_height: 0 }
}

/// 프로세스 하나를 바로 끝낸다. sysinfo는 하나마다 `taskkill.exe`를 띄우고 끝나기를 기다려서, 자식이 많은
/// 에이전트를 멈추면 그동안 화면이 굳는다.
#[cfg(windows)]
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

/// 자손부터 보낸다. Windows에는 신호가 없으므로 바로 끝낸다.
fn signal(sys: &System, r: &mut Running, s: Signal) {
    let root = r.child.process_id().map(Pid::from_u32);
    let mut pids: Vec<Pid> = r.seen.keys().copied().collect();
    pids.sort_by_key(|p| Some(*p) == root);
    for pid in pids {
        let Some(p) = sys.process(pid).filter(|p| r.seen.get(&pid) == Some(&p.start_time())) else { continue };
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

/// Windows에서 이름만 적힌 프로그램의 실제 파일. Gradle과 Maven의 `bin`에는 확장자 없는 유닉스용
/// 스크립트가 함께 있어서, 이름이 똑같은 파일부터 찾으면 실행할 수 없는 것을 집는다.
fn windows_program(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    if name.contains(['/', '\\', '.']) {
        return None;
    }
    std::env::split_paths(path)
        .flat_map(|d| ["exe", "cmd", "bat", "com"].map(|e| d.join(format!("{name}.{e}"))))
        .find(|f| f.is_file())
}

/// 배치 파일을 부르는 한 줄. cmd는 따옴표가 여럿이면 맨 앞과 맨 뒤의 것을 떼어 버려서, 프로그램과
/// 인자에 모두 빈칸이 있으면 경로가 중간에서 잘린다. 변수에 담아 넘기면 떼지 않는다.
fn batch_line(argv: &[String]) -> String {
    let quote = |a: &String| {
        let plain = |c: char| c.is_alphanumeric() || "-_./\\:@+~*#$".contains(c);
        if !a.is_empty() && a.chars().all(plain) { a.clone() } else { format!("\"{}\"", a.replace('"', "\\\"")) }
    };
    argv.iter().map(quote).collect::<Vec<_>>().join(" ")
}

/// 배치 파일이 아닌 프로그램을 cmd에서 부르는 한 줄. 인자는 프로그램이 풀 따옴표로 감싸고, cmd가 읽는 글자는
/// 모두 `^`로 막는다.
fn program_line(argv: &[String]) -> String {
    let mut out = format!("\"{}\"", argv[0]);
    for a in &argv[1..] {
        let mut q = String::new();
        let mut slashes = 0;
        for c in a.chars() {
            // 따옴표 앞의 `\`만 두 배로 적는다.
            match c {
                '\\' => slashes += 1,
                '"' => q.push_str(&"\\".repeat(slashes * 2 + 1)),
                _ => q.push_str(&"\\".repeat(slashes)),
            }
            if c != '\\' {
                slashes = 0;
                q.push(c);
            }
        }
        let plain = !a.is_empty() && !a.contains([' ', '\t', '"']);
        q.push_str(&"\\".repeat(if plain { slashes } else { slashes * 2 }));
        let q = if plain { q } else { format!("\"{q}\"") };
        out.push(' ');
        for c in q.chars() {
            if "()%!^\"<>&|".contains(c) {
                out.push('^');
            }
            out.push(c);
        }
    }
    out
}

fn is_batch(program: &str) -> bool {
    let p = program.to_ascii_lowercase();
    p.ends_with(".bat") || p.ends_with(".cmd")
}

fn step_command(s: &Step, code_page: Option<u32>) -> Result<CommandBuilder, String> {
    let mut argv = s.argv.clone();
    let program = argv.first_mut().ok_or("실행할 프로그램이 없습니다")?;
    let mut c = CommandBuilder::new(&*program);
    for (k, v) in &s.env {
        c.env(k, v);
    }
    if cfg!(windows) {
        if let Some(p) = c.get_env("PATH").and_then(|path| windows_program(program, path)) {
            *program = p.to_string_lossy().into_owned();
        }
        let line = match (is_batch(program), code_page) {
            (true, _) => Some(batch_line(&argv)),
            // cmd의 한 줄은 8,191자까지다. 넘으면 코드 페이지를 포기하고 바로 부른다.
            (false, Some(_)) => Some(program_line(&argv)).filter(|l| l.len() < 8000),
            _ => None,
        };
        if let Some(l) = line {
            c.env(COMMAND, l);
            let first = code_page.map(|n| format!("chcp {n}>nul&")).unwrap_or_default();
            argv = ["cmd.exe", "/D", "/C", &format!("{first}%{COMMAND}%")].map(String::from).to_vec();
        }
        c.get_argv_mut()[0] = argv[0].clone().into();
    }
    c.args(&argv[1..]);
    for f in &s.fill {
        let app =
            built_web(&f.target).ok_or_else(|| format!("{}: war가 없습니다 (no war was built)", f.target.display()))?;
        let app = app.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
        let write = |t: String| std::fs::write(&f.file, t.replace(&f.token, &app));
        std::fs::read_to_string(&f.file).and_then(write).map_err(|e| format!("{}: {e}", f.file.display()))?;
    }
    let mut parts: Vec<String> = s.classpath.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    for f in &s.classpath_files {
        let read = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
        let _ = std::fs::remove_file(f);
        parts.extend(Some(read.trim().to_string()).filter(|t| !t.is_empty()));
    }
    if !parts.is_empty() {
        let mut all = parts.join(if cfg!(windows) { ";" } else { ":" });
        // Windows의 환경 변수 하나는 32,767자까지다.
        if let Some(f) = s.classpath_files.first().filter(|_| cfg!(windows) && all.len() > 30_000) {
            let jar = f.with_extension("jar");
            classpath_jar(&all.split(';').collect::<Vec<_>>(), &jar).map_err(|e| format!("{}: {e}", jar.display()))?;
            all = jar.to_string_lossy().into_owned();
        }
        c.env("CLASSPATH", all);
    }
    Ok(c)
}

/// 방금 만든 웹 애플리케이션. Maven은 war 옆에 같은 이름의 폴더로도 펼쳐 둔다. 이름을 바꾸기 전에 만든 것이
/// 남아 있을 수 있어 가장 새것을 고른다.
fn built_web(target: &Path) -> Option<PathBuf> {
    let all = || std::fs::read_dir(target).into_iter().flatten().flatten().map(|e| e.path());
    let time = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let is_web = |p: &PathBuf| p.join("WEB-INF").is_dir();
    let war = all().filter(|p| p.extension().is_some_and(|e| e == "war")).max_by_key(time);
    let open = war.as_ref().map(|w| w.with_extension("")).filter(is_web);
    open.or(war).or_else(|| all().filter(is_web).max_by_key(|p| time(&p.join("WEB-INF"))))
}

/// 클래스패스의 목록만 든 jar. JVM은 이 파일 하나로 목록의 것을 모두 읽는다.
pub fn classpath_jar(parts: &[&str], to: &Path) -> std::io::Result<()> {
    let mut line = "Class-Path:".to_string();
    for p in parts.iter().filter(|p| !p.is_empty()) {
        // 폴더는 `/`로 끝나야 폴더로 읽는다.
        let dir = if Path::new(p).is_dir() && !p.ends_with(['/', '\\']) { "/" } else { "" };
        let p = p.replace('\\', "/");
        line.push_str(if p.starts_with('/') { " file:" } else { " file:/" });
        for b in p.bytes().chain(dir.bytes()) {
            if b.is_ascii_alphanumeric() || b"-_.~/:".contains(&b) {
                line.push(b as char);
            } else {
                line.push_str(&format!("%{b:02X}"));
            }
        }
    }
    // 매니페스트의 한 줄은 72바이트까지고, 이어지는 줄은 빈칸으로 시작한다.
    let mut text = b"Manifest-Version: 1.0\r\n".to_vec();
    for (i, part) in line.as_bytes().chunks(70).enumerate() {
        text.extend_from_slice(if i == 0 { b"" } else { b" " });
        text.extend_from_slice(part);
        text.extend_from_slice(b"\r\n");
    }
    text.extend_from_slice(b"\r\n");
    std::fs::write(to, stored_zip("META-INF/MANIFEST.MF", &text))
}

/// 파일 하나를 누르지 않고 담은 zip
fn stored_zip(name: &str, data: &[u8]) -> Vec<u8> {
    let crc = !data.iter().fold(!0u32, |mut c, b| {
        c ^= *b as u32;
        (0..8).for_each(|_| c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg()));
        c
    });
    let (n, len) = (name.len() as u16, data.len() as u32);
    // 버전 1.0, 표시 없음, 누르지 않음, 1980-01-01
    let mut common = vec![10, 0, 0, 0, 0, 0, 0, 0, 0x21, 0];
    common.extend([crc, len, len].iter().flat_map(|v| v.to_le_bytes()));
    common.extend([n, 0].iter().flat_map(|v| v.to_le_bytes()));
    let mut out = [b"PK\x03\x04", &common[..], name.as_bytes(), data].concat();
    let at = out.len() as u32;
    let entry = [b"PK\x01\x02\x0a\0", &common[..], &[0; 14], name.as_bytes()].concat();
    out.extend_from_slice(&entry);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    out.extend([entry.len() as u32, at].iter().flat_map(|v| v.to_le_bytes()));
    out.extend_from_slice(&[0, 0]);
    out
}

fn spawn(spec: &JobSpec, step: usize, id: JobId, on_output: OnOutput) -> Result<Running, String> {
    let direct = spec.steps.get(step);
    let cwd = direct.map(|s| &s.cwd).unwrap_or(&spec.cwd);
    if !cwd.is_dir() {
        return Err(format!("{}: 폴더가 없습니다", cwd.display()));
    }
    let pty = native_pty_system().openpty(size(spec.rows, spec.cols)).map_err(|e| e.to_string())?;
    let mut c = if let Some(s) = direct {
        step_command(s, spec.code_page)?
    } else if cfg!(windows) {
        let mut c = CommandBuilder::new("cmd.exe");
        if !spec.command.is_empty() {
            // 인자로 넘기면 따옴표가 `\"`로 바뀌어 cmd가 알아듣지 못한다. 변수로 넘기면 적은 그대로 읽는다.
            c.env(COMMAND, &spec.command);
            match spec.code_page {
                // cmd는 `type` 같은 자기 명령에 처음 뜰 때의 코드 페이지를 쓴다. 바꾼 다음에 새로 띄운 cmd에 맡긴다.
                // `^`는 바깥의 cmd가 변수를 풀지 못하게 막고 사라진다.
                Some(n) => c.args(["/C", &format!("chcp {n}>nul&cmd /C %^{COMMAND}%")]),
                None => c.args(["/C", &format!("%{COMMAND}%")]),
            }
        } else if let Some(n) = spec.code_page {
            c.args(["/K", &format!("chcp {n}>nul")]);
        }
        c
    } else {
        // 로그인 셸이어야 화면 프로그램에서 열어도 사용자의 PATH를 쓴다.
        let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
        let mut c = CommandBuilder::new(shell);
        c.arg("-l");
        if !spec.command.is_empty() {
            c.args(["-c", &spec.command]);
        }
        c
    };
    c.cwd(cwd);
    c.env("TERM", "xterm-256color");
    c.env("COLORTERM", "truecolor");
    // 로캘이 없으면 셸의 한글이 깨지고 JVM이 한글 인자를 읽지 못한다. 아이콘으로 실행하면 흔히 그렇다.
    if cfg!(unix) && ["LC_ALL", "LC_CTYPE", "LANG"].iter().all(|k| c.get_env(k).is_none_or(|v| v.is_empty())) {
        c.env("LC_CTYPE", if cfg!(target_os = "macos") { "UTF-8" } else { "C.UTF-8" });
    }
    c.env(MARK, Job::mark(id));
    let child = pty.slave.spawn_command(c).map_err(|e| e.to_string())?;
    // 유닉스에서는 닫아야 프로그램이 끝났을 때 출력도 끝난다.
    #[cfg(not(windows))]
    drop(pty.slave);
    let mut reader = pty.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pty.master.take_writer().map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name(format!("job-{id}"))
        .stack_size(128 * 1024)
        .spawn(move || {
            let mut b = [0; 16 * 1024];
            loop {
                match reader.read(&mut b) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => on_output(id, &b[..n]),
                }
            }
            on_output(id, &[]);
        })
        .map_err(|e| e.to_string())?;
    Ok(Running {
        child,
        master: pty.master,
        writer,
        #[cfg(windows)]
        slave: pty.slave,
        seen: HashMap::new(),
        kill_at: None,
        exit_seen: false,
    })
}

#[cfg(test)]
mod tests {
    use super::{batch_line, program_line, windows_program};

    #[test]
    fn batch_arguments_are_quoted_for_cmd() {
        let line = |a: &[&str]| batch_line(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            line(&[
                r"C:\my shop\gradlew.bat",
                "--console=plain",
                "--init-script",
                r"C:\Users\hong gil\run.gradle",
                "a:run"
            ]),
            r#""C:\my shop\gradlew.bat" "--console=plain" --init-script "C:\Users\hong gil\run.gradle" a:run"#
        );
        assert_eq!(line(&["x.cmd", "a&b", "", "내 가게", "C:\\가게"]), r#"x.cmd "a&b" "" "내 가게" C:\가게"#);
    }

    #[test]
    fn program_arguments_survive_cmd() {
        let line = |a: &[&str]| program_line(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            line(&[r"C:\Program Files\Java\bin\java.exe", "-Da=b", "-Dn=주문 확인", "com.shop.App"]),
            r#""C:\Program Files\Java\bin\java.exe" -Da=b ^"-Dn=주문 확인^" com.shop.App"#
        );
        assert_eq!(line(&["x", "a&b|c", "100%", ""]), r#""x" a^&b^|c 100^% ^"^""#);
        assert_eq!(line(&["x", r#"{"a":1}"#, r"C:\d\", r"C:\a b\"]), r#""x" ^"{\^"a\^":1}^" C:\d\ ^"C:\a b\\^""#);
    }

    #[test]
    fn windows_skips_the_unix_script() {
        let d = tempfile::tempdir().unwrap();
        for f in ["gradle", "gradle.bat", "mvn", "mvn.cmd", "tool.exe"] {
            std::fs::write(d.path().join(f), "").unwrap();
        }
        let path = std::env::join_paths([d.path().join("none"), d.path().to_path_buf()]).unwrap();
        let find = |n: &str| windows_program(n, &path).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(find("gradle").as_deref(), Some("gradle.bat"));
        assert_eq!(find("mvn").as_deref(), Some("mvn.cmd"));
        assert_eq!(find("tool").as_deref(), Some("tool.exe"));
        assert_eq!(find("nothing"), None);
        assert_eq!(find("C:\\x\\gradlew.bat"), None);
    }
}
