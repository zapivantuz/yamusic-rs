//! Local user-selected originals. No remote replacement database, no network requests.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static REVISION: AtomicU64 = AtomicU64::new(0);

pub fn revision() -> u64 { REVISION.load(Ordering::Acquire) }

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_digit())
}

fn entry(id: &str) -> Option<PathBuf> {
    valid_id(id).then(|| crate::config::dir().join("local-versions").join(format!("{id}.json")))
}

pub fn path(id: &str) -> Option<PathBuf> {
    let path: PathBuf = serde_json::from_slice(&std::fs::read(entry(id)?).ok()?).ok()?;
    path.is_absolute().then_some(path)
}

pub fn supported(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e|
        ["mp3", "flac", "m4a", "aac"].iter().any(|ext| e.eq_ignore_ascii_case(ext)))
}

pub fn set(id: &str, file: &Path) -> Result<(), String> {
    let entry = entry(id).ok_or("Недопустимый ID трека")?;
    if !file.is_absolute() || !supported(file) {
        return Err("Выберите локальный MP3, FLAC, M4A или AAC".into());
    }
    // Probe the same decoder used during playback; do not copy the audio to memory or upload it.
    let buf = crate::audio::stream::Buf::from_local(file)?;
    crate::audio::decode::Decoded::open(buf.reader())?;
    std::fs::create_dir_all(entry.parent().ok_or("Нет папки настроек")?)
        .map_err(|e| e.to_string())?;
    let data = serde_json::to_vec(file).map_err(|e| e.to_string())?;
    std::fs::write(&entry, data).map_err(|e| e.to_string())?;
    REVISION.fetch_add(1, Ordering::AcqRel);
    Ok(())
}

pub fn remove(id: &str) -> Result<(), String> {
    let entry = entry(id).ok_or("Недопустимый ID трека")?;
    match std::fs::remove_file(entry) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.to_string()),
    }
    REVISION.fetch_add(1, Ordering::AcqRel);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_cannot_escape_directory() {
        assert!(valid_id("123456789"));
        for bad in ["", "..", "../1", "C:\\file", "a", "10/20"] {
            assert!(!valid_id(bad));
        }
    }
    #[test]
    fn supported_formats() {
        assert!(supported(Path::new("x.MP3")));
        assert!(supported(Path::new("x.FLAC")));
        assert!(!supported(Path::new("x.exe")));
    }
}
