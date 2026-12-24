# Development

[Back to Attimo](../README.md)

## Requirements

- Windows 10 or 11, 64-bit, with WebView2 (part of Windows 11)
- Rust, installed through [rustup](https://rustup.rs). `rust-toolchain.toml` picks the version
- Visual Studio Build Tools with the C++ workload
- Git Bash for the scripts, and Python 3 for the binary guard

## Run it

```powershell
cargo xtask sidecars fetch       # FFmpeg into binaries/, checked against a pinned hash
cd apps/attimo
cargo run --release --features tauri/custom-protocol
```

Without the speech helper the app works, and says that "clip that" is missing if
you turn it on.

## The speech helper

`apps/attimo-listen` links against sherpa-onnx and isn't built with the app.

1. Download `sherpa-onnx-v2.0.4-win-x64-shared-MT-Release-no-tts-lib` from
   [sherpa-onnx's releases](https://github.com/k2-fsa/sherpa-onnx/releases), and the
   model `sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01`.
2. Build it:

   ```powershell
   $env:SHERPA_LIB = "C:\path\to\sherpa-onnx\lib"
   cd apps/attimo-listen
   cargo build --release
   ```

3. Put these in `binaries/listen`:
   - `attimo-listen.exe`, `sherpa-onnx-c-api.dll` and `onnxruntime.dll`
   - `tokens.txt`
   - the model's three `epoch-12-avg-2-chunk-16-left-64.int8` files, renamed to
     `encoder.onnx`, `decoder.onnx` and `joiner.onnx`

It reads 16 kHz mono s16le from stdin, and writes `ready` once and `clip` each time
it hears the phrase. That makes it easy to test alone:

```sh
ffmpeg -i speech.wav -ac 1 -ar 16000 -f s16le - | binaries/listen/attimo-listen.exe
```

## Layout

| Path | What |
|---|---|
| `apps/attimo` | The app: window, tray, settings, self-tests, in-game notice. The interface in `ui/` is plain HTML and JS, with no build step |
| `apps/attimo-listen` | The speech helper |
| `crates/capture` | Windows Graphics Capture and WASAPI |
| `crates/encoder` | Hardware encoders and the FFmpeg process |
| `crates/replay` | The in-memory ring |
| `crates/recorder` | Ties it together: game detection, saving clips, storage limits |
| `crates/voice` | Microphone noise cancellation |
| `crates/media`, `store` | Trimming and probing files, and the clip database |
| `crates/events`, `loopback` | Shortcuts, the process list and local-only networking |
| `apps/replayed-cli`, `xtask` | The engine's command line and build tool, from replayed |
| `vendor` | `tao` and `muda` without simulated key presses |

`apps/attimo` is its own Cargo workspace, so run its commands from that folder.

## Tests

```sh
bash scripts/check-forbidden-apis.sh          # the no-injection rule

cargo test -p replayed-events -p replayed-store -p replayed-media
cd apps/attimo
cargo test --release --features tauri/custom-protocol
```

- The app's tests need FFmpeg: add the `binaries` folder to `PATH` first.
- The app's `listen` tests need the speech helper and two of Windows' English voices.
- The encoder and capture tests need a graphics card and a signed-in desktop.
- Two symlink tests need Developer Mode or administrator rights.

CI runs only what works without a graphics card, sound device or speech helper.

## Package it

With the [Tauri CLI](https://tauri.app/reference/cli/) and everything above in `binaries/`:

```powershell
cd apps/attimo
cargo tauri build
```

The installer ends up in `target/release/bundle/nsis`. For a portable copy, ship
`attimo.exe` with the `binaries` folder beside it.

Settings, the clip list and the log are in `%LOCALAPPDATA%\attimo`.
