<div align="center">

<img src="docs/images/icon.png" width="112" alt="The Attimo icon" />

# Attimo

**Instant replay for Windows games. Records the game, not your desktop, and never touches its process.**

[![Release](https://img.shields.io/github/v/release/Haruo4204/attimo?color=f2b1bd&labelColor=17141a)](../../releases/latest)
[![CI](https://github.com/Haruo4204/attimo/actions/workflows/ci.yml/badge.svg)](../../actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-f2b1bd?labelColor=17141a)](#license)
![Windows 10/11](https://img.shields.io/badge/Windows-10%20%7C%2011-f2b1bd?labelColor=17141a)
![Rust](https://img.shields.io/badge/Rust-1.99-f2b1bd?labelColor=17141a)

[Download](../../releases/latest) · [Guide](docs/guide.md) · [Build from source](docs/development.md) · [Changelog](CHANGELOG.md)

</div>

![Attimo holding the last 48 seconds of a game, the list of clips, and one clip open](docs/images/attimo.png)

Attimo keeps the last 15 to 120 seconds of your game in RAM. Press `Alt+K`, or
say "clip that", and they're written to disk as an MP4. If you never ask,
nothing is saved.

I wanted ShadowPlay's instant replay without the overlay, the account or the
background services, so this is a tray app that does that one job.

## Features

- **Hardware encoding** on NVIDIA, AMD or Intel, with a processor fallback
- **Separate audio tracks** for the game, your mic and Discord, plus a mix that plays anywhere
- **Voice trigger**: "clip that", recognised offline
- **Noise cancellation** for the mic (DeepFilterNet 3)
- **Game detection**: about 11,000 known titles, game store folders, and anything you add
- **Clip library**: a folder per game, lossless trimming, stars, undo and a storage limit

| Sound | Recording |
|---|---|
| ![Sound settings: game, Discord, other apps, your voice and "clip that"](docs/images/sound.png) | ![Recording settings: shortcut, quality, frame rate, folder and storage](docs/images/recording.png) |

## Install

Download `Attimo-Setup.exe` from [Releases](../../releases/latest) and run it.

The binaries aren't code-signed, so SmartScreen will complain: **More info > Run
anyway**. Each release lists its SHA-256 if you'd like to check the file first:

```powershell
Get-FileHash .\Attimo-Setup.exe
```

## How it works

```mermaid
flowchart LR
  W[Game window] -->|Windows Graphics Capture| E[Hardware encoder]
  G[Game audio] -->|WASAPI process loopback| F
  D[Discord audio] -->|WASAPI process loopback| F
  M[Microphone] -->|WASAPI| N[Noise cancellation] --> F
  E -->|H.264| F[FFmpeg]
  F -->|fragmented MP4| R[(RAM ring)]
  R -->|Alt+K or 'clip that'| C[MP4 on disk]
  M -.->|16 kHz mono| L[attimo-listen]
  L -.->|heard it| R
```

Frames stay on the GPU until they're encoded. FFmpeg copies the video stream and
muxes it with the audio, and the result goes into a ring buffer in memory.
Saving cuts the window you asked for out of that buffer without re-encoding, and
the next clip starts where that one ended.

## Design decisions

- **No desktop fallback.** If the game window can't be captured, recording stops.
  A replay tool that quietly records your desktop is worse than one that doesn't record.
- **No injection or hooks.** Capture goes through public Windows APIs
  only. [A script](scripts/check-forbidden-apis.sh) fails CI if the source
  references process memory, hooking or input injection, and the same script
  checks the import table of release builds. No anti-cheat vendor has reviewed
  Attimo, so treat this as a design rule, not a guarantee.
- **FFmpeg is a separate process.** That keeps the LGPL boundary clean, lets you
  swap in your own build, and means a muxer crash doesn't take the app down.
- **So is speech recognition.** `attimo-listen` gets audio on stdin and prints a
  line when it hears the phrase. It only runs while a game is being held, so its
  ~50 MB isn't there the rest of the time.
- **Late audio beats missing audio.** If the noise model falls behind, the
  original mic signal is used for that moment. It never blocks the recording.
- **One network request.** Attimo asks GitHub for the latest release when it
  starts and once a day, and installs it only if you click. You can turn that off.
  There's no telemetry or crash reporting.

## Performance

Ryzen 5 7600, RTX 4060, 60 fps, main window closed. Processor use is a
percentage of **one** core and includes FFmpeg.

| State | Processor | Memory |
|---|---|---|
| Waiting for a game | 0.13% | 21 MB |
| Recording, NVENC | 7.2% | 92 MB |
| Recording, NVENC, mic and noise cancellation | 8.7% | 97 MB |
| Recording, processor fallback | 71.5% | 224 MB |
| "Clip that" listening, on top | 3% | 49 MB |

These come from a small 960x540 test window with little detail. A real game
needs more memory: at 50 Mbps, 60 seconds is about 375 MB. The effect on a game's
own frame rate hasn't been measured.

**"Clip that" accuracy**, using synthetic voices: 34 of 36 phrases recognised, and
6 false triggers in 192 other sentences. All 6 were "I saw the clip, that was
funny". Background noise makes it miss more.

## Known limitations

- A completely saturated processor can still make a recording drop frames.
- Per-app Discord audio covers the desktop app, not the browser, PTB or Canary.
- "Clip that" is English only.
- AMD and Intel encoders are supported by the engine but untested here on a real
  graphics card.

## Building

```powershell
git clone https://github.com/Haruo4204/attimo
cd attimo
cargo xtask sidecars fetch     # FFmpeg, pinned by hash
cd apps/attimo
cargo run --release --features tauri/custom-protocol
```

[docs/development.md](docs/development.md) covers the layout, tests, the speech
helper and packaging. Issues and pull requests are welcome; see
[CONTRIBUTING.md](CONTRIBUTING.md).

## Credits

The recording engine is a fork of [replayed](https://github.com/FisiFla/replayed)
by FisiFla; [what changed](docs/changes.md). Attimo isn't affiliated with that
project. It also builds on [FFmpeg](https://ffmpeg.org),
[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx),
[DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) and
[Tauri](https://tauri.app).

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option. Bundled
third-party parts keep their own licences: see [NOTICE.md](NOTICE.md) and
[the full texts](apps/attimo/licenses). The games in the screenshots are made up.
