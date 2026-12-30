//! 실행 구성을 풀어 실행하고 디버거를 붙이는 과정. 화면이 하는 일과 같다.
#![allow(dead_code)]

use beanlens_core::charset::UTF_8;
use beanlens_core::index::Index;
use beanlens_core::project::Project;
use beanlens_core::run::{self, Launch, output};
use beanlens_core::text::Lang;
use beanlens_debug::*;
use beanlens_run::{JobId, JobSpec, JobState, Supervisor};
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Session {
    pub d: Debugger,
    pub rx: Receiver<Event>,
    pub sup: Supervisor,
    pub job: JobId,
    pub out: Out,
    pub limit: Duration,
}

pub fn write(root: &Path, files: &[(&str, &str)]) {
    for (p, s) in files {
        let f = root.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, s).unwrap();
    }
}

pub fn spec(l: &Launch) -> JobSpec {
    JobSpec {
        title: "test".into(),
        cwd: l.steps[0].cwd.clone(),
        steps: l
            .steps
            .iter()
            .map(|s| beanlens_run::Step {
                argv: s.argv.clone(),
                cwd: s.cwd.clone(),
                env: s.env.clone(),
                classpath: s.classpath.clone(),
                classpath_files: s.classpath_files.clone(),
                fill: s.fill.iter().map(fill_of).collect(),
            })
            .collect(),
        rows: 40,
        cols: 200,
        ..Default::default()
    }
}

pub fn packages(p: &Project) -> Vec<String> {
    let mut v: Vec<_> = p
        .files
        .iter()
        .filter_map(|f| match &f.data {
            beanlens_core::project::FileData::Source(_, s) => Some(s.package.clone()),
            _ => None,
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// `// break:이름`이 있는 줄에 건다.
pub fn breakpoint(root: &Path, id: u64, path: &str, name: &str) -> Breakpoint {
    let s = std::fs::read_to_string(root.join(path)).unwrap();
    let line = s.lines().position(|l| l.ends_with(&format!("break:{name}"))).expect(name) as u32 + 1;
    let package = s.lines().find_map(|l| l.strip_prefix("package ")).unwrap().trim_end_matches(';').to_string();
    Breakpoint { id, package, file: path.rsplit('/').next().unwrap().into(), line }
}

pub type Out = Arc<Mutex<Vec<u8>>>;

/// 작업의 출력을 모으는 실행기
pub fn supervisor() -> (Supervisor, Out) {
    let out = Out::default();
    let o = out.clone();
    let on = move |e: beanlens_run::Event<'_>| {
        if let beanlens_run::Event::Output(_, b) = e {
            o.lock().unwrap().extend_from_slice(b);
        }
    };
    (Supervisor::new(Arc::new(on)), out)
}

pub fn debug(root: &Path, config: &str, bps: Vec<Breakpoint>, limit: Duration) -> Session {
    let p = Project::open(root).unwrap();
    let configs = run::find(&p, &Index::build(&p), None);
    let c = configs.configs.iter().find(|c| c.name == config).unwrap_or_else(|| panic!("{:#?}", configs.configs));
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let on: Sink = Arc::new(move |e| drop(tx.lock().unwrap().send(e)));
    let (d, port) = Debugger::listen(Sources { packages: packages(&p) }, on).unwrap();
    d.send(Command::Breakpoints(bps));
    let work = root.join(".work");
    let mut l = run::plan(c, &p, Some(port), &work, Lang::Ko).unwrap();
    output::apply(&mut l, UTF_8, &p, &work).unwrap();
    let (sup, out) = supervisor();
    let job = sup.submit(spec(&l));
    Session { d, rx, sup, job, out, limit }
}

impl Session {
    pub fn state(&self) -> JobState {
        self.sup.jobs().into_iter().find(|j| j.id == self.job).unwrap().state
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.out.lock().unwrap()).into_owned()
    }

    pub fn event<T>(&mut self, what: &str, f: impl Fn(&Event) -> Option<T>) -> T {
        let t = Instant::now();
        loop {
            if let Ok(e) = self.rx.recv_timeout(Duration::from_millis(100))
                && let Some(x) = f(&e)
            {
                return x;
            }
            let ended = matches!(self.state(), JobState::Done(_));
            assert!(!ended && t.elapsed() < self.limit, "{what} {:?}\n{}", self.state(), self.text());
        }
    }

    pub fn stop(&mut self) -> Stop {
        self.event("멈추기", |e| if let Event::Stopped(s) = e { Some(s.clone()) } else { None })
    }

    pub fn step(&mut self, d: Depth) -> Stop {
        self.d.send(Command::Step(d));
        self.stop()
    }

    pub fn locals(&mut self, frame: usize) -> Vec<Variable> {
        self.d.send(Command::Locals { frame });
        self.event("변수", |e| if let Event::Locals { vars, .. } = e { Some(vars.clone()) } else { None })
    }

    pub fn inside(&mut self, v: &Variable) -> Vec<Variable> {
        self.d.send(Command::Children { object: v.value.object.expect("펼칠 수 있는 값") });
        self.event("안쪽", |e| if let Event::Children { vars, .. } = e { Some(vars.clone()) } else { None })
    }

    pub fn wait_text(&mut self, want: &str) {
        let t = Instant::now();
        while !self.text().contains(want) {
            assert!(t.elapsed() < self.limit, "'{want}'가 나오지 않는다 {:?}\n{}", self.state(), self.text());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn wait_done(&mut self) -> JobState {
        let t = Instant::now();
        while !matches!(self.state(), JobState::Done(_)) {
            assert!(t.elapsed() < self.limit, "{}", self.text());
            std::thread::sleep(Duration::from_millis(50));
        }
        self.state()
    }
}

pub fn get<'a>(v: &'a [Variable], n: &str) -> &'a Variable {
    v.iter().find(|x| x.name == n).unwrap_or_else(|| panic!("{n} 없음: {v:#?}"))
}

pub fn fill_of(f: &beanlens_core::run::Fill) -> beanlens_run::Fill {
    use beanlens_core::run::Part as From;
    use beanlens_run::Part;
    let part = |p: &From| match p.clone() {
        From::Built { token, target, folder } => Part::Built { token, target, folder },
        From::Named { token, list } => Part::Named { token, list },
        From::Mounted { token, list, classes, own, copies } => Part::Mounted { token, list, classes, own, copies },
    };
    beanlens_run::Fill { from: f.from.clone(), to: f.to.clone(), parts: f.parts.iter().map(part).collect() }
}
