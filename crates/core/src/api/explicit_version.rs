//! Предпочтение Explicit-версий только в доступном каталоге Яндекс Музыки.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use reqwest::Method;
use super::{Api, Track, parse_track};

pub static PREFER_EXPLICIT: AtomicBool = AtomicBool::new(!cfg!(target_os = "android"));

pub fn enabled() -> bool {
    PREFER_EXPLICIT.load(Ordering::Relaxed) && super::allow_explicit()
}

const SEARCH_TIMEOUT: Duration = Duration::from_secs(4);
const CACHE_TTL: Duration = Duration::from_secs(1800);
const MAX_CACHE: usize = 256;
const MAX_DURATION_DIFF: u64 = 1500;

#[derive(Default)]
pub(crate) struct Cache {
    entries: HashMap<String, (Instant, Option<String>)>,
}

impl Cache {
    fn get(&mut self, id: &str) -> Option<Option<String>> {
        self.entries.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
        self.entries.get(id).map(|(_, candidate)| candidate.clone())
    }

    pub(crate) fn set(&mut self, id: &str, candidate: Option<String>) {
        if self.entries.len() >= MAX_CACHE {
            self.entries.clear();
        }
        self.entries.insert(id.to_owned(), (Instant::now(), candidate));
    }
}

fn normalized(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn recording_version(s: &str) -> String {
    let value = normalized(s);
    match value.as_str() {
        "clean" | "clean version" | "censored" | "censored version" |
        "explicit" | "explicit version" | "без цензуры" | "с цензурой" => String::new(),
        _ => value,
    }
}

fn artist_ids(t: &Track) -> Option<Vec<&str>> {
    let mut ids: Vec<_> = t.artist_list.iter().map(|a| a.id.as_str()).collect();
    if ids.is_empty() || ids.iter().any(|id| id.is_empty()) {
        return None;
    }
    ids.sort_unstable();
    ids.dedup();
    Some(ids)
}

fn eligible(t: &Track) -> bool {
    !t.explicit && (t.kind.is_empty() || t.kind == "music")
        && !t.remember_position && t.duration_ms > 0
        && !t.title.trim().is_empty() && artist_ids(t).is_some()
}

fn candidate_id(original: &Track, candidates: &[Track]) -> Option<String> {
    if !eligible(original) {
        return None;
    }
    let ids = artist_ids(original)?;
    let title = normalized(&original.title);
    let version = recording_version(&original.version);
    let album = normalized(&original.album_title);
    let mut ranked: Vec<_> = candidates.iter()
        .filter(|t| t.id != original.id && t.explicit && (t.kind.is_empty() || t.kind == "music")
            && !t.remember_position && t.duration_ms > 0
            && t.duration_ms.abs_diff(original.duration_ms) <= MAX_DURATION_DIFF
            && normalized(&t.title) == title && recording_version(&t.version) == version
            && artist_ids(t).as_ref() == Some(&ids))
        .map(|t| {
            let album_match = !album.is_empty() && normalized(&t.album_title) == album;
            let year_match = original.year.is_some() && original.year == t.year;
            ((album_match, year_match, MAX_DURATION_DIFF - t.duration_ms.abs_diff(original.duration_ms)), &t.id)
        }).collect();
    ranked.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    let (score, id) = ranked.first()?;
    // Если две разные записи одинаково подходят, не угадываем.
    if ranked.iter().skip(1).any(|(other, other_id)| other == score && other_id != id) {
        return None;
    }
    Some(id.to_string())
}

impl Api {
    pub(crate) fn preferred_explicit_id(&self, track: &Track, cache: &std::sync::Mutex<Cache>) -> Option<String> {
        if !enabled() || !eligible(track) {
            return None;
        }
        self.lookup_explicit_id(track, cache)
    }

    fn lookup_explicit_id(&self, track: &Track, cache: &std::sync::Mutex<Cache>) -> Option<String> {
        if let Some(hit) = cache.lock().unwrap().get(&track.id) {
            return hit;
        }
        let query = format!("{} {}", track.artists, track.title);
        // Обычный поиск текущего аккаунта. Не меняем доступность и не используем сторонний каталог.
        let result = self.send(self.req(Method::GET, "/search")
            .query(&[("text", query.as_str()), ("type", "track"), ("page", "0"), ("nocorrect", "true")])
            .timeout(SEARCH_TIMEOUT)).ok()?;
        let candidates: Vec<Track> = result.pointer("/tracks/results").and_then(|v| v.as_array())
            .into_iter().flatten()
            .filter(|v| v.get("available").and_then(|v| v.as_bool()) == Some(true))
            .filter_map(parse_track).collect();
        let candidate = candidate_id(track, &candidates);
        cache.lock().unwrap().set(&track.id, candidate.clone());
        candidate
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn track(id: u32, explicit: bool, artist: u32, duration: u64, version: &str) -> Track {
        parse_track(&json!({"id": id, "title": "Test song", "available": true,
            "explicit": explicit, "durationMs": duration, "version": version,
            "artists": [{"id": artist, "name": "Test artist"}], "type": "music",
            "albums": [{"id": 9, "title": "Test album", "year": 2020}]})).unwrap()
    }

    #[test]
    fn prefers_only_matching_explicit_recording() {
        let t = track(1, false, 5, 120000, "Clean");
        let choices = [
            track(2, false, 5, 120000, ""),
            track(3, true, 6, 120000, ""),
            track(4, true, 5, 125000, ""),
            track(5, true, 5, 120000, "Remix"),
            track(6, true, 5, 120500, "Explicit"),
        ];
        assert_eq!(candidate_id(&t, &choices).as_deref(), Some("6"));
        assert!(candidate_id(&t, &choices[..4]).is_none());
    }

    #[test]
    fn ambiguous_and_nonmusic_are_not_replaced() {
        let mut t = track(1, false, 5, 120000, "");
        let choices = [track(2, true, 5, 120000, ""), track(3, true, 5, 120000, "")];
        assert!(candidate_id(&t, &choices).is_none());
        t.kind = "podcast-episode".into();
        assert!(candidate_id(&t, &choices[..1]).is_none());
        t.kind = "music".into();
        t.explicit = true;
        assert!(candidate_id(&t, &choices[..1]).is_none());
    }

    #[test]
    fn searches_catalog_once_and_rejects_unavailable_results() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let api = Api::local_server(format!("http://{}", server.local_addr().unwrap()));
        let worker = std::thread::spawn(move || {
            let (mut client, _) = server.accept().unwrap();
            let mut reader = BufReader::new(&client);
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            assert!(first.starts_with("GET /search?"));
            assert!(first.contains("type=track"));
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break; }
            }
            let candidate = |id, available| json!({"id": id, "available": available,
                "title": "Test song", "explicit": true, "durationMs": 120000,
                "type": "music", "artists": [{"id": 5, "name": "Test artist"}]});
            let body = json!({"result":{"tracks":{"results":[candidate(2, false), candidate(3, true)]}}}).to_string();
            write!(client, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        let t = track(1, false, 5, 120000, "");
        let cache = std::sync::Mutex::new(Cache::default());
        assert_eq!(api.lookup_explicit_id(&t, &cache).as_deref(), Some("3"));
        worker.join().unwrap();
        assert_eq!(api.lookup_explicit_id(&t, &cache).as_deref(), Some("3"));
    }

    #[test]
    fn prefers_matching_album_and_keeps_cache_bounded() {
        let t = track(1, false, 5, 120000, "");
        let mut other = track(2, true, 5, 120000, "");
        other.album_title = "Other album".into();
        let right = track(3, true, 5, 120500, "");
        assert_eq!(candidate_id(&t, &[other, right]).as_deref(), Some("3"));
        let mut cache = Cache::default();
        assert_eq!(cache.get("1"), None);
        cache.set("1", None);
        assert_eq!(cache.get("1"), Some(None));
        for n in 0..MAX_CACHE * 2 {
            cache.set(&n.to_string(), Some("3".into()));
        }
        assert!(cache.entries.len() <= MAX_CACHE);
    }
}
