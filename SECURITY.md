# Security

Please report vulnerabilities privately through **Security > Report a
vulnerability** on this repository, not in a public issue.

Only the latest release gets fixes. Attimo tells you when there is one,
unless you turned off **Check for updates**.

## What to know

- The binaries aren't code-signed. Compare the download with the SHA-256 in its
  release notes.
- The only connection to another machine is the update check: HTTPS to GitHub, at
  the start and once a day. An update has to match the SHA-256 GitHub publishes for
  it, but it isn't signed, so its safety rests on this GitHub account.
- FFmpeg gets audio over
  `127.0.0.1`, on ports chosen by Windows for each recording.
- Clips are ordinary, unencrypted files. Anyone with access to the folder can
  open them.
- The microphone is opened only for your voice track, "clip that" and the
  microphone tests. Audio used to recognise "clip that" is never stored.
- Attimo runs as the current user and never asks for administrator rights.
