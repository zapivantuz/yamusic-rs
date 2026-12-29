//! Самообновление exe на Windows поверх `yamusic_core::update`.

use yamusic_core::update::AppInfo;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Аргумент, с которым обновлённый exe ждёт, пока закроется старый.
pub const AFTER_UPDATE: &str = "--after-update";

/// Сведения о десктопном пакете для проверки релизов и загрузки обновлений.
pub const APP: AppInfo<'static> = AppInfo {
    name: env!("CARGO_PKG_NAME"),
    version: env!("CARGO_PKG_VERSION"),
    repository: env!("CARGO_PKG_REPOSITORY"),
};

fn old_path(exe: &Path) -> PathBuf {
    exe.with_extension("old.exe")
}

/// Убрать exe прошлой версии, оставшийся после обновления.
pub fn cleanup() {
    let Ok(exe) = std::env::current_exe() else { return };
    let old = old_path(&exe);
    if !old.exists() {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..10 {
            if std::fs::remove_file(&old).is_ok() || !old.exists() {
                return;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(old_path(Path::new(r"C:\a\yamusic-rs.exe")), Path::new(r"C:\a\yamusic-rs.old.exe"));
        assert_eq!(APP.name, "yamusic-rs");
    }
}
