# Attimo

Instant replay for Windows 10 and 11. Attimo waits in the tray, holds the last moments of the game
you are playing in memory, and saves them as an MP4 when you press the shortcut (Alt K).

- Records only games: known titles, anything in a game store's folder, and programs you add. Never the desktop.
- 15 seconds to 2 minutes, encoded once by the graphics card (NVIDIA, AMD, Intel), or by the processor if none works.
- Game sound and Discord on separate tracks, or everything the computer plays, plus your microphone on its own track with built-in noise cancellation.
- Say "clip that" to keep a clip, recognised on this computer only (optional).
- Clips go into one folder per game. Trim, rename, star, delete and undo in the app.
- No account, no network use, no telemetry. Nothing is injected into games and no input is simulated.

## Build

Needs Rust and WebView2 (part of Windows 11).

```powershell
cargo xtask sidecars fetch                       # ffmpeg, checked against a pinned hash
cd apps/attimo
cargo build --release --features tauri/custom-protocol
```

Ship `attimo.exe` with the `binaries` folder beside it. `cargo tauri build` makes the installer.

## Where things are

| Path | What |
| --- | --- |
| `apps/attimo` | The app: window, tray, settings, tests, in-game notice |
| `crates/recorder`, `replay`, `encoder`, `capture`, `store`, `media` | Recording engine, from replayed |
| `crates/voice` | Microphone noise cancellation |
| `apps/attimo-listen` | Hears "clip that". Build with `SHERPA_LIB` set to the `lib` folder of sherpa-onnx's `win-x64-shared-MT-Release-no-tts-lib` download, then put the program, its two DLLs, the model's int8 `encoder.onnx`, `decoder.onnx`, `joiner.onnx` and `tokens.txt` in `binaries/listen` |
| `apps/desktop`, `docs` | replayed's own app and documents, kept for reference and not used by Attimo |

Settings and the clip list are in `%LOCALAPPDATA%\attimo`. See `NOTICE.md` for what this is built on.
