//! 에이전트와 명령을 실행하고, 끝나면 그것이 띄운 프로세스까지 모두 정리한다.
//!
//! 작업은 전용 스레드 하나([`worker`])가 가진다. 화면은 [`Supervisor`]로 부탁만 하고 기다리지 않는다. 프로세스를 훑거나
//! 바쁜 프로그램에 글을 쓰는 동안에도 화면이 멈추지 않는다.

mod agent;
mod command;
mod fill;
mod shell;
mod worker;

pub use agent::is_agent;
pub use command::{StartError, Step, classpath_jar};
pub use fill::{Fill, Part, redeploy};
pub use shell::{Kind as ShellKind, Shell, installed as shells, usual as usual_shell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JobId(u64);

impl JobId {
    /// 번호가 프로세스에 남기는 표식에 들어가므로 프로그램 전체에서 겹치지 않아야 한다.
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

impl std::fmt::Display for JobId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Default)]
pub struct JobSpec {
    pub title: String,
    /// 셸에서 실행할 명령. 비어 있으면 셸을 연다
    pub command: String,
    /// 있으면 `command` 대신 차례로 실행한다. 하나라도 실패하면 멈춘다
    pub steps: Vec<Step>,
    pub cwd: PathBuf,
    /// Windows 콘솔의 코드 페이지. 없으면 시스템의 것을 쓴다. 다른 운영체제에서는 쓰지 않는다
    pub code_page: Option<u32>,
    /// `command`를 실행하고 터미널을 열 셸. 없으면 시스템의 것
    pub shell: Option<Shell>,
    pub rows: u16,
    pub cols: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Success,
    Failed(u32),
    /// 사용자가 멈춤
    Stopped,
    CouldNotStart(StartError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobState {
    Running,
    /// 남은 프로세스를 정리하는 중
    Ending,
    Done(End),
}

#[derive(Debug, Clone)]
pub struct JobInfo {
    pub id: JobId,
    pub title: String,
    pub command: String,
    pub state: JobState,
    /// 에이전트가 돌고 있는가. 터미널을 열어 직접 띄운 것도 알아본다
    pub agent: bool,
    /// 자식 프로세스까지 더한 메모리(바이트)
    pub memory: u64,
    pub processes: usize,
    pub elapsed: Duration,
}

impl JobInfo {
    pub fn is_done(&self) -> bool {
        matches!(self.state, JobState::Done(_))
    }
}

pub enum Event<'a> {
    Output(JobId, &'a [u8]),
    /// 작업의 상태가 달라졌다. [`Supervisor::jobs`]로 읽는다
    Changed,
}

/// 다른 스레드에서 불린다.
pub type OnEvent = Arc<dyn Fn(Event<'_>) + Send + Sync>;

/// 스레드에 하는 부탁
enum Ask {
    Start(JobId, Box<JobSpec>),
    Stop(JobId),
    Write(JobId, Vec<u8>),
    Clear(JobId),
    Resize(JobId, u16, u16),
    /// 출력이 끝났다. 프로그램도 끝났을 것이다
    Look,
    Quit,
}

/// 작업의 목록. 넣고 빼는 것은 [`Supervisor`]가, 상태를 고치는 것은 스레드가 한다. 늦게 온 소식이 방금 넣은 작업을
/// 지우거나 지운 작업을 되살리지 않는다.
#[derive(Clone, Default)]
struct Board(Arc<Mutex<Vec<JobInfo>>>);

impl Board {
    fn lock(&self) -> MutexGuard<'_, Vec<JobInfo>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// 화면이 쥐는 쪽. 모든 부탁은 바로 돌아온다. 버리면 남은 작업을 모두 끝낸다.
pub struct Supervisor {
    ask: Sender<Ask>,
    board: Board,
    thread: Option<JoinHandle<()>>,
}

impl Supervisor {
    pub fn new(on: OnEvent) -> Self {
        let (ask, asked) = channel();
        let board = Board::default();
        let worker = worker::Worker::new(board.clone(), on, ask.clone());
        Self { ask, board, thread: Some(std::thread::spawn(move || worker.run(&asked))) }
    }

    fn ask(&self, a: Ask) {
        // 스레드는 `Quit`을 받은 다음에만 끝난다. 그 뒤의 부탁은 할 일이 없다.
        let _ = self.ask.send(a);
    }

    pub fn submit(&self, spec: JobSpec) -> JobId {
        let id = JobId::next();
        self.board.lock().push(JobInfo {
            id,
            title: spec.title.clone(),
            command: spec.command.clone(),
            state: JobState::Running,
            agent: is_agent(&spec.command),
            memory: 0,
            processes: 0,
            elapsed: Duration::ZERO,
        });
        self.ask(Ask::Start(id, Box::new(spec)));
        id
    }

    /// 정리하는 중에 또 부르면 더 기다리지 않고 끝낸다.
    pub fn stop(&self, id: JobId) {
        self.ask(Ask::Stop(id));
    }

    /// 끝난 작업을 목록에서 지운다.
    pub fn remove(&self, id: JobId) {
        self.board.lock().retain(|j| j.id != id || !j.is_done());
    }

    /// 프로그램이 읽지 않고 있어도 기다리지 않는다.
    pub fn write(&self, id: JobId, bytes: &[u8]) {
        self.ask(Ask::Write(id, bytes.to_vec()));
    }

    /// 터미널의 화면을 지웠다고 알린다. Windows의 콘솔은 자기 화면을 따로 기억하고 커서의 자리를 절대 좌표로 말해서,
    /// 함께 지우지 않으면 다음 글이 엉뚱한 줄에 나온다.
    pub fn clear(&self, id: JobId) {
        self.ask(Ask::Clear(id));
    }

    pub fn resize(&self, id: JobId, rows: u16, cols: u16) {
        self.ask(Ask::Resize(id, rows, cols));
    }

    pub fn jobs(&self) -> Vec<JobInfo> {
        self.board.lock().clone()
    }

    /// 모든 작업을 끝내고 정리될 때까지 기다린다. 프로그램을 닫을 때 부른다.
    pub fn shutdown(&mut self) {
        self.ask(Ask::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.shutdown();
    }
}
