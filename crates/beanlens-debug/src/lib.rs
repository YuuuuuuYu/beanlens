//! JVM에 직접 붙는 작은 디버거.
//!
//! 세션 스레드 하나가 JDWP를 맡고, 부르는 쪽과는 [`Command`]와 [`Event`]만 주고받는다.
//! 그래서 JVM이 멈추거나 답하지 않아도 화면은 멈추지 않는다.
//! JVM 안의 메서드는 부르지 않는다. 값을 보는 일이 프로그램의 동작을 바꾸지 않는다.

mod session;
mod smap;
mod value;
mod wire;

use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use wire::Msg;

/// 소스의 한 줄에 거는 중단점
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Breakpoint {
    pub id: u64,
    pub package: String,
    /// `OrderService.java`
    pub file: String,
    pub line: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    Into,
    Over,
    Out,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// 전체 목록을 준다. 빠진 것은 풀고 새 것은 건다
    Breakpoints(Vec<Breakpoint>),
    Continue,
    Step(Depth),
    /// 멈춘 스레드에서 이 프레임의 변수를 읽는다
    Locals {
        frame: usize,
    },
    /// 객체의 안쪽을 읽는다
    Children {
        object: u64,
    },
    /// 떠 있는 채로 클래스를 새 것으로 바꿔 끼운다(핫스왑). `com.shop.Order$Item` 같은 이름과 class 파일의 내용
    Redefine(Vec<(String, Vec<u8>)>),
    Detach,
}

/// 바꿔 끼우지 못한 까닭
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// 메서드나 필드를 더하거나 빼는 것처럼 JVM이 바꿔 끼울 수 없는 변경
    Shape,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// JVM이 연결됐다. JVM의 이름과 버전
    Connected(String),
    /// 이 중단점이 실제로 걸린 곳의 수. 0이면 아직 찾지 못했다
    Bound {
        id: u64,
        places: usize,
    },
    Stopped(Stop),
    Resumed,
    Locals {
        stop: u64,
        frame: usize,
        vars: Vec<Variable>,
    },
    Children {
        stop: u64,
        object: u64,
        vars: Vec<Variable>,
    },
    /// 바꿔 끼운 클래스의 수. 아직 읽지 않은 클래스는 세지 않는다. 다음에 읽을 때 새 것을 읽는다
    Redefined(std::result::Result<usize, Refused>),
    /// 연결된 JVM이 끝났다. 기다리는 방식이면 다음 JVM을 계속 기다린다
    Disconnected,
    /// 더 이상 쓸 수 없다
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    /// 멈출 때마다 커진다. 늦게 온 답을 가려내는 데 쓴다
    pub no: u64,
    /// 걸린 중단점. 비어 있으면 한 줄 실행으로 멈췄다
    pub breakpoints: Vec<u64>,
    pub thread: String,
    pub frames: Vec<Frame>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub package: String,
    /// 패키지를 뺀 이름. `OrderService`, `OrderService$1`
    pub class: String,
    pub method: String,
    /// 프로젝트의 코드일 때만 채운다
    pub file: Option<String>,
    pub line: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarKind {
    This,
    Argument,
    Local,
    Field,
    /// 목록이나 배열의 한 칸
    Item,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub kind: VarKind,
    pub value: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Value {
    /// 실제 값의 타입. `ArrayList`, `int`
    pub ty: String,
    /// 읽기 쉽게 만든 값. 만들 수 없으면 비어 있다
    pub text: String,
    /// 목록, 맵, 배열의 크기
    pub len: Option<usize>,
    pub note: Option<Note>,
    /// 있으면 안쪽을 펼쳐 볼 수 있다
    pub object: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    /// Hibernate가 아직 읽어 오지 않았다. 여기서 읽지 않는다
    NotLoaded,
    /// Spring이나 라이브러리가 감싼 객체
    Proxy,
}

/// 세션이 알아야 하는 프로젝트 정보
#[derive(Debug, Clone, Default)]
pub struct Sources {
    /// 프로젝트의 패키지. 이 안의 코드만 소스를 보여주고 한 줄씩 실행한다
    pub packages: Vec<String>,
}

pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;

/// 떨어뜨리면 연결을 끊는다. JVM은 계속 돈다.
pub struct Debugger {
    tx: Sender<Msg>,
    stop: Arc<AtomicBool>,
    port: Option<u16>,
}

impl Debugger {
    /// 빈 포트에서 JVM이 접속해 오기를 기다린다. 이 컴퓨터에서만 접속할 수 있다.
    pub fn listen(sources: Sources, on: Sink) -> io::Result<(Self, u16)> {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = l.local_addr()?.port();
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (t, s) = (tx.clone(), stop.clone());
        std::thread::Builder::new().name("jdwp-listen".into()).stack_size(128 * 1024).spawn(move || {
            for c in l.incoming() {
                if s.load(Ordering::Relaxed) {
                    break;
                }
                // JVM이 아닌 것이 접속하면 무시하고 계속 기다린다.
                if let Ok(mut c) = c
                    && wire::handshake(&mut c).is_ok()
                    && t.send(Msg::Connected(c)).is_err()
                {
                    break;
                }
            }
        })?;
        session::start(rx, tx.clone(), sources, on, true)?;
        Ok((Self { tx, stop, port: Some(port) }, port))
    }

    /// 떠 있는 JVM에 접속한다. 결과는 [`Event`]로 알린다.
    pub fn attach(host: &str, port: u16, sources: Sources, on: Sink) -> io::Result<Self> {
        let (tx, rx) = channel();
        let (t, host) = (tx.clone(), host.to_string());
        std::thread::Builder::new().name("jdwp-attach".into()).spawn(move || {
            let r = (host.as_str(), port).to_socket_addrs().and_then(|all| {
                let mut last = io::Error::from(io::ErrorKind::AddrNotAvailable);
                for a in all {
                    match TcpStream::connect_timeout(&a, Duration::from_secs(5)) {
                        Ok(mut s) => return wire::handshake(&mut s).map(|_| s),
                        Err(e) => last = e,
                    }
                }
                Err(last)
            });
            let _ = t.send(match r {
                Ok(s) => Msg::Connected(s),
                Err(e) => Msg::CannotConnect(format!("{host}:{port}: {e}")),
            });
        })?;
        session::start(rx, tx.clone(), sources, on, false)?;
        Ok(Self { tx, stop: Arc::new(AtomicBool::new(false)), port: None })
    }

    pub fn send(&self, c: Command) {
        let _ = self.tx.send(Msg::Command(c));
    }
}

impl Drop for Debugger {
    fn drop(&mut self) {
        self.send(Command::Detach);
        self.stop.store(true, Ordering::Relaxed);
        if let Some(p) = self.port {
            // 기다리는 스레드를 깨워 끝낸다.
            let _ = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, p).into(), Duration::from_millis(200));
        }
    }
}
