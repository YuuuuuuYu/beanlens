//! 사용자 설정. 프로젝트 폴더가 아니라 사용자 폴더에 저장한다.

use crate::panes::Place;
use beanlens_core::keymap::Imported;
use beanlens_core::run::{ide, server};
use beanlens_core::text::Lang;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    Source,
    Command,
    #[default]
    Split,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    #[default]
    System,
    Light,
    Dark,
}

/// 변경 탭을 무엇으로 묶을까
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangesBy {
    #[default]
    Folder,
    Api,
}

/// 마크다운과 SVG를 무엇으로 볼까
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Code,
    Split,
    #[default]
    Preview,
}

/// 단축키
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Keys {
    #[default]
    IntelliJ,
    Eclipse,
    /// 쓰던 IDE에서 가져온 것
    Imported,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub layout: Layout,
    /// 패널의 자리와 크기
    pub panes: Place,
    pub changes_by: ChangesBy,
    pub look: Look,
    /// `ko`, `en`. 없으면 시스템 언어
    pub lang: Option<String>,
    pub max_agents: usize,
    /// 모든 작업을 합친 메모리 예산(MB)
    pub memory_budget_mb: Option<u64>,
    /// 에이전트 하나의 메모리 상한(MB). 넘으면 끝낸다
    pub agent_memory_mb: Option<u64>,
    /// 에이전트 하나의 시간 상한(분). 넘으면 끝낸다
    pub agent_minutes: Option<u64>,
    /// 마지막으로 실행한 에이전트 명령
    pub agent_command: String,
    pub recent: Vec<PathBuf>,
    /// 고르지 않았으면 프로젝트에 있는 IDE 설정을 보고 정한다
    pub keys: Option<Keys>,
    pub imported: Option<Imported>,
    /// 선택 기능: 소스 위에서 API를 바로 불러 본다
    pub api_call: bool,
    /// 고친 내용을 저절로 저장한다
    pub auto_save: bool,
    /// 프로젝트마다 고른 실행 구성
    pub run: HashMap<PathBuf, String>,
    /// 프로젝트마다 고른 JDK. 없으면 저절로 고른다
    pub jdk: HashMap<PathBuf, PathBuf>,
    /// 프로젝트마다 고른 출력 인코딩. 없으면 저절로 정한다
    pub output: HashMap<PathBuf, String>,
    /// 프로젝트와 실행 구성마다 바꿔 둔 톰캣 설정
    pub servers: HashMap<PathBuf, BTreeMap<String, server::Saved>>,
    /// 프로젝트마다 IDE에서 가져온 설정
    pub ide: HashMap<PathBuf, ide::Options>,
    /// 가져올지 이미 물어본 프로젝트
    pub asked: Vec<PathBuf>,
    /// 비교를 좌우로 나란히 보여준다
    pub split_diff: bool,
    pub view: View,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            layout: Layout::default(),
            panes: Place::default(),
            changes_by: ChangesBy::default(),
            look: Look::default(),
            lang: None,
            max_agents: 1,
            memory_budget_mb: None,
            agent_memory_mb: None,
            agent_minutes: None,
            agent_command: String::new(),
            recent: vec![],
            keys: None,
            imported: None,
            api_call: false,
            auto_save: true,
            run: HashMap::new(),
            jdk: HashMap::new(),
            output: HashMap::new(),
            servers: HashMap::new(),
            ide: HashMap::new(),
            asked: vec![],
            split_diff: false,
            view: View::default(),
        }
    }
}

impl Settings {
    pub fn file() -> Option<PathBuf> {
        // 테스트가 사용자의 설정을 읽거나 바꾸지 않게 한다.
        if cfg!(test) {
            return None;
        }
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let dir = if cfg!(windows) {
            var("APPDATA")?
        } else if cfg!(target_os = "macos") {
            var("HOME")?.join("Library/Application Support")
        } else {
            var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?
        };
        Some(dir.join("beanlens").join("settings.json"))
    }

    /// 읽지 못하면 기본값으로 시작한다. 모르는 항목은 무시한다.
    pub fn load() -> Self {
        let mut s: Self = Self::file()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        s.max_agents = s.max_agents.clamp(1, 32);
        s.panes = s.panes.checked();
        s
    }

    pub fn save(&self) {
        let Some(f) = Self::file() else { return };
        let Ok(b) = serde_json::to_vec_pretty(self) else { return };
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        // 쓰는 도중에 꺼져도 설정이 깨지지 않게 한다.
        let tmp = f.with_extension("tmp");
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(tmp, f);
        }
    }

    pub fn language(&self) -> Lang {
        match self.lang.as_deref() {
            Some("ko") => Lang::Ko,
            Some(_) => Lang::En,
            None => Lang::detect(),
        }
    }

    pub fn opened(&mut self, p: PathBuf) {
        self.recent.retain(|r| *r != p);
        self.recent.insert(0, p);
        self.recent.truncate(8);
        // 목록에서 빠진 프로젝트의 선택도 잊는다.
        self.run.retain(|p, _| self.recent.contains(p));
        self.jdk.retain(|p, _| self.recent.contains(p));
        self.output.retain(|p, _| self.recent.contains(p));
        self.servers.retain(|p, _| self.recent.contains(p));
        self.ide.retain(|p, _| self.recent.contains(p));
        self.asked.retain(|p| self.recent.contains(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_or_partial_files_still_load() {
        let s: Settings = serde_json::from_str(r#"{"layout":"command","unknown":1}"#).unwrap();
        assert_eq!((s.layout, s.max_agents, s.auto_save), (Layout::Command, 1, true));
        let again: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s, again);
    }
}
