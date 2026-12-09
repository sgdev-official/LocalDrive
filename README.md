# LocalDrive

Mount Google Drive, Dropbox, OneDrive, Box, pCloud, Yandex Disk, MEGA, TeraBox, MediaFire, T-Drive,
any S3/R2 bucket, and Backblaze B2 as normal Windows drives — or use them from a clean dashboard
without mounting anything. MediaFire is dashboard-first; T-Drive mounts through a small local
WebDAV bridge.

LocalDrive is a Tauri app: a Rust backend, a React interface, and a bundled [rclone](https://rclone.org/)
engine. Drives run as detached rclone processes, so they stay mounted after you close the window.

> **Status:** early build, Windows 10/11 x64. Ten providers are wired through rclone; MediaFire and
> T-Drive talk to their own APIs directly because rclone has no backend for either. T-Drive mounts
> are served to rclone by a loopback WebDAV bridge inside the app.

## What it does

- Mounts any number of accounts from twelve connectors, each on its own drive letter (MediaFire stays
  dashboard-only).
- A dashboard that browses every account inside the app, even when nothing is mounted: folders,
  file sizes, dates, downloads, and uploads into the folder you are viewing.
- Searches file names across every connected account at once — including TeraBox, which has no
  search API, by scanning it through rclone.
- Shows a live tail of each account's mount log.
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
Get-FileHash .\LocalDrive_0.6.1_x64-setup.exe -Algorithm SHA256
```

The two hashes must match.

## Using it

The left sidebar lists your drives. Pick one and the dashboard shows its files; **Upload** sends
files into the folder currently open. Nothing has to be mounted for browsing or uploading. Mounting
only adds a drive letter for other Windows apps.

### Accounts with browser sign-in

**Google Drive, Dropbox, OneDrive, Box, pCloud and Yandex Disk** all use the same flow:

1. **Add storage → provider**, name the account, continue.
2. Sign in in the browser that opens. LocalDrive stores only the token rclone returns.
3. The account appears in the sidebar. Browse it directly, or press **Mount** to give it a letter.

Repeat for more accounts. Each account gets its own remote (`gdrive1`, `dropbox1`, and so on).

### MEGA

MEGA has no browser sign-in for rclone, so **Add storage → MEGA** asks for the account email,
password and, if enabled, the current 2FA code. rclone stores the password obscured in
`rclone.conf`; obscured is reversible, not encrypted. Use it only on a PC you trust.

### TeraBox

1. **Add storage → TeraBox**, name the account, then **Open TeraBox sign-in**.
2. Sign in in the window that opens. That window is LocalDrive's own session — Chrome is not touched.
3. Come back and press **Connect**. LocalDrive keeps the session cookie and closes the window.

To add another TeraBox account, open the dialog again and use **Clear the saved session first**, then
sign in with the other account. Existing remotes keep their own saved cookies.

The TeraBox connector is unofficial and can break when TeraBox changes its service. A session that
works today may be rejected later; connect the account again to refresh it. LocalDrive never asks for
or stores your TeraBox password.

If the sign-in window cannot be used, the same dialog has a fallback for pasting an `ndus` cookie.

### Object storage: S3, R2, MinIO, Backblaze

- **Add storage → S3 / R2 bucket** connects anything S3-compatible: Amazon S3, Cloudflare R2,
  Backblaze B2 over S3, MinIO, Wasabi, iDrive, or another endpoint. Pick a preset, then enter the
  access key, secret key, region and endpoint.
- **Add storage → Backblaze B2** uses Backblaze's native API: key ID plus application key.

Buckets appear as top-level folders. For Cloudflare R2, the API token must be allowed to list
buckets; a token locked to a single bucket cannot open the account root. Create the token with
bucket listing (or use a bucket-wide admin token) if you want the dashboard to show every bucket.

### MediaFire

**Add storage → MediaFire** asks for the account email and password. LocalDrive signs in through
MediaFire's own Core API, keeps the resulting session token in `state.json`, and never stores the
password. Browse, download, upload and **Search all** work inside the dashboard.

MediaFire has no WebDAV or filesystem protocol, so it cannot appear as a drive letter; the app says
so next to the account. Uploads go through MediaFire's single-request upload API and are polled until
MediaFire finishes processing them.

### T-Drive (Telegram)

**Add storage → T-Drive** turns a Telegram chat into a virtual drive. Create a bot with
[@BotFather](https://t.me/BotFather), send it `/start` (or add it to a private channel as an
administrator), then paste the bot token and the numeric chat ID. A channel is the better choice:
the bot pins a manifest there, which is what lets the app rebuild a lost local index.

- Files are split into 256 KB chunks and encrypted on this PC with XChaCha20-Poly1305 before upload.
  Telegram stores only ciphertext.
- Paths are stored in lower case. Empty folders are represented by `folder.keep` markers, which the
  dashboard hides and shows as folders.
- The file index is SQLite with WAL and a 2 MB page cache, so a large drive never has to fit in RAM.
- **New folder**, **Rebuild index** (the circular arrow) and the per-row delete button appear for
  T-Drive accounts. Rebuild downloads the pinned manifest from Telegram and repopulates the local
  index; delete removes the file's chunks from the chat, not just the local row.
- Deleting messages by hand in Telegram is fine: use the wrench button to prune ghost entries, or
  just open/download the file — the app drops records whose chunks are gone.
- T-Drive mounts through a loopback WebDAV bridge that rclone talks to. The bridge runs while the
  app is open; reopening the app restarts it on the same port so an existing mount keeps working.

The encryption key lives in `state.json`. Back it up with that file: without the key, chunks already
in Telegram cannot be decrypted, even though the index itself can be rebuilt.

### Dashboard, uploads, search and logs

- The dashboard lists folders with size and modified date. Opening a file downloads it to
  `Downloads\LocalDrive` and launches it with the default app. No mount is needed.
- **Upload** opens a file picker and copies the chosen files into the folder you are viewing, through
  rclone. It works on mounted and unmounted accounts alike.
- **Search all** in the header looks for a file name in every connected account in parallel. TeraBox
  and other backends without a search API are scanned directly, with a 40-second budget per account
  and at most 100 matches per account.
- The log button on the selected drive shows a live tail of its rclone mount log. Accounts that were
  never mounted have no log yet.

### Unmounting

Use **Unmount** in the app. Closing the window does **not** unmount anything — that is the point.
After unmounting, the account stays in the sidebar and the dashboard keeps working; only the drive
letter disappears.

## How it works

```
React UI  ──invoke──▶  Rust (Tauri)  ──spawns──▶  rclone mount (detached)
    ▲                       │                          │
    └────── status ─────────┘◀──── local RC port ──────┘
```

- Accounts live in `%APPDATA%\com.sgdev.localdrive\rclone.conf`.
- Mount records live in `state.json` next to it.
- T-Drive indexes live in `%APPDATA%\com.sgdev.localdrive\tdrive\*.sqlite`. Each record is also
  written to a pinned manifest document in the Telegram chat, so the index can be rebuilt there.
- Each mount gets a random local control port, user and password. The UI checks `core/pid` to
  confirm a mount is alive and calls `core/quit` to unmount cleanly.
- Mounts are started with `DETACHED_PROCESS | CREATE_NO_WINDOW`, so they do not die with the UI.

## Limits, stated plainly

- **Memory:** the app's UI is a webview (tens of MB while open). Each mounted drive runs its own
  rclone process (roughly 40–80 MB). Background RAM is not under 1 MB; no rclone-backed mount can be.
  T-Drive avoids that: it keeps a 2 MB SQLite page cache and streams one 256 KB chunk at a time.
- **Search:** there is no global search API. LocalDrive lists file names through each backend, four
  accounts at a time, and stops at about 40 seconds and 100 matches per account. Very large drives may
  return partial results.
- **Tokens, keys and passwords:** `rclone.conf` is plain text on your disk, protected by your Windows
  user profile. It is not separately encrypted. MEGA passwords are obscured by rclone, which is
  reversible; S3 and B2 keys are stored as given. T-Drive's bot token and encryption key are also
  plain text in `state.json`.
- **Uploads:** files are copied one at a time through rclone, with a 10-minute timeout per file,
  overwriting same-named files in the target folder.
- **Object storage roots:** R2 and scoped S3 tokens that cannot list buckets will fail when opening
  the account root. Use a token with bucket listing, or a Backblaze application key with access to
  the buckets you need.
- **Cache:** full VFS cache makes reads and writes reliable, at the cost of disk space. The default
  cap is 10 GB per mount.
- **TeraBox:** community backend, read/write support varies, and the session can expire. The login
  window keeps its own persistent WebView session, so reconnects usually do not need a new password.
- **MediaFire:** dashboard-only. The session token lasts about two years; if MediaFire invalidates it,
  connect the account again. Uploads use MediaFire's single-request API, which is safest for ordinary
  cloud files rather than multi-gigabyte uploads. Search results return only the file name (MediaFire
  does not include the folder path), so opening a result starts at the account root.
- **T-Drive:** mounts need the app open, because the WebDAV bridge runs inside it. Every chunk is a
  separate Telegram message, so a large file creates many messages and uploads are limited by
  Telegram's rate limits. Bot downloads are capped by Telegram's 20 MB per-file limit; T-Drive
  chunks stay well below it.
- **Windows only.** The mount layer is WinFsp.

## Credits

- [rclone](https://rclone.org/) — MIT. The bundled engine is
  [gulp79/rclone-extra](https://github.com/gulp79/rclone-extra), which adds the TeraBox backend.
- [LocalDrive by RaveroCreates](https://github.com/RaveroCreates/LocalDrive) and
  [StrataFuse](https://github.com/sudoaanish/StrataFuse) — design inspiration. No source code from
  either project is included here.

## License

MIT. See [LICENSE](LICENSE).
