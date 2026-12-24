//! IDE 설정 파일을 읽기 위한 작은 나무. DTD와 외부 개체는 풀지 않는다.

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

/// 이보다 깊은 파일은 IDE가 만든 것이 아니다.
const MAX_DEPTH: usize = 64;

#[derive(Debug, Default, Clone)]
pub struct El {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<El>,
}

impl El {
    pub fn attr(&self, n: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str())
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a El> {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// 깊이에 상관없이 이름이 같은 첫 요소들
    pub fn find<'a>(&'a self, name: &str, out: &mut Vec<&'a El>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            } else {
                c.find(name, out);
            }
        }
    }

    /// IntelliJ: `<option name="KEY" value="…"/>`
    pub fn option(&self, key: &str) -> Option<&str> {
        self.option_el(key).and_then(|o| o.attr("value")).filter(|v| !v.trim().is_empty())
    }

    pub fn option_el(&self, key: &str) -> Option<&El> {
        self.all("option").find(|o| o.attr("name") == Some(key))
    }

    /// `<option name="KEY"><list><option value="…"/></list></option>`
    pub fn list(&self, key: &str) -> Vec<String> {
        let mut v = vec![];
        for o in self.option_el(key).into_iter().flat_map(|o| &o.children) {
            v.extend(o.all("option").filter_map(|x| x.attr("value")).map(str::to_string));
        }
        v
    }

    /// `<option name="KEY"><map><entry key="…" value="…"/></map></option>`
    pub fn map(&self, key: &str) -> Vec<(String, String)> {
        let mut v = vec![];
        for m in self.option_el(key).into_iter().flat_map(|o| o.all("map")) {
            v.extend(
                m.all("entry")
                    .filter_map(|e| Some((e.attr("key")?.to_string(), e.attr("value").unwrap_or("").to_string()))),
            );
        }
        v
    }
}

fn element(e: &BytesStart) -> El {
    El {
        name: e.name().as_ref().to_string(),
        attrs: e
            .attributes()
            .flatten()
            .map(|a| {
                let v = a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|v| v.into_owned());
                (a.key.as_ref().to_string(), v.unwrap_or_else(|_| a.value.to_string()))
            })
            .collect(),
        children: vec![],
    }
}

/// 뿌리 요소를 돌려준다. 잘못된 XML이면 `None`.
pub fn parse(src: &str) -> Option<El> {
    let mut r = Reader::from_str(src);
    let mut stack = vec![El::default()];
    loop {
        match r.read_event().ok()? {
            Event::Start(e) => {
                if stack.len() > MAX_DEPTH {
                    return None;
                }
                stack.push(element(&e));
            }
            Event::Empty(e) => stack.last_mut()?.children.push(element(&e)),
            Event::End(_) => {
                let done = stack.pop()?;
                stack.last_mut()?.children.push(done);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    (stack.len() == 1).then(|| stack.pop()).flatten()?.children.into_iter().next()
}
