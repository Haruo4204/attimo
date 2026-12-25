//! attimo: records the game being played into memory and saves the last moments on a key press.
//!
//! This is the shell: tray, window, hotkey and settings around the recording engine in
//! `crates/recorder`. The window is destroyed when closed, so in the background only this
//! process (and the encoder, while a game runs) uses memory.
#![windows_subsystem = "windows"]

mod audio;
mod check;
mod listen;
mod notice;
mod pattern;
mod recycle;
mod settings;
mod sound;
mod stats;
mod update;

use anyhow::{Context, Result};
use replayed_capture::audio_devices::{list_audio_devices, AudioDevice};
use replayed_events::hotkey::{listen, Hotkey};
use replayed_recorder::games::{GameDetector, GameRules};
use replayed_recorder::{ClipWindow, MicSection, Recorder, RecorderConfig, RecorderOptions, RecorderStatus};
use replayed_store::{NewClip, Store};
use replayed_voice::Controls;
use serde::Serialize;
use settings::Settings;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};

/// A panic while a lock was held must not take the rest of the app with it.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

type Answer<T> = std::result::Result<T, String>;

fn say<T>(r: Result<T>) -> Answer<T> {
    r.map_err(|e| {
        tracing::warn!("{e:#}");
        format!("{e:#}")
    })
}

#[derive(Debug, Clone, Serialize)]
struct Saved {
    ok: bool,
    message: String,
    /// Counts up, so the window can tell two identical results apart.
    number: u64,
}

/// A clip that was just saved.
struct Kept {
    path: PathBuf,
    seconds: u64,
}

#[derive(Default)]
struct AudioTest {
    busy: AtomicBool,
    stop: AtomicBool,
    level: Mutex<f32>,
    sample: Mutex<audio::Sample>,
}

struct App {
    data: PathBuf,
    settings: Mutex<Settings>,
    recorder: Mutex<Option<Recorder>>,
    /// The longest replay the running recorder's buffer has room for, in seconds.
    holds: AtomicU64,
    /// Why there is no recorder although recording is on.
    start_error: Mutex<Option<String>>,
    detector: Arc<GameDetector>,
    mic: Arc<Controls>,
    sound: Arc<Controls>,
    /// The listener whose number this is keeps the hotkey; older ones let go.
    hotkey: Arc<AtomicU64>,
    hotkey_error: Mutex<Option<String>>,
    /// Listening for "clip that" right now, and why it cannot.
    listening: AtomicBool,
    listen_error: Mutex<Option<String>>,
    last_save: Mutex<Option<Saved>>,
    saves: AtomicU64,
    /// When the last clip was asked for.
    asked: Mutex<Option<Instant>>,
    /// A newer version, once one is found.
    newer: Mutex<Option<update::Release>>,
    updating: AtomicBool,
    test: AudioTest,
    meter: Mutex<stats::Meter>,
}

impl App {
    fn settings_file(&self) -> PathBuf {
        self.data.join("settings.json")
    }

    fn database(&self) -> PathBuf {
        self.data.join("replayed.db")
    }

    fn status(&self) -> RecorderStatus {
        lock(&self.recorder).as_ref().map_or_else(RecorderStatus::stopped, Recorder::status)
    }

    /// Settings that take effect while a recording runs.
    fn apply_live(&self, s: &Settings) {
        self.mic.set(s.mic.noise_cancellation, s.strength(), s.mic.volume);
        self.sound.set(false, Default::default(), s.sound_volume);
        self.detector.set_rules(s.rules());
    }

    /// Stop the recorder and, when recording is on, start one with the current settings.
    fn restart(&self) {
        let mut recorder = lock(&self.recorder);
        if let Some(old) = recorder.take() {
            if let Err(err) = old.stop() {
                tracing::warn!("the recorder did not stop cleanly: {err:#}");
            }
        }
        let s = lock(&self.settings).clone();
        self.apply_live(&s);
        self.holds.store(s.replay_seconds, Ordering::Relaxed);
        let started = s.enabled.then(|| {
            std::fs::create_dir_all(&s.clips_dir)
                .with_context(|| format!("The clips folder {} cannot be used", s.clips_dir))?;
            Recorder::start_with_options(s.recorder_config(&self.data)?, self.options(&s, &self.detector))
        });
        let mut error = None;
        *recorder = match started {
            Some(Ok(r)) => Some(r),
            Some(Err(err)) => {
                tracing::error!("recording could not start: {err:#}");
                error = Some(format!("{err:#}"));
                None
            }
            None => None,
        };
        *lock(&self.start_error) = error;
    }

    fn options(&self, s: &Settings, detector: &Arc<GameDetector>) -> RecorderOptions {
        RecorderOptions {
            detector: Some(Arc::clone(detector)),
            mic: MicSection { enabled: s.mic.enabled, device: s.mic.device.clone(), ..Default::default() },
            mic_controls: Some(Arc::clone(&self.mic)),
            game_controls: Some(Arc::clone(&self.sound)),
            no_overlap: true,
            ..Default::default()
        }
    }

    /// Save the last moments. Waits for the file.
    fn save(&self) -> Result<Kept> {
        let length = lock(&self.settings).replay_seconds;
        let wait = {
            let recorder = lock(&self.recorder);
            let recorder = recorder.as_ref().filter(|r| r.is_running()).context("Nothing to save: no game is being recorded.")?;
            recorder.request_clip_in(None, ClipWindow::new(length, 1))?
        };
        let clip = wait()?.metadata;
        Ok(Kept { path: clip.path, seconds: ((clip.duration_ms + 500) / 1000).min(length) })
    }

    /// Whether this ask is a second one for the clip being made: a double press, or the key and
    /// the words together. A clip runs one second past the ask, so it holds this moment too.
    fn asked_twice(&self) -> bool {
        let mut last = lock(&self.asked);
        let twice = last.is_some_and(|at| at.elapsed() < Duration::from_millis(1500));
        if !twice {
            *last = self.status().running.then(Instant::now);
        }
        twice
    }

    fn save_and_tell(&self) -> Answer<String> {
        if self.asked_twice() {
            return Err("That moment is already being kept.".into());
        }
        let game = self.detector.detected().window;
        let result = say(self.save());
        let s = lock(&self.settings).clone();
        if let (Ok(kept), true) = (&result, s.notice) {
            notice::show(game, kept.seconds, &s.theme);
        }
        let result = result.map(|kept| kept.path.display().to_string());
        *lock(&self.last_save) = Some(Saved {
            ok: result.is_ok(),
            message: result.clone().unwrap_or_else(|e| e),
            number: self.saves.fetch_add(1, Ordering::Relaxed) + 1,
        });
        if s.save_sound {
            sound::announce(result.is_ok());
        }
        result
    }

    /// Claim a new hotkey, then let go of the old one. On failure the old one stays.
    fn listen_for(self: &Arc<Self>, spec: &str) -> Result<()> {
        let presses = listen(Hotkey::parse(spec)?)?;
        let mine = self.hotkey.fetch_add(1, Ordering::SeqCst) + 1;
        let app = Arc::clone(self);
        std::thread::Builder::new().name("hotkey".into()).spawn(move || {
            use std::sync::mpsc::RecvTimeoutError;
            while app.hotkey.load(Ordering::SeqCst) == mine {
                match presses.recv_timeout(Duration::from_millis(500)) {
                    Ok(()) => {
                        let app = Arc::clone(&app);
                        std::thread::spawn(move || app.save_and_tell());
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        *lock(&app.hotkey_error) = Some("The hotkey stopped working. Save the settings to set it again.".into());
                        return;
                    }
                }
            }
        })?;
        Ok(())
    }
}

/// Listens for "clip that" while a game is held, on a thread of its own.
fn hear_words(app: Arc<App>) -> std::io::Result<()> {
    std::thread::Builder::new().name("listen".into()).spawn(move || loop {
        let wanted = || lock(&app.settings).clip_that && app.status().running;
        let mut pause = Duration::from_secs(1);
        if wanted() {
            let device = lock(&app.settings).mic.device.clone();
            let same = || wanted() && lock(&app.settings).mic.device == device;
            let keep = || drop(std::thread::spawn({ let app = Arc::clone(&app); move || app.save_and_tell() }));
            let ready = || { app.listening.store(true, Ordering::Relaxed); *lock(&app.listen_error) = None; };
            if let Err(err) = listen::listen(&device, same, ready, keep) {
                tracing::warn!("not listening for \"clip that\": {err:#}");
                *lock(&app.listen_error) = Some(format!("Saying \"clip that\" does not work now: {err:#}"));
                pause = Duration::from_secs(10);
            }
            app.listening.store(false, Ordering::Relaxed);
        } else {
            *lock(&app.listen_error) = None;
        }
        std::thread::sleep(pause);
    })?;
    Ok(())
}

/// Looks for a newer version soon after the start and once a day, while that is switched on.
fn look_for_updates(app: Arc<App>) -> std::io::Result<()> {
    std::thread::Builder::new().name("updates".into()).spawn(move || {
        let _ = std::fs::remove_dir_all(app.data.join("update"));
        let mut next = Instant::now() + Duration::from_secs(5);
        loop {
            std::thread::sleep(Duration::from_secs(2));
            if !lock(&app.settings).check_updates {
                *lock(&app.newer) = None;
                next = Instant::now();
            } else if Instant::now() >= next {
                let hours = match update::look() {
                    Ok(found) => {
                        *lock(&app.newer) = found;
                        24
                    }
                    Err(err) => {
                        tracing::info!("no answer about updates: {err:#}");
                        1
                    }
                };
                next = Instant::now() + Duration::from_secs(hours * 3600);
            }
        }
    })?;
    Ok(())
}

type Shared<'a> = State<'a, Arc<App>>;

#[tauri::command(async)]
fn get_settings(app: Shared) -> Settings {
    // Windows' own list is what decides, and it can change outside Attimo.
    Settings { start_with_windows: starts_with_windows(), ..lock(&app.settings).clone() }
}

#[tauri::command(async)]
fn set_settings(handle: AppHandle, app: Shared, new: Settings) -> Answer<Settings> {
    // Compared with what the window was shown, so that only its switch changes the entry.
    lock(&app.settings).start_with_windows = starts_with_windows();
    say(change_settings(&handle, &app, new))
}

fn change_settings(handle: &AppHandle, app: &Arc<App>, new: Settings) -> Result<Settings> {
    new.check()?;
    let old = lock(&app.settings).clone();
    if new.clips_dir != old.clips_dir {
        std::fs::create_dir_all(&new.clips_dir).with_context(|| format!("The folder {} cannot be used", new.clips_dir))?;
        handle.asset_protocol_scope().allow_directory(&new.clips_dir, true)?;
    }
    let same_key = Hotkey::parse(&new.hotkey)? == Hotkey::parse(&old.hotkey)?;
    if !same_key || lock(&app.hotkey_error).is_some() {
        let claimed = app.listen_for(&new.hotkey);
        if same_key {
            *lock(&app.hotkey_error) = claimed.err().map(|e| format!("{e:#}"));
        } else {
            claimed?;
            *lock(&app.hotkey_error) = None;
        }
    }
    if new.start_with_windows != old.start_with_windows {
        start_with_windows(new.start_with_windows)?;
    }
    new.save(&app.settings_file())?;
    *lock(&app.settings) = new.clone();
    if new.needs_restart(&old) && (new.enabled != old.enabled || !only_longer(&new, &old) || new.replay_seconds > app.holds.load(Ordering::Relaxed)) || (new.enabled && lock(&app.recorder).is_none()) {
        app.restart();
    } else {
        app.apply_live(&new);
    }
    Ok(new)
}

/// The replay length is the only change that matters to the recorder.
fn only_longer(new: &Settings, old: &Settings) -> bool {
    !Settings { replay_seconds: old.replay_seconds, ..new.clone() }.needs_restart(old)
}

#[derive(Serialize)]
struct Overview {
    enabled: bool,
    recording: bool,
    game: Option<String>,
    ignored: Vec<String>,
    /// Problems the user should act on.
    problems: Vec<String>,
    encoder: Option<String>,
    fps: f64,
    target_fps: u32,
    dropped: u64,
    buffer_ms: u64,
    buffer_goal_ms: u64,
    buffer_mb: f64,
    game_silent: bool,
    mic: bool,
    listening: bool,
    noise: &'static str,
    noise_late: u64,
    hotkey: String,
    last_save: Option<Saved>,
    /// The newer version there is.
    update: Option<String>,
    updating: bool,
    cost: stats::Cost,
}

#[tauri::command(async)]
fn overview(app: Shared) -> Overview {
    let status = app.status();
    let s = lock(&app.settings).clone();
    let detected = app.detector.detected();
    let mut problems: Vec<String> = Vec::new();
    problems.extend(lock(&app.start_error).clone());
    problems.extend(status.error.clone());
    problems.extend(lock(&app.hotkey_error).clone());
    problems.extend(lock(&app.listen_error).clone());
    if status.running && status.stalled_for_ms.is_some_and(|ms| ms > 3_000) {
        problems.push("The game is not drawing. It may be minimised; recording continues when it is shown again.".into());
    }
    if status.running && status.mic && app.mic.missing() {
        problems.push("The microphone cannot be opened. Clips have no voice until it is back.".into());
    }
    if status.encoder.as_deref() == Some(replayed_recorder_software()) && s.encoder != "software" {
        problems.push("No graphics card encoder works here, so the processor encodes the video. This can slow the game.".into());
    }
    let noise = match app.mic.state() {
        _ if !status.running || !status.mic => "idle",
        replayed_voice::State::Off => "off",
        replayed_voice::State::Starting => "starting",
        replayed_voice::State::Active => "active",
        replayed_voice::State::Failed => "failed",
    };
    Overview {
        enabled: s.enabled,
        recording: status.running,
        game: if status.running { status.game.clone() } else { None },
        ignored: detected.ignored,
        problems,
        encoder: status.encoder,
        fps: status.fps,
        target_fps: status.effective_fps,
        dropped: status.dropped,
        buffer_ms: if status.running { status.span_ms.saturating_sub(status.kept_until_ms) } else { 0 }.min(s.replay_seconds * 1000),
        buffer_goal_ms: s.replay_seconds * 1000,
        buffer_mb: if status.running { status.bytes as f64 / 1_048_576.0 } else { 0.0 },
        game_silent: status.running && status.game_audio_silent,
        mic: status.mic,
        listening: app.listening.load(Ordering::Relaxed),
        noise,
        noise_late: app.mic.late_hops(),
        hotkey: s.hotkey,
        last_save: lock(&app.last_save).clone(),
        update: lock(&app.newer).as_ref().map(|r| r.version.clone()),
        updating: app.updating.load(Ordering::Relaxed),
        cost: lock(&app.meter).read(),
    }
}

/// The name the engine reports when the processor does the encoding.
const fn replayed_recorder_software() -> &'static str {
    "h264_mf"
}

#[tauri::command(async)]
fn save_clip(app: Shared) -> Answer<String> {
    app.save_and_tell()
}

#[derive(Serialize)]
struct Clip {
    id: i64,
    title: Option<String>,
    path: String,
    game: Option<String>,
    seconds: f64,
    size_mb: f64,
    created_ms: i64,
    favourite: bool,
}

#[tauri::command(async)]
fn clips(app: Shared) -> Answer<Vec<Clip>> {
    let file = app.database();
    if !file.exists() {
        return Ok(Vec::new());
    }
    let mut clips = say(Store::open(&file).and_then(|s| s.list_clips()))?;
    clips.retain(|c| c.path.is_file());
    clips.sort_by_key(|c| std::cmp::Reverse(c.created_at_ms));
    Ok(clips.into_iter().map(|c| Clip {
        id: c.id,
        title: c.title,
        path: c.path.display().to_string(),
        game: c.game,
        seconds: c.duration_ms as f64 / 1000.0,
        size_mb: c.size_bytes as f64 / 1_048_576.0,
        created_ms: c.created_at_ms,
        favourite: c.favourite,
    }).collect())
}

fn clip_path(app: &App, id: i64) -> Result<PathBuf> {
    let clip = Store::open(&app.database())?.get_clip(id)?;
    Ok(clip.context("That clip is no longer in the list.")?.path)
}

#[tauri::command(async)]
fn favourite(app: Shared, id: i64, on: bool) -> Answer<()> {
    say(Store::open(&app.database()).and_then(|s| s.set_favourite(id, on)).map(|_| ()))
}

/// Name a clip. An empty name takes the old one away.
#[tauri::command(async)]
fn rename_clip(app: Shared, id: i64, title: String) -> Answer<()> {
    say(Store::open(&app.database()).and_then(|s| s.set_clip_title(id, &title)).map(|_| ()))
}

/// Move a clip to the Recycle Bin. It keeps its place in the list, which shows only clips whose
/// file is there, so a clip that comes back still has its name and game.
#[tauri::command(async)]
fn delete_clip(app: Shared, id: i64) -> Answer<()> {
    say(clip_path(&app, id).and_then(|path| recycle::delete(&path)))
}

#[tauri::command(async)]
fn restore_clip(app: Shared, id: i64) -> Answer<()> {
    say(clip_path(&app, id).and_then(|path| recycle::restore(&path)))
}

/// Write `from_ms..to_ms` of a clip to a new file beside it and answer with the new clip's id.
/// Nothing is encoded again, so the copy can begin up to a second early, at a whole picture.
#[tauri::command(async)]
fn trim_clip(app: Shared, id: i64, from_ms: u64, to_ms: u64) -> Answer<i64> {
    say((|| {
        let store = Store::open(&app.database())?;
        let clip = store.get_clip(id)?.context("That clip is no longer in the list.")?;
        let stem = clip.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let copy = (1..).map(|n| clip.path.with_file_name(if n == 1 { format!("{stem} trimmed.mp4") } else { format!("{stem} trimmed {n}.mp4") }))
            .find(|p| !p.exists()).context("no free name")?;
        let bin = settings::ffmpeg()?;
        replayed_media::edit::trim_clip_lossless(&bin, &clip.path, &copy, from_ms, to_ms.min(clip.duration_ms))?;
        let duration_ms = replayed_media::probe::MediaInfo::probe(&bin, &copy).map_or(to_ms - from_ms, |m| m.duration_ms);
        let new = store.insert_clip(&NewClip {
            path: copy.clone(), started_at_ms: clip.started_at_ms, duration_ms, size_bytes: std::fs::metadata(&copy)?.len(), codec: clip.codec,
        })?;
        store.set_clip_game(new, clip.game.as_deref())?;
        if let Some(title) = clip.title {
            store.set_clip_title(new, &format!("{title}, trimmed"))?;
        }
        Ok(new)
    })())
}

/// A small picture from the middle of a clip, made once and kept in the data folder.
#[tauri::command(async)]
fn picture(app: Shared, id: i64) -> Answer<String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    say((|| {
        let clip = Store::open(&app.database())?.get_clip(id)?.context("That clip is no longer in the list.")?;
        let file = app.data.join("pictures").join(format!("{id}-{}.jpg", clip.created_at_ms));
        let _turn = lock(&ONE_AT_A_TIME);
        if !file.exists() {
            let part = file.with_extension("part.jpg");
            let mut cmd = replayed_media::sidecar_command(settings::ffmpeg()?.ffmpeg);
            cmd.args(["-v", "error", "-y", "-threads", "1", "-ss", &format!("{:.3}", clip.duration_ms as f64 / 2000.0), "-i"]).arg(&clip.path)
                .args(["-frames:v", "1", "-vf", "scale=640:-2", "-q:v", "4", "-update", "1"]).arg(&part);
            let out = replayed_media::binaries::run_with_timeout(cmd, Duration::from_secs(20))?;
            anyhow::ensure!(out.status.success(), "no picture could be made of this clip");
            std::fs::rename(&part, &file)?;
        }
        Ok(file.display().to_string())
    })())
}

/// Drop pictures of clips that are gone for good.
fn tidy_pictures(app: &App) -> Result<()> {
    let dir = app.data.join("pictures");
    std::fs::create_dir_all(&dir)?;
    let clips = if app.database().exists() { Store::open(&app.database())?.list_clips()? } else { Vec::new() };
    let wanted: std::collections::HashSet<String> = clips.iter().map(|c| format!("{}-{}.jpg", c.id, c.created_at_ms)).collect();
    for file in std::fs::read_dir(&dir)?.flatten() {
        if !wanted.contains(&*file.file_name().to_string_lossy()) {
            let _ = std::fs::remove_file(file.path());
        }
    }
    Ok(())
}

/// Show a clip in Explorer, or the clips folder without one.
#[tauri::command(async)]
fn open_folder(app: Shared, id: Option<i64>) -> Answer<()> {
    use std::os::windows::process::CommandExt;
    say((|| {
        let mut explorer = std::process::Command::new("explorer.exe");
        match id {
            Some(id) => explorer.raw_arg(format!("/select,\"{}\"", clip_path(&app, id)?.display())),
            None => {
                let dir = lock(&app.settings).clips_dir.clone();
                std::fs::create_dir_all(&dir)?;
                explorer.arg(dir)
            }
        };
        explorer.spawn().context("opening Explorer")?;
        Ok(())
    })())
}

#[tauri::command(async)]
fn check_clip(app: Shared, id: i64) -> Answer<check::Report> {
    say((|| {
        let path = clip_path(&app, id)?;
        let bin = settings::ffmpeg()?;
        let layout = replayed_media::probe::stream_layout(&bin, &path)?.audio_layout()?;
        Ok(check::clip(&bin, &path, check::Expect::of(layout)))
    })())
}

#[tauri::command(async)]
fn pick_file(handle: AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    handle.dialog().file().add_filter("Games", &["exe"]).blocking_pick_file().map(|p| p.to_string())
}

#[tauri::command(async)]
fn pick_folder(handle: AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    handle.dialog().file().blocking_pick_folder().map(|p| p.to_string())
}

/// Every game the app has recorded, for switching them on and off.
#[tauri::command(async)]
fn known_games(app: Shared) -> Vec<String> {
    let s = lock(&app.settings).clone();
    let detected = app.detector.detected();
    let mut names: Vec<String> = s.custom_games.into_iter().map(|g| g.name).chain(s.disabled_games).chain(detected.game).chain(detected.ignored).collect();
    let file = app.database();
    if file.exists() {
        if let Ok(clips) = Store::open(&file).and_then(|s| s.list_clips()) {
            names.extend(clips.into_iter().filter_map(|c| c.game));
        }
    }
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

#[derive(Serialize)]
struct Devices {
    inputs: Vec<AudioDevice>,
    /// What is wrong with the chosen microphone, if anything.
    mic_problem: Option<String>,
    output_problem: Option<String>,
}

#[tauri::command(async)]
fn devices(app: Shared) -> Answer<Devices> {
    let list = say(list_audio_devices())?;
    let chosen = lock(&app.settings).mic.device.clone();
    let mic_problem = if list.inputs.is_empty() {
        Some("No microphone is connected.")
    } else if !chosen.is_empty() && !list.inputs.iter().any(|d| d.id == chosen) {
        Some("The chosen microphone is not connected.")
    } else if audio::is_muted(true, &chosen) == Some(true) {
        Some("The microphone is muted in Windows.")
    } else {
        None
    };
    let output_problem = if list.outputs.is_empty() {
        Some("No speakers or headphones are connected.")
    } else if audio::is_muted(false, "") == Some(true) {
        Some("The computer's sound is muted in Windows.")
    } else {
        None
    };
    Ok(Devices { inputs: list.inputs, mic_problem: mic_problem.map(Into::into), output_problem: output_problem.map(Into::into) })
}

/// Runs one audio test at a time.
fn test_audio<T>(app: &App, run: impl FnOnce(&AudioTest) -> Result<T>) -> Result<T> {
    struct Release<'a>(&'a AudioTest);
    impl Drop for Release<'_> {
        fn drop(&mut self) {
            *lock(&self.0.level) = 0.0;
            self.0.busy.store(false, Ordering::SeqCst);
        }
    }
    anyhow::ensure!(!app.test.busy.swap(true, Ordering::SeqCst), "Another test is still running.");
    let _release = Release(&app.test);
    app.test.stop.store(false, Ordering::SeqCst);
    run(&app.test)
}

#[tauri::command(async)]
fn test_mic(app: Shared, seconds: u64) -> Answer<audio::Verdict> {
    let s = lock(&app.settings).clone();
    say(test_audio(&app, |t| {
        let (sample, verdict) = audio::record_mic(&s.mic.device, s.strength(), s.mic.volume, seconds.clamp(2, 15), &t.level, &t.stop)?;
        *lock(&t.sample) = sample;
        Ok(verdict)
    }))
}

#[tauri::command(async)]
fn watch_mic(app: Shared) -> Answer<()> {
    let s = lock(&app.settings).clone();
    say(test_audio(&app, |t| audio::monitor_mic(&s.mic.device, s.mic.volume, &t.level, &t.stop)))
}

#[tauri::command(async)]
fn test_sound(app: Shared) -> Answer<audio::Verdict> {
    say(test_audio(&app, |t| {
        let (heard, verdict) = audio::test_system(&t.level)?;
        *lock(&t.sample) = audio::Sample { original: heard, cleaned: Vec::new() };
        Ok(verdict)
    }))
}

#[tauri::command(async)]
fn stop_test(app: Shared) {
    app.test.stop.store(true, Ordering::SeqCst);
}

#[tauri::command(async)]
fn level(app: Shared) -> f32 {
    if app.test.busy.load(Ordering::SeqCst) {
        std::mem::take(&mut *lock(&app.test.level))
    } else {
        app.mic.take_peak()
    }
}

/// The last recorded sample as a WAV file.
#[tauri::command(async)]
fn sample(app: Shared, cleaned: bool) -> tauri::ipc::Response {
    let sample = lock(&app.test.sample);
    tauri::ipc::Response::new(if cleaned { sample.cleaned.clone() } else { sample.original.clone() })
}

/// Record a short clip through the whole pipeline and check the file. Uses the running game, or
/// a test window of the app's own when there is none: the desktop is never recorded.
#[tauri::command(async)]
fn test_recording(app: Shared) -> Answer<check::Report> {
    say(test_audio(&app, |_| record_test(&app)))
}

fn record_test(app: &Arc<App>) -> Result<check::Report> {
    let s = lock(&app.settings).clone();
    let bin = settings::ffmpeg()?;
    let mut expect = check::Expect { sound: s.sound_enabled, mic: s.mic.enabled, discord: s.records_discord(), pattern: false };
    if app.status().running {
        return Ok(match app.save() {
            Ok(kept) => check::clip(&bin, &kept.path, expect),
            Err(err) => check::Report::failed("Clip saved", format!("{err:#}")),
        });
    }
    expect.pattern = true;
    let dir = app.data.join("test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;

    struct Window(std::process::Child);
    impl Drop for Window {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let exe = std::env::current_exe()?;
    let window = Window(std::process::Command::new(&exe).args(["--test-pattern", "40"]).spawn().context("opening the test window")?);
    let mut cfg: RecorderConfig = s.recorder_config(&dir)?;
    cfg.buffer.pre_seconds = 6;
    cfg.storage.clips_dir = dir.join("clips").display().to_string();
    let detector = GameDetector::for_process("Recording test", &exe.display().to_string(), window.0.id());
    let recorder = match Recorder::start_with_options(cfg, app.options(&s, &detector)) {
        Ok(r) => r,
        Err(err) => return Ok(check::Report::failed("Recording starts", format!("{err:#}"))),
    };
    let began = Instant::now();
    while recorder.status().span_ms < 6_500 {
        if began.elapsed() > Duration::from_secs(25) {
            let why = recorder.status().error.unwrap_or_else(|| "the test window was not recorded in time".into());
            return Ok(check::Report::failed("Recording starts", why));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let saved = recorder.clip_now();
    let _ = recorder.stop();
    drop(window);
    Ok(match saved {
        Ok(clip) => check::clip(&bin, &clip.metadata.path, expect),
        Err(err) => check::Report::failed("Clip saved", format!("{err:#}")),
    })
}

/// Download the newer version, check it, start its installer and quit.
#[tauri::command(async)]
fn update_now(handle: AppHandle, app: Shared) -> Answer<()> {
    say((|| {
        let idle = || -> Result<()> {
            anyhow::ensure!(!app.status().running, "Close your game first. Updating restarts Attimo.");
            Ok(())
        };
        idle()?;
        let release = lock(&app.newer).clone().context("Attimo is up to date.")?;
        anyhow::ensure!(!app.updating.swap(true, Ordering::SeqCst), "The update is already being downloaded.");
        let done = update::download(&release, &app.data.join("update")).and_then(|installer| {
            // A game may have started during the download.
            idle()?;
            update::install(&installer)
        });
        app.updating.store(false, Ordering::SeqCst);
        done
    })())?;
    handle.exit(0);
    Ok(())
}

fn starts_with_windows() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    // SAFETY: static names, and no buffer: only whether the entry exists is asked.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"), w!("attimo"), RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

fn start_with_windows(on: bool) -> Result<()> {
    use windows::core::{w, HSTRING};
    use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    // SAFETY: static names, and a terminated string whose length in bytes is given.
    let result = unsafe {
        if on {
            let command = HSTRING::from(format!("\"{}\" --background", std::env::current_exe()?.display()));
            RegSetKeyValueW(HKEY_CURRENT_USER, key, w!("attimo"), REG_SZ.0, Some(command.as_ptr().cast()), (command.len() as u32 + 1) * 2)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key, w!("attimo"))
        }
    };
    const NOT_THERE: u32 = 2;
    anyhow::ensure!(result.0 == 0 || (!on && result.0 == NOT_THERE), "Windows refused the change (error {}).", result.0);
    Ok(())
}

fn show_window(handle: &AppHandle) {
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        if let Ok(hwnd) = window.hwnd() {
            // SAFETY: this app's own window. Windows may refuse, and then it stays where it is.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(windows::Win32::Foundation::HWND(hwnd.0)) };
        }
        return;
    }
    // Not on this thread: WebView2 never finishes a window made inside an event handler.
    let handle = handle.clone();
    std::thread::spawn(move || {
        let made = WebviewWindowBuilder::new(&handle, "main", WebviewUrl::default())
            .title("Attimo").inner_size(400.0, 640.0).min_inner_size(360.0, 540.0).prevent_overflow().center()
            .decorations(false).background_color(tauri::window::Color(0x17, 0x13, 0x1a, 255)).build();
        if let Err(err) = made {
            tracing::error!("the window could not be opened: {err}");
        }
    });
}

/// The tray symbol for the taskbar's colour, at the size the tray draws.
fn icon(light_taskbar: bool) -> Result<tauri::image::Image<'static>> {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
    let file: &'static [u8] = if light_taskbar { include_bytes!("../icons/tray-ink.ico") } else { include_bytes!("../icons/tray-offwhite.ico") };
    // SAFETY: a plain query.
    let wanted = unsafe { GetSystemMetrics(SM_CXSMICON) };
    // An .ico starts with a list of its pictures: 16 bytes each, width first, place last.
    let entries = file[6..].chunks_exact(16).take(usize::from(file[4]));
    let best = entries.min_by_key(|e| { let w = i32::from(e[0]); if w >= wanted { w - wanted } else { 1000 - w } }).context("empty icon")?;
    let number = |at: usize| u32::from_le_bytes([best[at], best[at + 1], best[at + 2], best[at + 3]]) as usize;
    Ok(tauri::image::Image::from_bytes(&file[number(12)..number(12) + number(8)])?)
}

fn taskbar_is_light() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: static names and an out-parameter of the size given.
    let _ = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size))
    };
    value == 1
}

fn tray(handle: &AppHandle, app: &Arc<App>) -> Result<()> {
    let item = |id, text| MenuItem::with_id(handle, id, text, true, None::<&str>);
    let toggle = item("toggle", if lock(&app.settings).enabled { "Pause recording" } else { "Resume recording" })?;
    let menu = Menu::with_items(handle, &[&item("open", "Open Attimo")?, &item("save", "Keep")?, &toggle, &item("quit", "Quit")?])?;
    let shared = Arc::clone(app);
    let tray = TrayIconBuilder::with_id("tray")
        .icon(icon(taskbar_is_light())?)
        .tooltip("Attimo").menu(&menu).show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_window(tray.app_handle());
            }
        })
        .on_menu_event(move |handle, event| {
            let app = Arc::clone(&shared);
            let handle = handle.clone();
            match event.id.as_ref() {
                "open" => show_window(&handle),
                "quit" => handle.exit(0),
                "save" => drop(std::thread::spawn(move || app.save_and_tell())),
                "toggle" => drop(std::thread::spawn(move || {
                    let mut s = lock(&app.settings).clone();
                    s.enabled = !s.enabled;
                    let _ = say(change_settings(&handle, &app, s));
                })),
                _ => {}
            }
        })
        .build(handle)?;
    let app = Arc::clone(app);
    std::thread::Builder::new().name("tray".into()).spawn(move || {
        let mut shown = (String::new(), taskbar_is_light(), true);
        loop {
            // The recorder is locked while it restarts; the tray can wait.
            let status = app.status();
            let enabled = lock(&app.settings).enabled;
            let problem = lock(&app.start_error).is_some() || status.error.is_some() || lock(&app.hotkey_error).is_some();
            let text = match (&status.game, problem) {
                (_, true) => "Attimo: needs attention, open the window".to_string(),
                (Some(game), _) if status.running => format!("Attimo: holding {game}"),
                _ if enabled => "Attimo: waiting for a game".to_string(),
                _ => "Attimo: paused".to_string(),
            };
            // Windows cuts tray texts at 127 characters.
            let now = (text.chars().take(120).collect::<String>(), taskbar_is_light(), enabled);
            if now != shown {
                let _ = tray.set_tooltip(Some(&now.0));
                if now.1 != shown.1 {
                    let _ = tray.set_icon(icon(now.1).ok());
                }
                let _ = toggle.set_text(if enabled { "Pause recording" } else { "Resume recording" });
                shown = now;
            }
            // A shorter replay was chosen while a game ran: give the spare memory back now.
            if enabled && !status.running && lock(&app.settings).replay_seconds < app.holds.load(Ordering::Relaxed) {
                app.restart();
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    })?;
    Ok(())
}

fn log_to(data: &Path) {
    let file = data.join("attimo.log");
    // One older log is kept; neither grows without end across starts.
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = std::fs::rename(&file, data.join("attimo.old.log"));
    }
    if let Ok(log) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = tracing_subscriber::fmt().with_ansi(false).with_max_level(tracing::Level::WARN).with_writer(Mutex::new(log)).try_init();
    }
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("panic: {info}");
        default(info);
    }));
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--test-pattern") {
        pattern::run(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(30.0));
        return Ok(());
    }
    let data = settings::data_dir()?;
    log_to(&data);
    let settings = Settings { start_with_windows: starts_with_windows(), ..Settings::load(&data.join("settings.json")) };
    let app = Arc::new(App {
        data,
        settings: Mutex::new(settings),
        recorder: Mutex::default(),
        holds: AtomicU64::new(0),
        start_error: Mutex::default(),
        detector: GameDetector::new(GameRules::default()),
        mic: Arc::default(),
        sound: Arc::default(),
        hotkey: Arc::default(),
        hotkey_error: Mutex::default(),
        listening: AtomicBool::new(false),
        listen_error: Mutex::default(),
        last_save: Mutex::default(),
        saves: AtomicU64::new(0),
        asked: Mutex::default(),
        newer: Mutex::default(),
        updating: AtomicBool::new(false),
        test: AudioTest::default(),
        meter: Mutex::default(),
    });
    let background = args.iter().any(|a| a == "--background");
    let setup = Arc::clone(&app);
    let built = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|handle, _, _| show_window(handle)))
        .plugin(tauri_plugin_dialog::init())
        .manage(Arc::clone(&app))
        .invoke_handler(tauri::generate_handler![
            get_settings, set_settings, overview, save_clip, clips, favourite, rename_clip, delete_clip, restore_clip, trim_clip, picture, open_folder, check_clip,
            pick_file, pick_folder, known_games, devices, test_mic, watch_mic, test_sound, stop_test, level, sample, test_recording, update_now
        ])
        .setup(move |tauri| {
            let handle = tauri.handle().clone();
            let s = lock(&setup.settings).clone();
            for dir in [PathBuf::from(&s.clips_dir), setup.data.join("test"), setup.data.join("pictures")] {
                handle.asset_protocol_scope().allow_directory(dir, true)?;
            }
            if let Err(err) = setup.listen_for(&s.hotkey) {
                *lock(&setup.hotkey_error) = Some(format!("{err:#}"));
            }
            if let Err(err) = tidy_pictures(&setup) {
                tracing::warn!("old pictures were not cleaned up: {err:#}");
            }
            tray(&handle, &setup)?;
            hear_words(Arc::clone(&setup))?;
            look_for_updates(Arc::clone(&setup))?;
            if !background {
                show_window(&handle);
            }
            let app = Arc::clone(&setup);
            std::thread::spawn(move || app.restart());
            Ok(())
        })
        .build(tauri::generate_context!())?;
    built.run(move |_, event| match event {
        // Closing the window leaves the app in the tray; only Quit ends it.
        tauri::RunEvent::ExitRequested { api, code: None, .. } => {
            app.test.stop.store(true, Ordering::SeqCst);
            api.prevent_exit();
        }
        tauri::RunEvent::Exit => {
            if let Some(recorder) = lock(&app.recorder).take() {
                let _ = recorder.stop();
            }
        }
        _ => {}
    });
    Ok(())
}
