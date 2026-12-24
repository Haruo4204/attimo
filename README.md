<div align="center">

<img src="docs/images/icon.png" width="112" alt="The Attimo icon" />

# Attimo

**Something good just happened in your game? Press a key, or say "clip that", and it's saved.**

### [Download for Windows](../../releases/latest)

Windows 10/11, 64-bit · free · no account needed

</div>

![Attimo holding the last 48 seconds of a game, the list of clips, and one clip open](docs/images/attimo.png)

Attimo waits next to the clock and holds the last moments of the game you're
playing in memory. Nothing becomes a clip until you ask for it. Then it's a
normal MP4 on your PC. It's written in Rust, runs locally and doesn't track you.

## Features

- Keeps the last 15, 30, 60 or 120 seconds with **Alt K**, or any shortcut you pick
- Say **"clip that"** and it keeps the clip, hands free
- Records only games, never your desktop
- Your game, your voice and your Discord friends, each also on a track of its own
- Built-in noise cancellation for your microphone
- Encodes on your graphics card (NVIDIA, AMD or Intel), or on the processor if that fails
- Sorts clips into one folder per game
- Trim, rename, star and delete clips in the app, with undo
- Eight colour themes

| Sound | Recording |
|---|---|
| ![Sound settings: game, Discord, other apps, your voice and "clip that"](docs/images/sound.png) | ![Recording settings: shortcut, quality, frame rate, folder and storage](docs/images/recording.png) |

## Install

Get `Attimo-Setup.exe` from the [latest release](../../releases/latest).

SmartScreen will warn about an unknown publisher, because Attimo isn't signed.
**More info > Run anyway** gets past it. Only trust builds from this repo.

Then open a game. When the number starts counting, press **Alt K**. To use your
voice, turn on **Your voice** and **Say "clip that"** in Settings > Sound.

## How it's built

- **Games only.** It knows about 11,000 games, plus anything in a game store's
  folder and programs you add. If it can't record the game, it records nothing
  instead of falling back to your desktop.
- **No injection or hooks into games.** It records the game's window through
  Windows' own screen capture and never touches the running process. No
  anti-cheat company has approved it, so that's a design choice, not a guarantee.
- **Local first.** No account, cloud, updates or telemetry. "Clip that" is
  recognised on your PC, and that listening is never saved.
- **Your voice is optional.** Your microphone stays off until you turn on your
  voice or "clip that", or test it.

## Docs

[Guide](docs/guide.md) · [Changelog](docs/changelog.md) ·
[Building](docs/development.md) · [Issues](../../issues)

## License

Attimo's recording engine comes from
[replayed](https://github.com/FisiFla/replayed). Attimo is a separate app, not
made or supported by the replayed team. [What changed](docs/changes.md)

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer.
Third-party parts keep their own licences, listed in [NOTICE](NOTICE.md) with
[the full texts](apps/attimo/licenses). The screenshots show made-up games.
