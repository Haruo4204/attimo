# Building Attimo

[Back to Attimo](../README.md)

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
| `apps/desktop`, `docs` | replayed's own app and documents, not used by Attimo. This folder's `guide.md`, `changelog.md`, `changes.md` and `development.md` are Attimo's |

Settings and the clip list are in `%LOCALAPPDATA%\attimo`. See [NOTICE](../NOTICE.md) for what this is built on.
