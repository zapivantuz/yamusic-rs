//! Системный слой десктопа: ОС, хранение токена, SMTC/MPRIS, трей, панель задач и Discord.

pub mod discord;
mod metadata_bridge;
#[cfg(target_os = "linux")]
pub mod mpris;
pub mod secret;
#[cfg(windows)]
pub mod smtc;
#[cfg_attr(windows, path = "sys/windows.rs")]
#[cfg_attr(target_os = "linux", path = "sys/linux.rs")]
pub mod sys;
#[cfg(windows)]
pub mod thumbbar;
#[cfg(any(windows, target_os = "linux"))]
#[cfg_attr(target_os = "linux", path = "tray_linux.rs")]
pub mod tray;
pub mod update;

use yamusic_core::player::{Player, Repeat};
use std::sync::Arc;
use std::cell::RefCell;

/// Команды управления воспроизведением от системного медиаплеера (SMTC / MPRIS).
#[allow(dead_code)]
pub enum MediaEvent {
    Taskbar(TaskbarAction, u32),
    Play,
    Pause,
    PlayPause,
    Next,
    Prev,
    Seek(f32),
    SeekBy(f32),
    Volume(f32),
    Repeat(Repeat),
    Shuffle(bool),
    Raise,
    Quit,
}

/// Only these actions may arrive through the opt-in taskbar interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskbarAction { Like, Dislike, Wave, Raise, Volume(u8) }

impl TaskbarAction {
    #[cfg(windows)]
    fn from_code(code: usize) -> Option<Self> {
        match code {
            1 => Some(Self::Like), 2 => Some(Self::Dislike),
            3 => Some(Self::Wave), 4 => Some(Self::Raise),
            100..=200 => Some(Self::Volume((code - 100) as u8)), _ => None,
        }
    }
}

/// FNV-1a over the current catalogue ID, for rejecting stale clicks.
pub fn taskbar_track_key(id: &str) -> u32 {
    id.bytes().fold(0x811c9dc5u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x01000193))
}

/// Фасад системных интеграций десктопа.
pub struct PlatformHandles {
    discord: Arc<discord::Discord>,
    metadata_bridge: RefCell<metadata_bridge::MetadataBridge>,
}

impl PlatformHandles {
    /// Запустить системные фоновые службы (Discord RPC).
    pub fn spawn(player: &Player, discord_enabled: bool, discord_app_id: String, metadata_enabled: bool) -> Self {
        let discord = discord::Discord::spawn(
            player.clone(),
            discord::DiscordCfg { enabled: discord_enabled, app_id: discord_app_id },
        );
        let metadata_bridge = RefCell::new(metadata_bridge::MetadataBridge::new(
            yamusic_core::config::dir(), metadata_enabled,
        ));
        Self { discord, metadata_bridge }
    }

    pub fn set_metadata_bridge(&self, on: bool) {
        self.metadata_bridge.borrow_mut().set_enabled(on);
    }

    pub fn update_metadata_bridge(&self, state: &yamusic_core::player::Shared, started: bool, liked: bool, controls: bool) {
        self.metadata_bridge.borrow_mut().update(state, started, liked, controls);
    }

    pub fn clear_metadata_bridge(&self) {
        self.metadata_bridge.borrow_mut().clear();
    }

    /// Текущий статус подключения к Discord.
    pub fn discord_status(&self) -> String {
        self.discord.status()
    }

    /// Включить или выключить Discord Rich Presence на лету.
    pub fn set_discord_enabled(&self, on: bool) {
        self.discord.cfg.lock().unwrap().enabled = on;
    }

    /// Обновить кнопки управления в превью панели задач Windows.
    pub fn update_taskbar(&self, window: &slint::Window, has_track: bool, playing: bool) {
        #[cfg(windows)]
        thumbbar::update(window, has_track, playing);
        #[cfg(not(windows))]
        let _ = (window, has_track, playing);
    }
}

/// Инициализировать папки данных и хранилище секретов десктопа.
pub fn init_config() {
    let dir = sys::config_base().join("yamusic-rs-plus");
    #[cfg(windows)]
    let cache_dir = dir.clone();
    #[cfg(not(windows))]
    let cache_dir = sys::cache_base().join("yamusic-rs-plus");
    yamusic_core::config::init(dir, cache_dir, yamusic_core::config::Secrets {
        open: secret::open,
        seal: secret::seal,
        forget: secret::forget,
    });
}

/// Ранняя настройка процесса до создания окна (AUMID на Windows, имя аудиопотока на Linux).
pub fn init_process() {
    #[cfg(windows)]
    smtc::register_app_id();
    #[cfg(target_os = "linux")]
    sys::audio_identity();
}

/// Убрать значок из трея перед выходом.
pub fn cleanup_tray() {
    #[cfg(any(windows, target_os = "linux"))]
    tray::remove();
}

/// Зарегистрирован ли значок в системном трее.
pub fn tray_active() -> bool {
    #[cfg(any(windows, target_os = "linux"))]
    { tray::active() }
    #[cfg(not(any(windows, target_os = "linux")))]
    { false }
}

/// Подписаться на команды системного медиаплеера (SMTC на Windows, MPRIS на Linux).
pub fn install_media(player: &Player, on_event: impl Fn(MediaEvent) + Send + Sync + 'static) {
    #[cfg(windows)]
    smtc::spawn(player.clone(), move |e| {
        let ev = match e {
            smtc::Event::Play => MediaEvent::Play,
            smtc::Event::Pause => MediaEvent::Pause,
            smtc::Event::Next => MediaEvent::Next,
            smtc::Event::Prev => MediaEvent::Prev,
            smtc::Event::Seek(s) => MediaEvent::Seek(s),
            smtc::Event::Taskbar(action, key) => MediaEvent::Taskbar(action, key),
        };
        on_event(ev);
    });
    #[cfg(target_os = "linux")]
    mpris::spawn(player.clone(), move |e| {
        let ev = match e {
            mpris::Event::PlayPause => MediaEvent::PlayPause,
            mpris::Event::Play => MediaEvent::Play,
            mpris::Event::Pause => MediaEvent::Pause,
            mpris::Event::Next => MediaEvent::Next,
            mpris::Event::Prev => MediaEvent::Prev,
            mpris::Event::Seek(s) => MediaEvent::Seek(s),
            mpris::Event::SeekBy(s) => MediaEvent::SeekBy(s),
            mpris::Event::Volume(v) => MediaEvent::Volume(v),
            mpris::Event::Repeat(r) => MediaEvent::Repeat(r),
            mpris::Event::Shuffle(on) => MediaEvent::Shuffle(on),
            mpris::Event::Raise => MediaEvent::Raise,
            mpris::Event::Quit => MediaEvent::Quit,
        };
        on_event(ev);
    });
}

#[cfg(all(test, windows))]
mod taskbar_tests {
    use super::TaskbarAction;
    #[test]
    fn bounded_volume_and_legacy_actions() {
        assert_eq!(TaskbarAction::from_code(1), Some(TaskbarAction::Like));
        assert_eq!(TaskbarAction::from_code(100), Some(TaskbarAction::Volume(0)));
        assert_eq!(TaskbarAction::from_code(165), Some(TaskbarAction::Volume(65)));
        assert_eq!(TaskbarAction::from_code(200), Some(TaskbarAction::Volume(100)));
        assert_eq!(TaskbarAction::from_code(99), None);
        assert_eq!(TaskbarAction::from_code(201), None);
    }
}
