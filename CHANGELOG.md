# Changelog

## Unreleased

- **Fixed:** undoing a deletion failed when the clip folder was stored with a
  shortened Windows name, such as `C:\Users\RUNNER~1`.

## 0.1.1

- **Changed:** the "Start with Windows" switch shows what Windows is actually set
  to, instead of the last value saved in Attimo's settings.
- **Changed:** the installer includes the licence texts of every bundled part.
- **Removed:** replayed's own desktop app, its documents and release scripts. They
  remain in the git history.
- **Build:** release binaries no longer contain the build machine's file paths.

## 0.1.0

First version.

- Instant replay of the last 15 to 120 seconds with a global shortcut
- "Clip that" voice trigger, recognised offline
- Separate tracks for the game, microphone and Discord
- Microphone noise cancellation
- A folder per game, trimming, stars, undo and a storage limit
- Self-tests for the microphone, sound and recording

Entries for the engine before the fork are in
[replayed's changelog](https://github.com/FisiFla/replayed/blob/main/CHANGELOG.md).
