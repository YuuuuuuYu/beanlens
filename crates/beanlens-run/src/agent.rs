//! 이름으로 에이전트를 알아본다. 쓰임은 그림과 "에이전트에 넣기"뿐이라, 모르는 이름이어도 실행은 똑같다.

use std::ffi::{OsStr, OsString};

/// 터미널에서 쓰는 코딩 에이전트. 실행 파일의 이름과 npm 꾸러미의 이름
const NAMES: [&str; 24] = [
    "aider",
    "amp",
    "auggie",
    "claude",
    "claude-code",
    "cline",
    "codex",
    "copilot",
    "crush",
    "cursor-agent",
    "droid",
    "gemini",
    "gemini-cli",
    "goose",
    "grok",
    "kilocode",
    "kimi",
    "kiro-cli",
    "openhands",
    "opencode",
    "opencode-ai",
    "plandex",
    "qwen",
    "qwen-code",
];

/// 다른 프로그램을 대신 띄워 주는 것. 그다음 낱말을 본다
const LAUNCHERS: [&str; 12] =
    ["bunx", "call", "caffeinate", "dlx", "env", "exec", "npx", "pnpm", "sudo", "time", "winpty", "uvx"];

/// 폴더, 확장자, npm의 범위와 버전을 뗀 이름
fn bare(word: &str) -> &str {
    let word = word.trim_matches(['"', '\'']);
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let name = name.split_once('@').map_or(name, |(n, _)| n);
    [".exe", ".cmd", ".ps1"].iter().find_map(|e| name.strip_suffix(e)).unwrap_or(name)
}

/// 셸에 친 명령이 에이전트를 띄우는가: `claude`, `npx @openai/codex`, `cd api && gemini -p "…"`
pub fn is_agent(command: &str) -> bool {
    command.split(['&', '|', ';', '\n']).any(|part| {
        part.split_whitespace()
            .find(|w| !w.starts_with('-') && !w.contains('=') && !LAUNCHERS.contains(&bare(w)))
            .is_some_and(|w| NAMES.contains(&bare(w)))
    })
}

/// 스크립트로 만든 에이전트를 돌리는 것. 프로세스의 이름만으로는 알 수 없다
const RUNTIMES: [&str; 4] = ["node", "bun", "deno", "python"];

/// 떠 있는 프로세스가 에이전트인가
pub(crate) fn is_agent_process(name: &OsStr, argv: &[OsString]) -> bool {
    let Some(name) = name.to_str().map(bare) else { return false };
    let runtime = RUNTIMES.iter().any(|r| name.starts_with(r));
    let script = || argv.iter().skip(1).filter_map(|a| a.to_str()).find(|a| !a.starts_with('-'));
    NAMES.contains(&name) || runtime && script().is_some_and(is_agent_script)
}

/// `~/.local/bin/aider`, `…/node_modules/@google/gemini-cli/dist/index.js`
fn is_agent_script(path: &str) -> bool {
    let inside = path.rsplit_once("node_modules").map(|(_, rest)| rest);
    let package = inside.and_then(|r| r.split(['/', '\\']).find(|p| !p.is_empty() && !p.starts_with('@')));
    NAMES.contains(&package.unwrap_or_else(|| bare(path)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn knows_agents_however_they_are_started() {
        for c in [
            "claude",
            "claude -p \"고쳐줘 & 테스트\"",
            "npx -y @anthropic-ai/claude-code@latest",
            "pnpm dlx @openai/codex",
            "cd api && ANTHROPIC_MODEL=x claude --resume",
            r#""C:\Users\홍 길동\claude.cmd" --help"#,
            r"C:\tools\codex.exe",
            "~/.local/bin/gemini",
        ] {
            // 빈칸이 든 경로는 낱말이 나뉘어 알아보지 못한다. 실행에는 상관없다.
            assert_eq!(is_agent(c), !c.contains("홍 길동"), "{c}");
        }
        for c in
            ["", "./gradlew bootRun", "git log --grep claude", "echo claude", "cat claude.md", "npm run codex-test"]
        {
            assert!(!is_agent(c), "{c}");
        }
    }

    #[test]
    fn knows_running_agents() {
        let is = |line: &str| {
            let argv: Vec<OsString> = line.split(' ').map(OsString::from).collect();
            is_agent_process(Path::new(&argv[0]).file_name().unwrap(), &argv)
        };
        for l in [
            "claude",
            "codex.exe --full-auto",
            "node --no-warnings /usr/bin/gemini",
            "python3.12 /home/u/.local/bin/aider --model x",
            r"node.exe C:\npm\node_modules\@google\gemini-cli\dist\index.js",
        ] {
            assert!(is(l), "{l}");
        }
        for l in ["node /home/claude/server.js", "node", "cat claude", "python3 -m http.server", "vim aider"] {
            assert!(!is(l), "{l}");
        }
    }
}
