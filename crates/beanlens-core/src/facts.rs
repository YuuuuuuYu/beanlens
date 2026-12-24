//! 파일 하나에서 뽑은 사실. Java와 Kotlin이 같은 구조를 쓴다.
//! 다른 파일을 보지 않으므로 병렬로 만들고 그대로 재사용할 수 있다.

use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Java,
    Kotlin,
}

#[derive(Debug, Clone, Default)]
pub struct SourceFacts {
    pub package: String,
    pub imports: Vec<Import>,
    pub types: Vec<TypeDecl>,
    /// 문법 오류가 있어 일부를 읽지 못했을 수 있다.
    pub partial: bool,
    /// 공백과 주석을 뺀 파일 전체의 지문
    pub fp: u64,
}

#[derive(Debug, Clone)]
pub struct Import {
    /// `a.b.C`, 와일드카드면 `a.b`
    pub path: String,
    pub alias: Option<String>,
    pub wildcard: bool,
    pub is_static: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct TypeRef {
    /// 제네릭을 뺀 이름. 소스에 적힌 그대로(단순 이름 또는 전체 이름).
    pub name: String,
    pub args: Vec<TypeRef>,
}

impl TypeRef {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), args: vec![] }
    }

    pub fn simple(&self) -> &str {
        self.name.rsplit('.').next().unwrap_or(&self.name)
    }

    pub fn display(&self) -> String {
        if self.args.is_empty() {
            return self.simple().to_string();
        }
        let args: Vec<_> = self.args.iter().map(|a| a.display()).collect();
        format!("{}<{}>", self.simple(), args.join(", "))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Str(String),
    /// 상수나 변수 참조: `PREFIX`, `Paths.ORDER`
    Ref(String),
    Concat(Vec<Expr>),
    List(Vec<Expr>),
    Annotation(Box<Annotation>),
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub name: String,
    pub args: Vec<(String, Expr)>,
    pub line: u32,
}

impl Annotation {
    pub fn simple(&self) -> &str {
        self.name.rsplit('.').next().unwrap_or(&self.name)
    }

    pub fn arg(&self, name: &str) -> Option<&Expr> {
        self.args.iter().find(|(n, _)| n == name).map(|(_, e)| e)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeKind {
    Class,
    Interface,
    Enum,
    Record,
    Object,
    Annotation,
}

#[derive(Debug, Clone)]
pub struct TypeDecl {
    /// 중첩 타입이면 `Outer.Inner`
    pub name: String,
    pub kind: TypeKind,
    pub is_abstract: bool,
    pub annotations: Vec<Annotation>,
    pub type_params: Vec<String>,
    pub supers: Vec<TypeRef>,
    pub fields: Vec<FieldDecl>,
    pub methods: Vec<MethodDecl>,
    pub line: u32,
    pub end_line: u32,
    /// 애너테이션, 상속 등 선언부만의 지문
    pub header_fp: u64,
}

#[derive(Debug, Clone)]
pub struct FieldDecl {
    pub name: String,
    pub ty: Option<TypeRef>,
    pub annotations: Vec<Annotation>,
    pub init: Option<Expr>,
    pub is_static: bool,
    pub line: u32,
    pub end_line: u32,
    pub fp: u64,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: Option<TypeRef>,
    pub annotations: Vec<Annotation>,
}

#[derive(Debug, Clone)]
pub struct MethodDecl {
    /// 생성자는 `<init>`
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Option<TypeRef>,
    pub annotations: Vec<Annotation>,
    pub is_private: bool,
    pub has_body: bool,
    pub locals: Vec<Local>,
    pub calls: Vec<Call>,
    /// 본문에 나오는 자기 클래스의 필드 이름
    pub uses: Vec<String>,
    pub line: u32,
    pub end_line: u32,
    /// 공백과 주석을 뺀 토큰 지문
    pub fp: u64,
}

#[derive(Debug, Clone)]
pub struct Local {
    pub name: String,
    pub ty: Option<TypeRef>,
    pub init: Option<Recv>,
}

#[derive(Debug, Clone)]
pub struct Call {
    pub recv: Recv,
    pub name: String,
    /// 메서드 참조(`a::b`)면 `None`
    pub argc: Option<usize>,
    pub arg0: Option<Expr>,
    pub line: u32,
}

/// 호출 대상(점 앞부분).
#[derive(Debug, Clone)]
pub enum Recv {
    Implicit,
    This,
    Super,
    /// `a`, `a.b` (변수 또는 타입 이름)
    Path(Vec<String>),
    New(TypeRef),
    /// 앞선 호출의 결과
    Call {
        recv: Box<Recv>,
        name: String,
        argc: usize,
    },
    Unknown,
}

/// 공백 차이를 무시하고 토큰 목록의 지문을 만든다.
pub fn fingerprint<'a>(tokens: impl IntoIterator<Item = &'a str>) -> u64 {
    let mut h = DefaultHasher::new();
    for t in tokens {
        t.hash(&mut h);
    }
    h.finish()
}
