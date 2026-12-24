# Notices

Attimo is built on open-source work. Each part keeps its own licence.

| Part | From | Licence | Changed here |
| --- | --- | --- | --- |
| `crates/` except `voice` | [replayed](https://github.com/FisiFla/replayed) | MIT or Apache-2.0 | Game detection, one folder per game, processor fallback encoder, clip length per save |
| `vendor/tao`, `vendor/muda` | Tauri project | Apache-2.0 / MIT | Synthetic key presses removed (`vendor/README.md`) |
| `crates/voice` models | [DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) | MIT or Apache-2.0 | Used unchanged, fed from the recording pipeline |
| `crates/recorder/assets/games.tsv` | Discord's public game list, by way of Capcove | MIT | Reduced to file name, path and title |
| `binaries/ffmpeg.exe`, `ffprobe.exe` | [FFmpeg](https://ffmpeg.org), BtbN LGPL build | LGPL-3.0-or-later | Run as a separate program, unchanged |
| `binaries/listen` engine | [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) 2.0.4 | Apache-2.0 | Unchanged, used by `apps/attimo-listen` |
| `binaries/listen/onnxruntime.dll` | [ONNX Runtime](https://github.com/microsoft/onnxruntime), from the same release | MIT | Unchanged |
| `binaries/listen` model | sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01 | Apache-2.0 | Files renamed |
| Pixelify Sans, Hanken Grotesk | Google Fonts, as used in Chez Haruo | SIL OFL 1.1 | Unchanged (`apps/attimo/ui/fonts`, `icons/notice.ttf`) |

Written for Attimo: `apps/attimo`, `apps/attimo-listen`, `crates/voice`, `crates/recorder/src/games.rs`, `crates/capture/src/windows_list.rs`.
