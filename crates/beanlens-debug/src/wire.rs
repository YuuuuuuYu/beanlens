//! JDWP 꾸러미의 모양과 연결. 상대가 보낸 길이와 개수는 믿지 않는다.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

const HANDSHAKE: &[u8; 14] = b"JDWP-Handshake";
/// 이보다 큰 답은 버린다. 아주 긴 문자열 하나가 메모리를 다 쓰지 않게 한다.
const MAX_PACKET: usize = 32 * 1024 * 1024;
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// JVM이 알려준 오류 번호
    Vm(u16),
    TooLarge,
    /// 연결이 끊겼거나 답이 없다. 더 쓸 수 없다
    Closed(String),
    /// 답의 모양이 맞지 않는다
    Malformed,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn is_fatal(&self) -> bool {
        matches!(self, Error::Closed(_))
    }
}

/// 세션 스레드가 받는 모든 것
pub enum Msg {
    Command(crate::Command),
    Connected(TcpStream),
    Packet { conn: u32, packet: Packet },
    Closed { conn: u32 },
    CannotConnect(String),
}

pub struct Packet {
    pub id: u32,
    pub kind: PacketKind,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketKind {
    Reply(u16),
    Command(u8, u8),
    TooLarge,
}

pub fn handshake(s: &mut TcpStream) -> io::Result<()> {
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.write_all(HANDSHAKE)?;
    let mut b = [0; 14];
    s.read_exact(&mut b)?;
    s.set_read_timeout(None)?;
    if &b == HANDSHAKE { Ok(()) } else { Err(io::Error::new(io::ErrorKind::InvalidData, "not a JVM debug port")) }
}

fn read_packet(s: &mut impl Read) -> io::Result<Packet> {
    let mut h = [0; 11];
    s.read_exact(&mut h)?;
    let len = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
    let body = len.checked_sub(11).ok_or(io::ErrorKind::InvalidData)?;
    let id = u32::from_be_bytes([h[4], h[5], h[6], h[7]]);
    if body > MAX_PACKET {
        io::copy(&mut s.take(body as u64), &mut io::sink())?;
        return Ok(Packet { id, kind: PacketKind::TooLarge, data: vec![] });
    }
    // 길이를 믿고 한 번에 잡지 않는다. 실제로 온 만큼만 늘어난다.
    let mut data = Vec::with_capacity(body.min(64 * 1024));
    if s.take(body as u64).read_to_end(&mut data)? != body {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let kind = if h[8] & 0x80 != 0 {
        PacketKind::Reply(u16::from_be_bytes([h[9], h[10]]))
    } else {
        PacketKind::Command(h[9], h[10])
    };
    Ok(Packet { id, kind, data })
}

/// JVM과의 연결 하나. 답을 기다리는 동안 들어온 다른 소식은 모아 둔다.
pub struct Conn {
    pub no: u32,
    stream: TcpStream,
    next: u32,
    pub waiting: VecDeque<Msg>,
}

impl Conn {
    pub fn new(no: u32, stream: TcpStream, tx: Sender<Msg>) -> io::Result<Self> {
        let mut r = io::BufReader::with_capacity(16 * 1024, stream.try_clone()?);
        std::thread::Builder::new().name("jdwp".into()).stack_size(256 * 1024).spawn(move || {
            while let Ok(packet) = read_packet(&mut r) {
                if tx.send(Msg::Packet { conn: no, packet }).is_err() {
                    return;
                }
            }
            let _ = tx.send(Msg::Closed { conn: no });
        })?;
        Ok(Self { no, stream, next: 1, waiting: VecDeque::new() })
    }

    pub fn close(&self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }

    pub fn request(&mut self, rx: &Receiver<Msg>, set: u8, cmd: u8, data: &[u8]) -> Result<Vec<u8>> {
        let id = self.next;
        self.next += 1;
        let mut b = Vec::with_capacity(11 + data.len());
        b.extend((11 + data.len() as u32).to_be_bytes());
        b.extend(id.to_be_bytes());
        b.extend([0, set, cmd]);
        b.extend(data);
        self.stream.write_all(&b).map_err(|e| Error::Closed(e.to_string()))?;
        let limit = Instant::now() + REPLY_TIMEOUT;
        loop {
            let left = limit.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(Msg::Packet { conn, packet }) if conn == self.no && packet.id == id => match packet.kind {
                    PacketKind::Reply(0) => return Ok(packet.data),
                    PacketKind::Reply(e) => return Err(Error::Vm(e)),
                    PacketKind::TooLarge => return Err(Error::TooLarge),
                    // JVM이 보낸 명령의 번호가 우리 번호와 겹칠 수 있다.
                    PacketKind::Command(..) => self.waiting.push_back(Msg::Packet { conn, packet }),
                },
                Ok(Msg::Closed { conn }) if conn == self.no => {
                    self.waiting.push_back(Msg::Closed { conn });
                    return Err(Error::Closed("disconnected".into()));
                }
                Ok(m) => self.waiting.push_back(m),
                Err(RecvTimeoutError::Timeout) => return Err(Error::Closed("no reply from the JVM".into())),
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Closed("disconnected".into())),
            }
        }
    }
}

/// 식별자의 크기는 JVM마다 다를 수 있다.
#[derive(Debug, Clone, Copy)]
pub struct Sizes {
    pub field: u8,
    pub method: u8,
    pub object: u8,
    pub class: u8,
    pub frame: u8,
}

impl Default for Sizes {
    fn default() -> Self {
        Self { field: 8, method: 8, object: 8, class: 8, frame: 8 }
    }
}

pub struct In<'a> {
    b: &'a [u8],
    z: Sizes,
}

impl<'a> In<'a> {
    pub fn new(b: &'a [u8], z: Sizes) -> Self {
        Self { b, z }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.b.len() < n {
            return Err(Error::Malformed);
        }
        let (a, rest) = self.b.split_at(n);
        self.b = rest;
        Ok(a)
    }

    fn uint(&mut self, n: u8) -> Result<u64> {
        if n > 8 {
            return Err(Error::Malformed);
        }
        Ok(self.take(n as usize)?.iter().fold(0, |a, b| a << 8 | *b as u64))
    }

    pub fn u8(&mut self) -> Result<u8> {
        self.uint(1).map(|v| v as u8)
    }

    pub fn u16(&mut self) -> Result<u16> {
        self.uint(2).map(|v| v as u16)
    }

    pub fn i32(&mut self) -> Result<i32> {
        self.uint(4).map(|v| v as i32)
    }

    pub fn i64(&mut self) -> Result<i64> {
        self.uint(8).map(|v| v as i64)
    }

    /// 목록의 개수. 남은 바이트보다 많을 수는 없다.
    pub fn count(&mut self) -> Result<usize> {
        let n = self.i32()?;
        if n < 0 || n as usize > self.b.len() { Err(Error::Malformed) } else { Ok(n as usize) }
    }

    pub fn object(&mut self) -> Result<u64> {
        self.uint(self.z.object)
    }

    pub fn class(&mut self) -> Result<u64> {
        self.uint(self.z.class)
    }

    pub fn method(&mut self) -> Result<u64> {
        self.uint(self.z.method)
    }

    pub fn field(&mut self) -> Result<u64> {
        self.uint(self.z.field)
    }

    pub fn frame(&mut self) -> Result<u64> {
        self.uint(self.z.frame)
    }

    pub fn string(&mut self) -> Result<String> {
        let n = self.i32()?;
        let b = self.take(usize::try_from(n).map_err(|_| Error::Malformed)?)?;
        Ok(modified_utf8(b))
    }

    pub fn location(&mut self) -> Result<Location> {
        Ok(Location { tag: self.u8()?, class: self.class()?, method: self.method()?, index: self.i64()? as u64 })
    }

    pub fn value(&mut self) -> Result<Raw> {
        let tag = self.u8()?;
        self.untagged(tag)
    }

    pub fn untagged(&mut self, tag: u8) -> Result<Raw> {
        Ok(match tag {
            b'Z' => Raw::Bool(self.u8()? != 0),
            b'B' => Raw::Int(self.u8()? as i8 as i64),
            b'S' => Raw::Int(self.u16()? as i16 as i64),
            b'I' => Raw::Int(self.i32()? as i64),
            b'J' => Raw::Int(self.i64()?),
            b'C' => Raw::Char(self.u16()?),
            b'F' => Raw::Float(f32::from_bits(self.i32()? as u32)),
            b'D' => Raw::Double(f64::from_bits(self.i64()? as u64)),
            b'V' => Raw::Void,
            _ => match self.object()? {
                0 => Raw::Null,
                id => Raw::Object(tag, id),
            },
        })
    }
}

/// JVM은 보충 문자를 대리 쌍 그대로 세 바이트씩 적고, 0은 두 바이트로 적는다.
fn modified_utf8(b: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(b)
        && !s.contains('\u{0}')
    {
        return s.to_string();
    }
    let mut units: Vec<u16> = vec![];
    let mut i = 0;
    let at = |i: usize| b.get(i).copied().unwrap_or(0) as u16 & 0x3f;
    while i < b.len() {
        let c = b[i] as u16;
        let (u, n) = match c {
            0..=0x7f => (c, 1),
            0xc0..=0xdf => ((c & 0x1f) << 6 | at(i + 1), 2),
            0xe0..=0xef => ((c & 0x0f) << 12 | at(i + 1) << 6 | at(i + 2), 3),
            _ => (0xfffd, 1),
        };
        units.push(u);
        i += n;
    }
    String::from_utf16_lossy(&units)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Raw {
    Bool(bool),
    Int(i64),
    Char(u16),
    Float(f32),
    Double(f64),
    Void,
    Null,
    /// 종류(`L`, `s`, `[` 등)와 객체 번호
    Object(u8, u64),
}

impl Raw {
    pub fn object(self) -> Option<u64> {
        if let Raw::Object(_, id) = self { Some(id) } else { None }
    }

    pub fn int(self) -> Option<i64> {
        match self {
            Raw::Int(i) => Some(i),
            Raw::Bool(b) => Some(b as i64),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location {
    pub tag: u8,
    pub class: u64,
    pub method: u64,
    pub index: u64,
}

pub struct Out {
    pub b: Vec<u8>,
    z: Sizes,
}

impl Out {
    pub fn new(z: Sizes) -> Self {
        Self { b: vec![], z }
    }

    fn uint(mut self, v: u64, n: u8) -> Self {
        self.b.extend(&v.to_be_bytes()[8 - n.min(8) as usize..]);
        self
    }

    pub fn u8(self, v: u8) -> Self {
        self.uint(v as u64, 1)
    }

    pub fn i32(self, v: i32) -> Self {
        self.uint(v as u32 as u64, 4)
    }

    pub fn object(self, v: u64) -> Self {
        let n = self.z.object;
        self.uint(v, n)
    }

    pub fn class(self, v: u64) -> Self {
        let n = self.z.class;
        self.uint(v, n)
    }

    pub fn method(self, v: u64) -> Self {
        let n = self.z.method;
        self.uint(v, n)
    }

    pub fn field(self, v: u64) -> Self {
        let n = self.z.field;
        self.uint(v, n)
    }

    pub fn frame(self, v: u64) -> Self {
        let n = self.z.frame;
        self.uint(v, n)
    }

    pub fn bytes(mut self, v: &[u8]) -> Self {
        self.b.extend_from_slice(v);
        self
    }

    pub fn string(self, s: &str) -> Self {
        let mut o = self.i32(s.len() as i32);
        o.b.extend(s.as_bytes());
        o
    }

    pub fn location(self, l: Location) -> Self {
        self.u8(l.tag).class(l.class).method(l.method).uint(l.index, 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_with_bad_lengths_are_refused() {
        let short = [0u8, 0, 0, 5, 0, 0, 0, 1, 0x80, 0, 0];
        assert!(read_packet(&mut &short[..]).is_err());
        // 길이는 크지만 내용이 없다
        let lie = [0x01, 0, 0, 0, 0, 0, 0, 1, 0x80, 0, 0, 1, 2];
        assert!(read_packet(&mut &lie[..]).is_err());
        let mut i = In::new(&[0x7f, 0xff, 0xff, 0xff], Sizes::default());
        assert_eq!(i.count(), Err(Error::Malformed));
        let mut i = In::new(&[0xff, 0xff, 0xff, 0xff], Sizes::default());
        assert_eq!(i.string(), Err(Error::Malformed));
    }

    #[test]
    fn jvm_strings() {
        assert_eq!(modified_utf8("주문".as_bytes()), "주문");
        // 😀 = D83D DE00
        assert_eq!(modified_utf8(&[0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80]), "😀");
        assert_eq!(modified_utf8(&[b'a', 0xc0, 0x80, b'b']), "a\u{0}b");
        modified_utf8(&[0xe0]);
    }

    #[test]
    fn values_round_trip() {
        let z = Sizes { object: 4, ..Default::default() };
        let b = Out::new(z).u8(b'L').object(7).u8(b'I').i32(-2).b;
        let mut i = In::new(&b, z);
        assert_eq!(i.value(), Ok(Raw::Object(b'L', 7)));
        assert_eq!(i.value(), Ok(Raw::Int(-2)));
        assert_eq!(i.value(), Err(Error::Malformed));
    }
}
