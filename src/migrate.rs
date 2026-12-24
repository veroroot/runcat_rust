//! 0.3.x 까지의 이름(RunCat)으로 저장된 설정을 0.4.0 의 새 이름(TrayPaws)으로 한 번만 옮긴다.
//!
//! - 공통: 설정 · 알림 기록 · 사용자 러너 폴더 `RunCat-Rust` → `TrayPaws`
//! - macOS: NSUserDefaults (번들 ID 마다 따로 저장된다). 로그인 항목은 macOS 가 앱마다 관리해 옮길 수 없다.
//! - Windows: 자동 실행 등록 (설치 파일을 쓰지 않은 경우. 설치 파일은 예전 앱을 제거하면서 처리한다)
//!
//! 예전 폴더는 지우지 않는다: 0.3.x 로 돌아가도 설정이 남아 있도록.

use std::fs;
use std::path::Path;

use crate::notify::app_data_dir;

const OLD_DIR: &str = "RunCat-Rust";

/// 설정을 읽기 전에(언어 설정 포함), 예전 앱이 실행 중이 아닐 때 부른다.
pub fn run() {
    if let Some(base) = app_data_dir() {
        copy_once(&base.join(OLD_DIR), &base.join("TrayPaws"));
    }
    #[cfg(target_os = "macos")]
    if crate::appkit::running_from_app_bundle() {
        crate::appkit::defaults_import(
            "local.runcat.rust",
            "importedRunCatSettings",
            &[("RunCatRunner", "TrayPawsRunner"), ("RunCatMetrics", "TrayPawsMetrics")],
        );
    }
    #[cfg(windows)]
    crate::win::sys::migrate_registry();
}

/// 새 폴더가 없을 때만 통째로 복사한다. 임시 폴더에 다 복사한 뒤 이름을 바꿔, 도중에 꺼져도 다음에 다시 시도한다.
fn copy_once(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    let tmp = new.with_extension("importing");
    let _ = fs::remove_dir_all(&tmp);
    if copy_dir(old, &tmp, 1).is_err() || fs::rename(&tmp, new).is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
}

/// `depth`: 더 내려갈 하위 폴더 단계 (runner 폴더 하나뿐이다)
fn copy_dir(from: &Path, to: &Path, depth: usize) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)?.flatten() {
        let (src, name) = (entry.path(), entry.file_name());
        if src.is_dir() {
            if depth > 0 {
                copy_dir(&src, &to.join(&name), depth - 1)?;
            }
        } else if name != "사용법.txt" && name != "README.txt" {
            // 안내문은 새 이름으로 다시 만들어진다. 읽지 못하는 파일 하나 때문에 나머지를 포기하지 않는다.
            let _ = fs::copy(&src, to.join(&name));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_old_folder_once() {
        let base = std::env::temp_dir().join(format!("traypaws-migrate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (old, new) = (base.join(OLD_DIR), base.join("TrayPaws"));
        fs::create_dir_all(old.join("runner")).unwrap();
        fs::write(old.join("settings.json"), "old").unwrap();
        fs::write(old.join("runner/a.png"), "png").unwrap();
        fs::write(old.join("runner/README.txt"), "RunCat").unwrap();

        copy_once(&old, &new);
        assert_eq!(fs::read_to_string(new.join("settings.json")).unwrap(), "old");
        assert!(new.join("runner/a.png").exists());
        assert!(!new.join("runner/README.txt").exists());
        assert!(old.join("settings.json").exists());

        // 이미 옮겼으면 새 설정을 덮어쓰지 않는다.
        fs::write(new.join("settings.json"), "new").unwrap();
        copy_once(&old, &new);
        assert_eq!(fs::read_to_string(new.join("settings.json")).unwrap(), "new");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn nothing_to_copy() {
        let base = std::env::temp_dir().join(format!("traypaws-migrate-none-{}", std::process::id()));
        copy_once(&base.join(OLD_DIR), &base.join("TrayPaws"));
        assert!(!base.exists());
    }
}
