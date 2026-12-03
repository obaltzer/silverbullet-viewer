# SB Viewer

A minimal, **read-only** desktop viewer for [SilverBullet](https://silverbullet.md)
spaces, for Linux, macOS and Windows.

It bundles the MIT-licensed SilverBullet server and runs it in its built-in
`silverbullet publish <folder>` mode, which serves one folder read-only, with no
accounts, and writes nothing to disk. The server listens on `127.0.0.1` only, and a
native webview window (Tauri) displays it. Everything renders as in SilverBullet,
including Lua expressions, queries, and linked mentions. Edits are rejected
by the server.

## Use

    sb-viewer /path/to/space     # or start without arguments and pick a folder

* **File → Open Space…** (Ctrl/Cmd+O) switches to another space folder.
* The last opened space is reopened on the next launch.
* External links open in your normal browser.
* Each space gets a stable local port derived from its path, so the SilverBullet
  client's browser-side cache survives restarts.
* The server process is tied to the app: it stops when the app quits, is
  killed, or crashes (Linux: `PR_SET_PDEATHSIG`; Windows: a kill-on-close job
  object). On macOS, a hard kill (`kill -9`) or a crash can leave the server
  running; it holds no locks and writes nothing.

## Build

Prerequisites: Rust, Node.js. On Linux you also need the
[Tauri system deps](https://v2.tauri.app/start/prerequisites/) (webkit2gtk-4.1, etc.).

    npm ci
    npm run sidecar     # downloads the SilverBullet 3.0.1 server into src-tauri/binaries/
    npm run build       # bundles: .deb/.AppImage, .dmg/.app, .msi/setup.exe

`scripts/prepare-sidecar.sh --release <version>` bundles another SilverBullet
release (3.0.1 or later, which have `silverbullet publish`), and
`scripts/prepare-sidecar.sh --source [checkout]` builds the server from source.
For development, run `npx tauri dev`.

### GitHub Actions

`.github/workflows/build.yml` builds Windows (x64 `.msi` and setup `.exe`),
Linux (`.deb`, `.AppImage`) and macOS (Apple Silicon and Intel `.dmg`):

* **Actions → build → Run workflow**: builds everything and attaches the
  installers to the run as artifacts. You can choose the SilverBullet version.
* **Push a `v*` tag** (e.g. `git tag v0.1.0 && git push --tags`): builds
  everything and creates a draft GitHub Release with all installers.

The Windows job also produces `sb_viewer_<version>_x86_64.exe`, a single file that
needs no installer (see below).

Builds are unsigned: on macOS right-click → Open the first time; on Windows
click through SmartScreen ("More info" → "Run anyway").

### Portable single-file build

    npx tauri build --no-bundle --features embed-server

The `embed-server` feature embeds the SilverBullet server in the app
executable. On first launch it is unpacked to the user's cache folder
(Windows: `%LOCALAPPDATA%\dev.local.sbviewer`, Linux: `~/.cache/dev.local.sbviewer`,
macOS: `~/Library/Caches/dev.local.sbviewer`), once per server version.
A server next to the executable still takes precedence.

It's portable in the "no installer" sense, not "writes nothing": like the
installed app it keeps the last opened space in the user's config folder, and
the webview keeps its cache in the user's local app data. On Windows it needs
the WebView2 runtime, which ships with Windows 11 and current Windows 10. The
installers can install WebView2 if it's missing; the portable exe can't.

## Notes

* Troubleshooting: run with `SB_VIEWER_DEBUG=1` to print the page's console
  messages to the terminal and enable "Inspect Element" (Linux).

* Linux: the app sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` (unless you set it), to
  avoid WebKitGTK's blank-window bug on some GPU drivers.
* Scroll jumps: WebKit (Linux and macOS) clamps the scroll position when the
  content briefly gets shorter. CodeMirror does that when a very tall widget
  leaves the rendered range, so the page jumped up by that widget's height near
  the end. `src-tauri/src/scroll_guard.js` keeps a short-lived minimum height on
  the editor content so these one-frame shrinks never reach the scroller.
* The AppImage keeps its browser data in `~/.local/share/dev.local.sbviewer/appimage-webkit-<version>`,
  one folder per bundled WebKitGTK version: an older WebKit cannot open
  IndexedDB files a newer one wrote, which would stop the SilverBullet client.
* The AppImage embeds the server in the app binary (like the portable exe) and
  unpacks it to `~/.cache/dev.local.sbviewer` on first launch: the AppImage
  tooling runs `patchelf` on bundled executables, which breaks the statically
  linked SilverBullet release binary.
* Spaces must use the SilverBullet 3.x layout: `space-lua`/`space-style` only
  run from pages under `Library/`, and the config page is `Library/Config`.
* The SilverBullet UI runs as a remote `http://127.0.0.1` origin and gets no
  Tauri IPC access.
