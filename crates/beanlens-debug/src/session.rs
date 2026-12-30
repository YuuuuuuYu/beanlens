//! JVM 하나와의 디버깅.

use crate::smap::Smap;
use crate::value::Fields;
use crate::wire::{Conn, Error, In, Location, Msg, Out, Packet, PacketKind, Raw, Result, Sizes};
use crate::{Breakpoint, Command, Depth, Event, Frame, Refused, Sink, Sources, Stop, VarKind, Variable};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};

const STEP: u8 = 1;
const BREAKPOINT: u8 = 2;
const CLASS_PREPARE: u8 = 8;
const METHOD_ENTRY: u8 = 40;
const VM_START: u8 = 90;
const VM_DEATH: u8 = 99;

const SUSPEND_THREAD: u8 = 1;
const SUSPEND_ALL: u8 = 2;

const ABSENT_INFORMATION: u16 = 101;

/// 한 번에 자동으로 넘어갈 수 있는 줄의 수. 끝없이 도는 일을 막는다.
const MAX_SKIPS: u32 = 500;

/// 한 줄씩 실행할 때 멈추지 않는 곳. 프로젝트의 패키지와 겹치면 뺀다.
const LIBRARIES: &[&str] = &[
    "java",
    "javax",
    "jakarta",
    "jdk",
    "sun",
    "com.sun",
    "kotlin",
    "kotlinx",
    "org.apache",
    "org.hibernate",
    "org.mybatis",
    "org.aspectj",
    "org.slf4j",
    "org.thymeleaf",
    "org.jooq",
    "org.postgresql",
    "org.h2",
    "ch.qos",
    "com.zaxxer",
    "com.fasterxml",
    "com.querydsl",
    "com.mysql",
    "oracle",
    "io.netty",
    "io.micrometer",
    "io.undertow",
    "reactor",
    "net.bytebuddy",
    "net.sf.cglib",
    // Spring 예제 프로젝트는 `org.springframework` 아래에 있어서 한 단계 내려가 적는다.
    "org.springframework.aop",
    "org.springframework.asm",
    "org.springframework.batch",
    "org.springframework.beans",
    "org.springframework.boot",
    "org.springframework.cache",
    "org.springframework.cglib",
    "org.springframework.cloud",
    "org.springframework.context",
    "org.springframework.core",
    "org.springframework.data",
    "org.springframework.expression",
    "org.springframework.http",
    "org.springframework.jdbc",
    "org.springframework.kafka",
    "org.springframework.messaging",
    "org.springframework.objenesis",
    "org.springframework.orm",
    "org.springframework.scheduling",
    "org.springframework.security",
    "org.springframework.test",
    "org.springframework.transaction",
    "org.springframework.util",
    "org.springframework.validation",
    "org.springframework.web",
];

pub(crate) struct Class {
    pub package: String,
    /// 패키지를 뺀 이름
    pub name: String,
    file: Option<String>,
    methods: Vec<Method>,
    smap: Smap,
}

struct Method {
    id: u64,
    name: String,
    /// (명령 위치, 줄). 위치 순서
    lines: Vec<(u64, u32)>,
}

impl Class {
    fn method(&self, id: u64) -> Option<&Method> {
        self.methods.iter().find(|m| m.id == id)
    }

    fn line(&self, l: Location) -> Option<u32> {
        let m = self.method(l.method)?;
        m.lines.iter().take_while(|(i, _)| *i <= l.index).last().map(|x| x.1)
    }
}

struct Halt {
    thread: u64,
    location: Location,
    breakpoints: Vec<u64>,
    step: bool,
    /// 메서드에 막 들어왔다는 알림만 왔다
    entry: bool,
}

pub(crate) struct Vm<'a> {
    pub conn: Conn,
    rx: &'a Receiver<Msg>,
    pub z: Sizes,
    classes: HashMap<u64, Rc<Class>>,
    pub fields: HashMap<u64, Rc<Fields>>,
    /// 소스 파일 이름을 이미 물어본 클래스
    files: HashMap<u64, Option<String>>,
    /// 클래스가 로드되기를 지켜보는 (패키지, 파일 이름)
    watched: HashSet<(String, String)>,
    /// 프로젝트 파일에서 나온, 로드된 클래스
    loaded: Vec<(u64, u8)>,
    wanted: Vec<Breakpoint>,
    /// (중단점, 클래스) → JVM에 건 요청
    placed: HashMap<(u64, u64), Vec<i32>>,
    by_request: HashMap<i32, u64>,
    step: Option<(i32, u64)>,
    /// 안으로 들어갈 때 함께 거는 메서드 진입 알림
    entries: Vec<i32>,
    skips: u32,
    depth: Depth,
    halts: VecDeque<Halt>,
    frames: Vec<(u64, Location)>,
    packages: HashSet<String>,
    exclude: Vec<String>,
    /// 이 JVM이 끝난 뒤에 다룰 다음 JVM의 연결
    later: VecDeque<Msg>,
}

pub(crate) fn start(
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
    sources: Sources,
    on: Sink,
    keep_listening: bool,
) -> io::Result<()> {
    std::thread::Builder::new().name("debugger".into()).stack_size(1024 * 1024).spawn(move || {
        let mut wanted = vec![];
        let mut waiting: VecDeque<Msg> = VecDeque::new();
        let mut no = 0;
        let mut stop = 0;
        loop {
            let Some(m) = waiting.pop_front().or_else(|| rx.recv().ok()) else { return };
            match m {
                Msg::Command(Command::Breakpoints(b)) => wanted = b,
                Msg::Command(Command::Detach) => return,
                Msg::CannotConnect(e) => return on(Event::Failed(e)),
                Msg::Connected(s) => {
                    no += 1;
                    let conn = match Conn::new(no, s, tx.clone()) {
                        Ok(c) => c,
                        Err(e) => return on(Event::Failed(e.to_string())),
                    };
                    let mut vm = Vm::new(conn, &rx, &sources);
                    vm.wanted = std::mem::take(&mut wanted);
                    let end = vm.run(&on, &mut stop);
                    vm.conn.close();
                    wanted = std::mem::take(&mut vm.wanted);
                    waiting.append(&mut vm.later);
                    waiting.append(&mut vm.conn.waiting);
                    if matches!(end, End::Detached) {
                        return;
                    }
                    on(Event::Disconnected);
                    if !keep_listening {
                        return;
                    }
                }
                _ => {}
            }
        }
    })?;
    Ok(())
}

enum End {
    Detached,
    Gone,
}

impl<'a> Vm<'a> {
    fn new(conn: Conn, rx: &'a Receiver<Msg>, s: &Sources) -> Self {
        let own =
            |lib: &str| s.packages.iter().any(|p| p == lib || p.strip_prefix(lib).is_some_and(|r| r.starts_with('.')));
        let mut exclude: Vec<String> = LIBRARIES.iter().filter(|l| !own(l)).map(|l| format!("{l}.*")).collect();
        exclude.extend((0..4).map(|i| format!("*$$SpringCGLIB$${i}")));
        Self {
            conn,
            rx,
            z: Sizes::default(),
            classes: HashMap::new(),
            fields: HashMap::new(),
            files: HashMap::new(),
            watched: HashSet::new(),
            loaded: vec![],
            wanted: vec![],
            placed: HashMap::new(),
            by_request: HashMap::new(),
            step: None,
            entries: vec![],
            skips: 0,
            depth: Depth::Over,
            halts: VecDeque::new(),
            frames: vec![],
            packages: s.packages.iter().cloned().collect(),
            exclude,
            later: VecDeque::new(),
        }
    }

    pub fn ask(&mut self, set: u8, cmd: u8, o: Out) -> Result<Vec<u8>> {
        self.conn.request(self.rx, set, cmd, &o.b)
    }

    pub fn out(&self) -> Out {
        Out::new(self.z)
    }

    pub fn input<'b>(&self, b: &'b [u8]) -> In<'b> {
        In::new(b, self.z)
    }

    fn run(&mut self, on: &Sink, stop: &mut u64) -> End {
        if self.hello(on).is_err() {
            return End::Gone;
        }
        loop {
            let Some(m) = self.conn.waiting.pop_front().or_else(|| self.rx.recv().ok()) else { return End::Detached };
            let r = match m {
                Msg::Command(Command::Detach) => {
                    // 멈춰 있던 스레드를 모두 풀어 주고 중단점을 지운다.
                    let _ = self.ask(1, 6, self.out());
                    return End::Detached;
                }
                Msg::Command(c) => self.command(c, on, stop),
                Msg::Packet { conn, packet } if conn == self.conn.no => match self.packet(packet, on, stop) {
                    Ok(true) => return End::Gone,
                    r => r.map(|_| ()),
                },
                Msg::Closed { conn } if conn == self.conn.no => return End::Gone,
                // 테스트를 나누어 실행하면 JVM이 여럿일 수 있다. 지금 것이 끝난 뒤에 받는다.
                Msg::Connected(_) => {
                    self.later.push_back(m);
                    Ok(())
                }
                _ => Ok(()),
            };
            if let Err(e) = r
                && e.is_fatal()
            {
                return End::Gone;
            }
        }
    }

    fn hello(&mut self, on: &Sink) -> Result<()> {
        let b = self.ask(1, 7, self.out())?;
        let mut i = self.input(&b);
        let mut n = || i.i32().map(|v| v.clamp(1, 8) as u8);
        self.z = Sizes { field: n()?, method: n()?, object: n()?, class: n()?, frame: n()? };
        let b = self.ask(1, 1, self.out())?;
        let mut i = self.input(&b);
        let (_, _, _) = (i.string()?, i.i32()?, i.i32()?);
        let (version, name) = (i.string()?, i.string()?);
        on(Event::Connected(format!("{name} {version}")));
        let wanted = std::mem::take(&mut self.wanted);
        self.set_breakpoints(wanted, on)
    }

    fn command(&mut self, c: Command, on: &Sink, stop: &mut u64) -> Result<()> {
        match c {
            Command::Breakpoints(b) => self.set_breakpoints(b, on)?,
            Command::Continue => {
                self.clear_step()?;
                self.resume(on, stop)?;
            }
            Command::Step(d) => {
                if let Some(h) = self.halts.front() {
                    let t = h.thread;
                    self.skips = 0;
                    self.depth = d;
                    self.set_step(t, d)?;
                    self.resume(on, stop)?;
                }
            }
            Command::Locals { frame } => {
                let vars = self.locals(frame).or_else(soft)?;
                on(Event::Locals { stop: *stop, frame, vars });
            }
            Command::Children { object } => {
                let vars = self.children(object).or_else(soft)?;
                on(Event::Children { stop: *stop, object, vars });
            }
            Command::Redefine(classes) => match self.redefine(&classes, on) {
                Ok(n) => on(Event::Redefined(Ok(n))),
                Err(e) if e.is_fatal() => return Err(e),
                Err(Error::Vm(code)) => {
                    // JDWP의 오류 번호 가운데 60~72는 새 class 파일을 받아들일 수 없다는 뜻이다.
                    let why = if (63..=72).contains(&code) && code != 68 && code != 69 {
                        Refused::Shape
                    } else {
                        Refused::Other(format!("JDWP {code}"))
                    };
                    on(Event::Redefined(Err(why)));
                }
                Err(e) => on(Event::Redefined(Err(Refused::Other(format!("{e:?}"))))),
            },
            Command::Detach => {}
        }
        Ok(())
    }

    /// 하나라도 받아들일 수 없으면 아무것도 바뀌지 않는다.
    fn redefine(&mut self, classes: &[(String, Vec<u8>)], on: &Sink) -> Result<usize> {
        let mut found = vec![];
        for (name, bytes) in classes {
            let signature = format!("L{};", name.replace('.', "/"));
            let b = self.ask(1, 2, self.out().string(&signature))?;
            let mut i = self.input(&b);
            for _ in 0..i.count()? {
                let (_, id, _) = (i.u8()?, i.class()?, i.i32()?);
                found.push((id, bytes));
            }
        }
        if found.is_empty() {
            return Ok(0);
        }
        let mut o = self.out().i32(found.len() as i32);
        for (id, bytes) in &found {
            o = o.class(*id).i32(bytes.len() as i32).bytes(bytes);
        }
        self.ask(1, 18, o)?;
        // JVM은 바꾼 클래스의 중단점을 지운다. 새 줄 번호를 읽어 다시 건다.
        for (id, _) in &found {
            self.classes.remove(id);
            let gone: Vec<_> = self.placed.keys().filter(|(_, c)| c == id).copied().collect();
            for k in gone {
                for r in self.placed.remove(&k).unwrap_or_default() {
                    self.by_request.remove(&r);
                    self.clear(BREAKPOINT, r)?;
                }
            }
        }
        for (c, tag) in self.loaded.clone() {
            self.place_all(c, tag)?;
        }
        for b in self.wanted.clone() {
            self.report(b.id, on);
        }
        Ok(found.len())
    }

    // ── 중단점 ──────────────────────────────────────────────

    fn set_breakpoints(&mut self, wanted: Vec<Breakpoint>, on: &Sink) -> Result<()> {
        let keep: HashSet<u64> = wanted.iter().filter(|b| self.wanted.contains(b)).map(|b| b.id).collect();
        let gone: Vec<_> = self.placed.keys().filter(|(b, _)| !keep.contains(b)).copied().collect();
        for k in gone {
            for r in self.placed.remove(&k).unwrap_or_default() {
                self.by_request.remove(&r);
                self.clear(BREAKPOINT, r)?;
            }
        }
        self.wanted = wanted;
        let fresh: HashSet<(String, String)> = self
            .wanted
            .iter()
            .map(|b| (b.package.clone(), b.file.clone()))
            .filter(|f| !self.watched.contains(f))
            .collect();
        for f in &fresh {
            // 먼저 지켜보기 시작하고 나서 이미 로드된 것을 찾는다. 그 사이를 놓치지 않는다.
            if !self.watched.iter().any(|(_, w)| *w == f.1) {
                self.watch(&f.1)?;
            }
            self.watched.insert(f.clone());
        }
        if !fresh.is_empty() {
            self.find_loaded(&fresh)?;
        }
        for (c, tag) in self.loaded.clone() {
            self.place_all(c, tag)?;
        }
        for b in self.wanted.clone().iter().filter(|b| !keep.contains(&b.id)) {
            self.report(b.id, on);
        }
        Ok(())
    }

    fn report(&self, id: u64, on: &Sink) {
        let places = self.placed.iter().filter(|((b, _), _)| *b == id).map(|(_, r)| r.len()).sum();
        on(Event::Bound { id, places });
    }

    /// 이 파일에서 나온 클래스가 로드되면 그 스레드를 잠깐 멈추고 알려 달라고 한다.
    fn watch(&mut self, file: &str) -> Result<()> {
        const SOURCE_NAME_MATCH: u8 = 12;
        let o = self.out().u8(CLASS_PREPARE).u8(SUSPEND_THREAD).i32(1).u8(SOURCE_NAME_MATCH).string(file);
        self.ask(15, 1, o).map(|_| ())
    }

    fn find_loaded(&mut self, files: &HashSet<(String, String)>) -> Result<()> {
        let dirs: HashSet<String> = files
            .iter()
            .map(|(p, _)| if p.is_empty() { "L".into() } else { format!("L{}/", p.replace('.', "/")) })
            .collect();
        let b = self.ask(1, 3, self.out())?;
        let mut i = self.input(&b);
        let mut near = vec![];
        for _ in 0..i.count()? {
            let (tag, id, sig, _) = (i.u8()?, i.class()?, i.string()?, i.i32()?);
            let dir = sig.rfind('/').map(|n| &sig[..=n]).unwrap_or("L");
            if dirs.contains(dir) && !self.loaded.iter().any(|(c, _)| *c == id) {
                near.push((id, tag, sig));
            }
        }
        for (id, tag, sig) in near {
            if let Some(f) = self.source_file(id)?
                && self.is_wanted(&sig, &f)
            {
                self.loaded.push((id, tag));
            }
        }
        Ok(())
    }

    fn is_wanted(&self, signature: &str, file: &str) -> bool {
        let (package, _) = split_name(signature);
        self.wanted.iter().any(|b| b.file == file && b.package == package)
    }

    fn source_file(&mut self, class: u64) -> Result<Option<String>> {
        if let Some(f) = self.files.get(&class) {
            return Ok(f.clone());
        }
        let f = match self.ask(2, 7, self.out().class(class)) {
            Ok(b) => Some(self.input(&b).string()?),
            Err(Error::Vm(_)) => None,
            Err(e) => return Err(e),
        };
        self.files.insert(class, f.clone());
        Ok(f)
    }

    fn place_all(&mut self, class: u64, tag: u8) -> Result<()> {
        let c = self.class(class)?;
        for b in self.wanted.clone() {
            let mine = c.file.as_deref() == Some(b.file.as_str()) && c.package == b.package;
            if !mine || self.placed.contains_key(&(b.id, class)) {
                continue;
            }
            let mut requests = vec![];
            for m in &c.methods {
                // 한 줄이 여러 조각으로 나뉘어도 메서드마다 한 번만 멈춘다.
                let Some(index) = m.lines.iter().filter(|(_, l)| *l == b.line).map(|x| x.0).min() else { continue };
                const LOCATION_ONLY: u8 = 7;
                let at = Location { tag, class, method: m.id, index };
                let o = self.out().u8(BREAKPOINT).u8(SUSPEND_ALL).i32(1).u8(LOCATION_ONLY).location(at);
                match self.ask(15, 1, o) {
                    Ok(r) => requests.push(self.input(&r).i32()?),
                    Err(e) if e.is_fatal() => return Err(e),
                    Err(_) => {}
                }
            }
            if !requests.is_empty() {
                self.by_request.extend(requests.iter().map(|r| (*r, b.id)));
                self.placed.insert((b.id, class), requests);
            }
        }
        Ok(())
    }

    fn clear(&mut self, kind: u8, request: i32) -> Result<()> {
        self.ask(15, 2, self.out().u8(kind).i32(request)).map(|_| ()).or_else(soft)
    }

    // ── 클래스 ──────────────────────────────────────────────

    /// 클래스의 메서드와 줄 번호. 프로젝트 코드만 줄 번호를 읽는다.
    pub fn class(&mut self, id: u64) -> Result<Rc<Class>> {
        if let Some(c) = self.classes.get(&id) {
            return Ok(c.clone());
        }
        let b = self.ask(2, 1, self.out().class(id))?;
        let signature = self.input(&b).string()?;
        let (package, name) = split_name(&signature);
        let own = self.packages.contains(&package);
        let mut c = Class { package, name, file: None, methods: vec![], smap: Smap::default() };
        if own {
            c.file = self.source_file(id)?.filter(|f| f.ends_with(".java") || f.ends_with(".kt"));
        }
        let b = self.ask(2, 5, self.out().class(id))?;
        let mut i = self.input(&b);
        for _ in 0..i.count()? {
            let (m, name, _, bits) = (i.method()?, i.string()?, i.string()?, i.i32()?);
            const NATIVE_OR_ABSTRACT: i32 = 0x100 | 0x400;
            let lines = if c.file.is_some() && bits & NATIVE_OR_ABSTRACT == 0 { self.lines(id, m)? } else { vec![] };
            c.methods.push(Method { id: m, name, lines });
        }
        if c.file.as_ref().is_some_and(|f| f.ends_with(".kt")) {
            match self.ask(2, 12, self.out().class(id)) {
                Ok(b) => c.smap = Smap::parse(&self.input(&b).string()?),
                Err(e) if e.is_fatal() => return Err(e),
                Err(_) => {}
            }
        }
        let c = Rc::new(c);
        self.classes.insert(id, c.clone());
        Ok(c)
    }

    fn lines(&mut self, class: u64, method: u64) -> Result<Vec<(u64, u32)>> {
        let b = match self.ask(6, 1, self.out().class(class).method(method)) {
            Ok(b) => b,
            Err(e) if e.is_fatal() => return Err(e),
            Err(_) => return Ok(vec![]),
        };
        let mut i = self.input(&b);
        let _ = (i.i64()?, i.i64()?);
        let mut v = vec![];
        for _ in 0..i.count()? {
            v.push((i.i64()? as u64, i.i32()? as u32));
        }
        v.sort();
        Ok(v)
    }

    // ── 멈춤과 계속 ─────────────────────────────────────────

    /// JVM이 끝났으면 참
    fn packet(&mut self, p: Packet, on: &Sink, stop: &mut u64) -> Result<bool> {
        if p.kind != PacketKind::Command(64, 100) {
            return Ok(false);
        }
        let mut i = self.input(&p.data);
        let policy = i.u8()?;
        let mut halt: Option<Halt> = None;
        let mut prepared = vec![];
        let mut thread = 0;
        for _ in 0..i.count()? {
            let (kind, request) = (i.u8()?, i.i32()?);
            match kind {
                VM_DEATH => return Ok(true),
                VM_START => thread = i.object()?,
                CLASS_PREPARE => {
                    thread = i.object()?;
                    let (tag, id, sig, _) = (i.u8()?, i.class()?, i.string()?, i.i32()?);
                    prepared.push((id, tag, sig));
                }
                BREAKPOINT | STEP | METHOD_ENTRY => {
                    let (t, location) = (i.object()?, i.location()?);
                    let h =
                        halt.get_or_insert(Halt { thread: t, location, breakpoints: vec![], step: false, entry: true });
                    h.entry &= kind == METHOD_ENTRY;
                    match kind {
                        STEP | METHOD_ENTRY => h.step = true,
                        _ => h.breakpoints.extend(self.by_request.get(&request)),
                    }
                }
                _ => return Err(Error::Malformed),
            }
        }
        for (id, tag, sig) in prepared {
            if self.loaded.iter().any(|(c, _)| *c == id) {
                continue;
            }
            if let Some(f) = self.source_file(id).or_else(soft)?
                && self.is_wanted(&sig, &f)
            {
                self.loaded.push((id, tag));
                let before: HashSet<_> = self.placed.keys().map(|k| k.0).collect();
                self.place_all(id, tag).or_else(soft)?;
                let after: HashSet<_> = self.placed.keys().map(|k| k.0).collect();
                after.difference(&before).for_each(|b| self.report(*b, on));
            }
        }
        match halt {
            Some(h) => {
                self.halts.push_back(h);
                // 다른 스레드가 이미 멈춰 있으면 그것을 다 본 다음에 보여준다.
                if self.halts.len() == 1 {
                    self.show(on, stop)?;
                }
            }
            None if policy == SUSPEND_ALL => {
                self.ask(1, 9, self.out())?;
            }
            None if policy == SUSPEND_THREAD => {
                self.ask(11, 3, self.out().object(thread)).map(|_| ()).or_else(soft)?;
            }
            None => {}
        }
        Ok(false)
    }

    /// 맨 앞의 멈춤을 보여준다. 볼 필요 없는 곳이면 넘어가고 다음 멈춤을 본다.
    fn show(&mut self, on: &Sink, stop: &mut u64) -> Result<()> {
        while let Some(h) = self.halts.front() {
            let (thread, at, step) = (h.thread, h.location, h.step && h.breakpoints.is_empty());
            // 프록시에 들어왔을 뿐이면 걸어 둔 것을 그대로 두고 더 간다.
            if h.entry && self.skip(at).is_some() {
                self.halts.pop_front();
                self.ask(1, 9, self.out())?;
                continue;
            }
            if self.step.is_some_and(|(_, t)| t == thread) {
                self.clear_step()?;
            }
            let Some(d) = self.skip(at).filter(|_| step && self.skips < MAX_SKIPS) else {
                return self.stopped(on, stop);
            };
            self.skips += 1;
            self.set_step(thread, d)?;
            self.halts.pop_front();
            self.ask(1, 9, self.out())?;
        }
        Ok(())
    }

    /// 한 줄 실행이 멈출 필요 없는 곳이면, 이어서 갈 방법
    fn skip(&mut self, at: Location) -> Option<Depth> {
        let c = self.class(at.class).ok()?;
        if c.file.is_none() {
            return Some(Depth::Out);
        }
        let inlined = c.line(at).is_none_or(|l| c.smap.is_inlined(l));
        inlined.then_some(Depth::Over)
    }

    fn stopped(&mut self, on: &Sink, stop: &mut u64) -> Result<()> {
        let Some(h) = self.halts.front() else { return Ok(()) };
        let (thread, ids) = (h.thread, h.breakpoints.clone());
        let b = self.ask(11, 1, self.out().object(thread))?;
        let name = self.input(&b).string()?;
        let b = self.ask(11, 6, self.out().object(thread).i32(0).i32(-1))?;
        let mut i = self.input(&b);
        self.frames.clear();
        for _ in 0..i.count()? {
            let f = (i.frame()?, i.location()?);
            self.frames.push(f);
        }
        let mut frames = vec![];
        for (_, l) in self.frames.clone() {
            let c = self.class(l.class)?;
            frames.push(Frame {
                package: c.package.clone(),
                class: c.name.clone(),
                method: c.method(l.method).map(|m| m.name.clone()).unwrap_or_default(),
                file: c.file.clone(),
                line: c.line(l).and_then(|n| c.smap.real(n)),
            });
        }
        *stop += 1;
        on(Event::Stopped(Stop { no: *stop, breakpoints: ids, thread: name, frames }));
        Ok(())
    }

    fn resume(&mut self, on: &Sink, stop: &mut u64) -> Result<()> {
        if self.halts.pop_front().is_none() {
            return Ok(());
        }
        self.frames.clear();
        on(Event::Resumed);
        // 멈춤마다 한 번씩 멈춘 셈이라, 기다리던 멈춤이 남아 있으면 JVM은 아직 멈춰 있다.
        self.ask(1, 9, self.out())?;
        self.show(on, stop)
    }

    fn set_step(&mut self, thread: u64, d: Depth) -> Result<()> {
        self.clear_step()?;
        const STEP_MODIFIER: u8 = 10;
        const CLASS_EXCLUDE: u8 = 6;
        const COUNT: u8 = 1;
        const LINE: i32 = 1;
        // "안으로"는 이 줄이 끝나거나 프로젝트의 메서드에 들어가거나, 먼저 오는 쪽이다.
        // JVM의 단계 실행에 맡기면 프록시와 트랜잭션 처리를 지나는 동안 길을 잃는다.
        let roots = if self.depth == Depth::Into { roots(&self.packages) } else { vec![] };
        let depth = match d {
            Depth::Into if roots.is_empty() => 0,
            Depth::Into | Depth::Over => 1,
            Depth::Out => 2,
        };
        let mut o = self.out().u8(STEP).u8(SUSPEND_ALL).i32(self.exclude.len() as i32 + 2);
        o = o.u8(STEP_MODIFIER).object(thread).i32(LINE).i32(depth);
        for e in &self.exclude {
            o = o.u8(CLASS_EXCLUDE).string(e);
        }
        let b = self.ask(15, 1, o.u8(COUNT).i32(1))?;
        self.step = Some((self.input(&b).i32()?, thread));
        for p in roots {
            const THREAD_ONLY: u8 = 3;
            const CLASS_MATCH: u8 = 5;
            let o = self.out().u8(METHOD_ENTRY).u8(SUSPEND_ALL).i32(2);
            let o = o.u8(THREAD_ONLY).object(thread).u8(CLASS_MATCH).string(&format!("{p}.*"));
            let b = self.ask(15, 1, o)?;
            self.entries.push(self.input(&b).i32()?);
        }
        Ok(())
    }

    fn clear_step(&mut self) -> Result<()> {
        for r in std::mem::take(&mut self.entries) {
            self.clear(METHOD_ENTRY, r)?;
        }
        match self.step.take() {
            Some((r, _)) => self.clear(STEP, r),
            None => Ok(()),
        }
    }

    // ── 변수 ────────────────────────────────────────────────

    fn locals(&mut self, frame: usize) -> Result<Vec<Variable>> {
        let Some(&(id, at)) = self.frames.get(frame) else { return Ok(vec![]) };
        let Some(thread) = self.halts.front().map(|h| h.thread) else { return Ok(vec![]) };
        let mut out = vec![];
        let b = self.ask(16, 3, self.out().object(thread).frame(id))?;
        let this = self.input(&b).value()?;
        if this != Raw::Null {
            out.push(Variable { name: "this".into(), kind: VarKind::This, value: self.describe(this, "", 0)? });
        }
        let b = match self.ask(6, 2, self.out().class(at.class).method(at.method)) {
            Ok(b) => b,
            // `-g` 없이 컴파일한 코드에는 변수 이름이 없다.
            Err(Error::Vm(ABSENT_INFORMATION)) => return Ok(out),
            Err(e) => return Err(e),
        };
        let mut i = self.input(&b);
        let args = i.i32()?;
        let mut slots = vec![];
        for _ in 0..i.count()? {
            let (start, name, sig) = (i.i64()? as u64, i.string()?, i.string()?);
            let (len, slot) = (i.i32()? as u32 as u64, i.i32()?);
            let live = start <= at.index && at.index < start.saturating_add(len);
            if live && name != "this" && !is_compiler_name(&name) {
                slots.push((slot, name, sig));
            }
        }
        slots.sort();
        slots.dedup_by(|a, b| a.0 == b.0);
        if slots.is_empty() {
            return Ok(out);
        }
        let mut o = self.out().object(thread).frame(id).i32(slots.len() as i32);
        for (slot, _, sig) in &slots {
            o = o.i32(*slot).u8(sig.as_bytes().first().copied().unwrap_or(b'L'));
        }
        let b = self.ask(16, 1, o)?;
        let mut i = self.input(&b);
        i.count()?;
        for (slot, name, sig) in slots {
            let kind = if slot < args { VarKind::Argument } else { VarKind::Local };
            let v = i.value()?;
            out.push(Variable { name, kind, value: self.describe(v, &sig, 0)? });
        }
        Ok(out)
    }

    pub fn is_own(&self, package: &str) -> bool {
        self.packages.contains(package)
    }
}

/// 다른 패키지에 들어 있지 않은 맨 위의 패키지들
fn roots(all: &HashSet<String>) -> Vec<String> {
    let inside = |p: &String| all.iter().any(|o| p.strip_prefix(o.as_str()).is_some_and(|r| r.starts_with('.')));
    all.iter().filter(|p| !p.is_empty() && !inside(p)).take(50).cloned().collect()
}

/// Kotlin 컴파일러가 만든 변수. 사용자가 쓴 이름이 아니다.
fn is_compiler_name(n: &str) -> bool {
    n.starts_with("$i$") || n.starts_with("$completion") || n.contains("$iv") || n.starts_with("tmp0_")
}

/// 연결이 끊긴 것이 아니면 빈 값으로 넘어간다.
pub(crate) fn soft<T: Default>(e: Error) -> Result<T> {
    if e.is_fatal() { Err(e) } else { Ok(T::default()) }
}

/// `Lcom/shop/Order$Item;` → (`com.shop`, `Order$Item`)
pub(crate) fn split_name(sig: &str) -> (String, String) {
    let s = sig.strip_prefix('L').and_then(|s| s.strip_suffix(';')).unwrap_or(sig);
    match s.rsplit_once('/') {
        Some((p, n)) => (p.replace('/', "."), n.to_string()),
        None => (String::new(), s.to_string()),
    }
}
