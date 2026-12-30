//! 창 프로그램은 오류를 보여 줄 곳이 없어 조용히 사라진다. 까닭을 파일로 남기고 다음에 열 때 알린다.

use crate::settings::Settings;
use std::path::PathBuf;

/// 아직 알리지 않은 기록과, 알린 기록
fn files() -> Option<[PathBuf; 2]> {
    let dir = Settings::file()?.parent()?.to_path_buf();
    Some([dir.join("crash-new.txt"), dir.join("crash.txt")])
}

/// 앞으로 나는 오류를 적어 둔다.
pub fn record() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some([new, _]) = files() {
            let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
            let text = format!("beanlens {} {os} {arch}\n{info}\n", env!("CARGO_PKG_VERSION"));
            let _ = new.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(new, text);
        }
        before(info);
    }));
}

/// 지난번에 오류로 꺼졌으면 그 기록. 한 번만 돌려준다.
pub fn last() -> Option<PathBuf> {
    let [new, told] = files()?;
    std::fs::rename(new, &told).ok().map(|()| told)
}
