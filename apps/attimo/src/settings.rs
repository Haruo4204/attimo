//! What the user chose, kept as `settings.json` in the data folder.

use anyhow::{ensure, Context, Result};
use replayed_recorder::games::{CustomGame, GameRules};
use replayed_recorder::{
    BufferSection, CaptureSection, EncodeSection, RecorderConfig, Sources, StorageSection,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The palettes of Chez Haruo. `dark` and `light`, from an earlier version, show the first.
pub const THEMES: [&str; 8] = ["sakura-asphalt", "wisteria-concrete", "apricot-tarmac", "matcha-curb", "hydrangea-rain", "rosewood-smoke", "old-lace", "mono-ash"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub replay_seconds: u64,
    pub hotkey: String,
    /// Clips are sorted into one folder per game below this one.
    pub clips_dir: String,
    /// The oldest clips that are not favourites are deleted above this. 0 keeps everything.
    pub max_storage_gb: u64,
    pub fps: u32,
    pub bitrate_mbps: u32,
    /// `auto`, `nvenc`, `amf`, `qsv` or `software`.
    pub encoder: String,
    /// `game` records only the game's sound, `system` everything the computer plays.
    pub sound: String,
    /// Discord on a track of its own. With `system` it is already part of the sound.
    pub discord: bool,
    pub sound_enabled: bool,
    pub sound_volume: f32,
    pub mic: Mic,
    /// Saying "clip that" keeps a clip, also when the voice itself is not recorded.
    pub clip_that: bool,
    pub custom_games: Vec<CustomGame>,
    pub disabled_games: Vec<String>,
    pub start_with_windows: bool,
    pub save_sound: bool,
    /// The short notice over the game when a clip is kept.
    pub notice: bool,
    /// Ask GitHub for a newer version at the start and once a day.
    pub check_updates: bool,
    /// One of [`THEMES`].
    pub theme: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mic {
    pub enabled: bool,
    /// Windows' id for the device; empty is the default one.
    pub device: String,
    pub volume: f32,
    pub noise_cancellation: bool,
    /// `low`, `medium` or `high`.
    pub strength: String,
}

impl Default for Mic {
    fn default() -> Self {
        Self {
            enabled: false,
            device: String::new(),
            volume: 1.0,
            noise_cancellation: true,
            strength: "medium".into(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        let videos = std::env::var_os("USERPROFILE").map(|home| Path::new(&home).join("Videos"));
        Self {
            enabled: true,
            replay_seconds: 60,
            hotkey: "Alt+K".into(),
            clips_dir: videos.unwrap_or_default().join("attimo").display().to_string(),
            max_storage_gb: 50,
            fps: 60,
            bitrate_mbps: 50,
            encoder: "auto".into(),
            sound: "game".into(),
            discord: true,
            sound_enabled: true,
            sound_volume: 1.0,
            mic: Mic::default(),
            clip_that: false,
            custom_games: Vec::new(),
            disabled_games: Vec::new(),
            start_with_windows: false,
            save_sound: true,
            notice: true,
            check_updates: true,
            theme: THEMES[0].into(),
        }
    }
}

impl Settings {
    /// Read the file. A damaged one is kept aside rather than overwritten.
    pub fn load(file: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(file) else { return Self::default() };
        serde_json::from_str::<Self>(&text)
            .map_err(anyhow::Error::from)
            .and_then(|settings| settings.check().map(|()| settings))
            .unwrap_or_else(|err| {
                tracing::error!("settings.json could not be used, starting from defaults: {err:#}");
                let _ = std::fs::rename(file, file.with_extension("json.bad"));
                Self::default()
            })
    }

    /// Written beside the old file and swapped in, so a crash cannot leave half a file.
    pub fn save(&self, file: &Path) -> Result<()> {
        let next = file.with_extension("json.new");
        std::fs::write(&next, serde_json::to_string_pretty(self)?).context("writing the settings")?;
        std::fs::rename(&next, file).context("saving the settings")
    }

    pub fn check(&self) -> Result<()> {
        ensure!([15, 30, 60, 90, 120].contains(&self.replay_seconds), "Replay length must be 15, 30, 60, 90 or 120 seconds.");
        ensure!([30, 60, 120].contains(&self.fps), "Frame rate must be 30, 60 or 120.");
        ensure!((2..=100).contains(&self.bitrate_mbps), "Quality must be between 2 and 100 Mbit/s.");
        ensure!(["auto", "nvenc", "amf", "qsv", "software"].contains(&self.encoder.as_str()), "Unknown encoder.");
        ensure!(["game", "system"].contains(&self.sound.as_str()), "Unknown sound source.");
        ensure!(THEMES.contains(&self.theme.as_str()) || ["dark", "light"].contains(&self.theme.as_str()), "Unknown colours.");
        ensure!(replayed_voice::Strength::parse(&self.mic.strength).is_some(), "Unknown noise cancellation strength.");
        ensure!([self.sound_volume, self.mic.volume].iter().all(|v| (0.0..=4.0).contains(v)), "Volume must be between 0 and 400%.");
        ensure!(Path::new(&self.clips_dir).is_absolute(), "Choose a full folder path for clips.");
        ensure!(!self.mic.enabled || self.sound_enabled, "The microphone needs game sound to be on.");
        replayed_events::hotkey::Hotkey::parse(&self.hotkey).map(|_| ())
    }

    pub fn strength(&self) -> replayed_voice::Strength {
        replayed_voice::Strength::parse(&self.mic.strength).unwrap_or_default()
    }

    /// Whether clips get a separate Discord track.
    pub fn records_discord(&self) -> bool {
        self.discord && self.sound_enabled && self.sound == "game"
    }

    pub fn rules(&self) -> GameRules {
        GameRules { custom: self.custom_games.clone(), disabled: self.disabled_games.clone() }
    }

    /// Whether going from `old` to these settings needs the recorder restarted. Volumes, noise
    /// cancellation, games, the hotkey and the rest change while it runs. So does a shorter
    /// replay, because the buffer already holds it.
    pub fn needs_restart(&self, old: &Self) -> bool {
        let key = |s: &Self| {
            (s.enabled, s.clips_dir.clone(), s.max_storage_gb, s.fps, s.bitrate_mbps,
             (s.encoder.clone(), s.sound.clone(), s.sound_enabled, s.mic.enabled, s.mic.device.clone(), s.records_discord()))
        };
        key(self) != key(old) || self.replay_seconds > old.replay_seconds
    }

    pub fn recorder_config(&self, data: &Path) -> Result<RecorderConfig> {
        // Room for the replay at full bitrate plus sound, and half as much again for bursts.
        let seconds = self.replay_seconds + 5;
        let ram = seconds * (u64::from(self.bitrate_mbps) * 1000 + 600) * 125 * 3 / 2;
        Ok(RecorderConfig {
            bin: ffmpeg()?,
            app_data_dir: data.to_path_buf(),
            buffer: BufferSection {
                pre_seconds: self.replay_seconds,
                post_seconds: 1,
                segment_time: 1,
                scratch_dir: String::new(),
                ram_cap_bytes: ram,
                max_pre_seconds: 0,
                max_post_seconds: 0,
            },
            encode: EncodeSection {
                vendor: self.encoder.clone(),
                codec: "h264".into(),
                bitrate_kbps: self.bitrate_mbps * 1000,
                fps: self.fps,
                zero_copy: None,
                adapt_fps: true,
                output_size: String::new(),
                // Constant bitrate pads still scenes; a peak-limited rate keeps the buffer small.
                rate_control: "vbr".into(),
                preset: String::new(),
            },
            storage: StorageSection {
                clips_dir: self.clips_dir.clone(),
                max_total_bytes: match self.max_storage_gb { 0 => i64::MAX as u64, gb => gb << 30 },
                max_age_days: 36_500,
                sessions: Default::default(),
            },
            capture: CaptureSection {
                game_audio: if self.sound == "system" {
                    replayed_capture::GameAudioSource::System
                } else {
                    replayed_capture::GameAudioSource::App
                },
                application_audio: if self.records_discord() { "Discord.exe".into() } else { String::new() },
                ..Default::default()
            },
            audio_bitrate_kbps: None,
            audio_enabled: Some(self.sound_enabled),
            sources: Sources::Platform,
            dev_software_encoder: false,
        })
    }
}

pub fn ffmpeg() -> Result<replayed_media::FfmpegBinaries> {
    replayed_media::FfmpegBinaries::discover(None).context("The bundled video tools are missing. Reinstall attimo.")
}

/// `%LOCALAPPDATA%\attimo`, or `ATTIMO_DATA` when set.
pub fn data_dir() -> Result<PathBuf> {
    let dir = match std::env::var_os("ATTIMO_DATA") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(&std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?).join("attimo"),
    };
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip_and_a_damaged_file_is_set_aside() {
        let dir = std::env::temp_dir().join(format!("attimo-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        let mut s = Settings { replay_seconds: 90, ..Default::default() };
        s.mic.strength = "high".into();
        s.save(&file).unwrap();
        assert_eq!(Settings::load(&file), s);
        std::fs::write(&file, "{ not json").unwrap();
        assert_eq!(Settings::load(&file), Settings::default());
        assert!(dir.join("settings.json.bad").exists());
        std::fs::write(&file, r#"{"replay_seconds": 60, "from_the_future": 1}"#).unwrap();
        assert_eq!(Settings::load(&file).replay_seconds, 60);
        assert!(Settings::load(&file).records_discord(), "a file from before the switch gets Discord");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn discord_has_its_own_track_only_beside_the_games_own_sound() {
        let on = Settings::default();
        let app = |s: &Settings| s.recorder_config(Path::new("C:\\x")).unwrap().capture.application_audio;
        assert_eq!(app(&on), "Discord.exe");
        let off = Settings { discord: false, ..on.clone() };
        assert_eq!(app(&off), "");
        assert!(off.needs_restart(&on));
        assert_eq!(app(&Settings { sound: "system".into(), ..on.clone() }), "");
        assert_eq!(app(&Settings { sound_enabled: false, ..on }), "");
    }

    #[test]
    fn bad_values_are_refused_and_live_changes_do_not_restart() {
        let base = Settings::default();
        base.check().unwrap();
        for edit in [
            (|s| s.replay_seconds = 31) as fn(&mut Settings), |s| s.hotkey = "K".into(), |s| s.clips_dir = "x".into(),
            |s| s.mic.volume = f32::NAN, |s| s.encoder = "x264".into(),
        ] {
            let mut s = base.clone();
            edit(&mut s);
            assert!(s.check().is_err());
        }
        let mut live = base.clone();
        live.mic.volume = 2.0;
        live.clip_that = true;
        live.mic.noise_cancellation = false;
        live.disabled_games.push("X".into());
        assert!(!live.needs_restart(&base));
        live.replay_seconds = 15;
        assert!(!live.needs_restart(&base));
        live.replay_seconds = 120;
        assert!(live.needs_restart(&base));
    }
}
