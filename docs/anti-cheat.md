# Anti-cheat policy

Attimo has to be safe to run next to kernel anti-cheat (Vanguard, EAC, BattlEye,
VAC). No anti-cheat vendor has reviewed or approved it. What it can do is stay
away from everything they look for:

- Video comes from Windows Graphics Capture, and audio from WASAPI.
- The shortcut uses `RegisterHotKey`.
- Games are recognised from the list of running programs and their file paths.
  No handle to a game's process is opened.
- The "kept" notice is a normal click-through window of Attimo's own.

It never injects, hooks, reads or writes another process's memory, or simulates
input.

## What enforces it

- **Source guard:** `scripts/check-forbidden-apis.sh` searches the Rust code,
  scripts and vendored crates for forbidden functions, and for Windows feature
  groups that a crate has no business enabling.
- **Binary guard:** the same script with `--binary <file>` checks the import
  tables of a built program, using `scripts/check-pe-imports.py`.
- **Patched dependencies:** `tao` and `muda` contain code that simulates key
  presses. Attimo uses copies without it; see [`vendor`](../vendor/README.md).
