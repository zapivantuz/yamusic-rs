//! Optional, read-only local now-playing snapshot for desktop integrations.

use serde_json::{json, Value};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use yamusic_core::player::{Shared, Status};

pub(super) struct MetadataBridge {
    path: PathBuf,
    temp: PathBuf,
    enabled: bool,
    last: Option<Value>,
    retry_after: Option<Instant>,
}

impl MetadataBridge {
    pub(super) fn new(dir: PathBuf, enabled: bool) -> Self {
        let mut this = Self {
            path: dir.join("now-playing.json"),
            temp: dir.join("now-playing.tmp"),
            enabled,
            last: None,
            retry_after: None,
        };
        // The desktop process is single-instance. Remove a snapshot left by a crash.
        this.clear();
        this
    }

    pub(super) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.last = None;
        self.retry_after = None;
        if !enabled {
            self.clear();
        }
    }

    pub(super) fn clear(&mut self) {
        for path in [&self.temp, &self.path] {
            if let Err(e) = fs::remove_file(path) {
                if e.kind() != io::ErrorKind::NotFound {
                    yamusic_core::config::log(format!("Metadata bridge cleanup: {e}"));
                }
            }
        }
        self.last = None;
    }

    pub(super) fn update(&mut self, state: &Shared, started: bool, liked: bool, controls: bool) {
        if !self.enabled || self.retry_after.is_some_and(|at| Instant::now() < at) {
            return;
        }
        let snapshot = snapshot(state, started, liked, controls);
        match self.publish(snapshot) {
            Ok(_) => self.retry_after = None,
            Err(e) => {
                self.retry_after = Some(Instant::now() + Duration::from_secs(5));
                yamusic_core::config::log(format!("Metadata bridge write: {e}"));
            }
        }
    }

    // Only state transitions write to disk. Never include a URL, credential,
    // account ID, local media path, audio data or a command channel.
    fn publish(&mut self, snapshot: Value) -> io::Result<bool> {
        if !self.enabled || self.last.as_ref() == Some(&snapshot) {
            return Ok(false);
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec(&snapshot).map_err(io::Error::other)?;
        fs::write(&self.temp, bytes)?;
        fs::rename(&self.temp, &self.path)?;
        self.last = Some(snapshot);
        Ok(true)
    }
}

impl Drop for MetadataBridge {
    fn drop(&mut self) {
        self.clear();
    }
}

fn snapshot(state: &Shared, started: bool, liked: bool, controls: bool) -> Value {
    let track = if started && state.status == Status::Ready {
        state.track.as_ref()
    } else {
        None
    };
    let playback = if track.is_none() {
        "idle"
    } else if state.loading {
        "loading"
    } else if state.playing {
        "playing"
    } else if state.paused {
        "paused"
    } else {
        "stopped"
    };
    json!({
        "schema": "yamusic-rs-plus/now-playing-v1",
        "client": "YaMusic RS Plus",
        "pid": std::process::id(),
        "playback": playback,
        "taskbar_controls": controls && cfg!(windows),
        "volume_percent": (state.volume.clamp(0.0, 1.0) * 100.0).round() as u8,
        "track": track.map(|t| json!({
            "id": t.id,
            "title": t.title,
            "artists": t.artists,
            "album_id": t.album_id,
            "album": t.album_title,
            "version": t.version,
            "explicit": t.explicit,
            "duration_ms": t.duration_ms,
            "liked": liked,
            "disliked": state.disliked,
            "wave_available": !t.is_nonmusic(),
        })),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_and_state_changes_and_cleanup() {
        let dir = std::env::temp_dir().join(format!(
            "yamusic-metadata-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let mut bridge = MetadataBridge::new(dir.clone(), false);
        let idle = snapshot(&Shared::default(), false, false, false);
        assert_eq!(idle["playback"], "idle");
        let mut volume_state = Shared::default();
        volume_state.volume = 0.65;
        assert_eq!(snapshot(&volume_state, false, false, false)["volume_percent"], 65);
        assert!(idle["track"].is_null());
        assert!(!bridge.publish(idle.clone()).unwrap());
        assert!(!bridge.path.exists());
        bridge.set_enabled(true);
        assert!(bridge.publish(idle.clone()).unwrap());
        assert!(!bridge.publish(idle).unwrap());
        let next = json!({"playback": "playing", "track": {"id": "test", "title": "Synthetic track"}});
        assert!(bridge.publish(next.clone()).unwrap());
        let saved: Value = serde_json::from_slice(&fs::read(&bridge.path).unwrap()).unwrap();
        assert_eq!(saved, next);
        assert!(!bridge.temp.exists());
        bridge.set_enabled(false);
        assert!(!bridge.path.exists());
        bridge.set_enabled(true);
        bridge.update(&Shared::default(), false, false, false);
        assert!(bridge.path.exists());
        drop(bridge);
        assert!(!dir.join("now-playing.json").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
