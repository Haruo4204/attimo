# Security

Please report vulnerabilities privately through **Security > Report a
vulnerability** on this repository, not in a public issue.

Only the latest release gets fixes. Attimo has no updater, so a fix means
downloading the new version.

## What to know

- The binaries aren't code-signed. Compare the download with the SHA-256 in its
  release notes.
- Attimo opens no connection to other machines. FFmpeg gets audio over
  `127.0.0.1`, on ports chosen by Windows for each recording.
- Clips are ordinary, unencrypted files. Anyone with access to the folder can
  open them.
- The microphone is opened only for your voice track, "clip that" and the
  microphone tests. Audio used to recognise "clip that" is never stored.
- Attimo runs as the current user and never asks for administrator rights.
