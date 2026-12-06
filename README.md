# LocalDrive

Mount Google Drive accounts and TeraBox as normal Windows drives, from one small desktop app.

LocalDrive is a Tauri app: a Rust backend, a React interface, and a bundled [rclone](https://rclone.org/)
engine. Drives run as detached rclone processes, so they stay mounted after you close the window.

> **Status:** early build, Windows 10/11 x64. Google Drive and TeraBox work through rclone.
> Jio Cloud is not supported — Jio exposes no public API.

## What it does

- Mounts any number of Google Drive accounts, each on its own drive letter.
- Mounts TeraBox through the community `rclone-extra` backend.
- Keeps mounts alive after the app window closes; reopen the app to manage them.
- Tracks mounts by rclone's local control port, so status is real, not guessed.
- 10 GB VFS cache per mount, stored under `%APPDATA%\com.sgdev.localdrive\cache`.

## Requirements

- Windows 10 or 11, x64.
- [WinFsp 2.x](https://winfsp.dev/) — required by rclone's Windows mount.
- For building: Node.js 20+ and the Rust MSVC toolchain (Visual Studio Build Tools with the
  Windows SDK).

The rclone engine is not committed (it is about 87 MB). Fetch it once:

```powershell
npm install
npm run fetch:engine
```

The script downloads the pinned `rclone-extra v1.76.0-extra` Windows build, verifies its SHA-256,
and places it at `src-tauri/binaries/rclone-x86_64-pc-windows-msvc.exe`.

## Run

```powershell
npm run tauri dev
```

Build an installer:

```powershell
npm run tauri build
```

The NSIS installer lands in `src-tauri/target/release/bundle/nsis/`.

## Builds and checksums

GitHub Actions builds the Windows installer on every push to `main` and on `v*` tags. Tag builds
publish a release containing the installer and a `sha256.txt` next to it.

Verify a downloaded installer:

```powershell
Get-Content .\sha256.txt
Get-FileHash .\LocalDrive_0.1.1_x64-setup.exe -Algorithm SHA256
```

The two hashes must match.

## Using it

### Google Drive

1. **Add storage → Google Drive**, name the account, continue.
2. Sign in in the browser that opens. LocalDrive stores only the token rclone returns.
3. Pick a drive letter and press **Mount**.

Repeat for more accounts. Each account gets its own `gdriveN` remote.

### TeraBox

1. **Add storage → TeraBox**, name the account, then **Open TeraBox sign-in**.
2. Sign in in the window that opens. That window is LocalDrive's own session — Chrome is not touched.
3. Come back and press **Connect**. LocalDrive keeps the session cookie and closes the window.

The TeraBox connector is unofficial and can break when TeraBox changes its service. A session that
works today may be rejected later; connect the account again to refresh it. LocalDrive never asks for
or stores your TeraBox password.

If the sign-in window cannot be used, the same dialog has a fallback for pasting an `ndus` cookie.

### Unmounting

Use **Unmount** in the app. Closing the window does **not** unmount anything — that is the point.

## How it works

```
React UI  ──invoke──▶  Rust (Tauri)  ──spawns──▶  rclone mount (detached)
    ▲                       │                          │
    └────── status ─────────┘◀──── local RC port ──────┘
```

- Accounts live in `%APPDATA%\com.sgdev.localdrive\rclone.conf`.
- Mount records live in `state.json` next to it.
- Each mount gets a random local control port, user and password. The UI checks `core/pid` to
  confirm a mount is alive and calls `core/quit` to unmount cleanly.
- Mounts are started with `DETACHED_PROCESS | CREATE_NO_WINDOW`, so they do not die with the UI.

## Limits, stated plainly

- **Memory:** the app's UI is a webview (tens of MB while open). Each mounted drive runs its own
  rclone process (roughly 40–80 MB). Background RAM is not under 1 MB; no rclone-backed mount can be.
- **Jio Cloud:** no public API, no WebDAV, no rclone backend. It is listed as unavailable rather than
  faked.
- **Tokens:** `rclone.conf` is plain text on your disk, protected by your Windows user profile. It is
  not separately encrypted.
- **Cache:** full VFS cache makes reads and writes reliable, at the cost of disk space. The default
  cap is 10 GB per mount.
- **TeraBox:** community backend, read/write support varies, and the session can expire. The login
  window keeps its own persistent WebView session, so reconnects usually do not need a new password.
- **Windows only.** The mount layer is WinFsp.

## Credits

- [rclone](https://rclone.org/) — MIT. The bundled engine is
  [gulp79/rclone-extra](https://github.com/gulp79/rclone-extra), which adds the TeraBox backend.
- [LocalDrive by RaveroCreates](https://github.com/RaveroCreates/LocalDrive) and
  [StrataFuse](https://github.com/sudoaanish/StrataFuse) — design inspiration. No source code from
  either project is included here.

## License

MIT. See [LICENSE](LICENSE).
