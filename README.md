<p align="center">
  <img src="assets/banner.png" alt="LiteApp — Turn any website into a standalone native Windows app" width="100%" />
</p>

<p align="center">
  <a href="https://github.com/amralhakim/liteapp/actions/workflows/build.yml"><img src="https://github.com/amralhakim/liteapp/actions/workflows/build.yml/badge.svg" alt="Build Windows Release" /></a>
  <a href="https://github.com/amralhakim/liteapp/releases/latest"><img src="https://img.shields.io/github/v/release/amralhakim/liteapp?color=ff5500&label=release" alt="Latest Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2bd968" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11-1c1d21" alt="Windows 10/11" />
  <img src="https://img.shields.io/badge/binary-1.7%20MB%20Rust-ff5500" alt="1.7 MB Rust Binary" />
</p>

<p align="center">
  <b>Turn any website into an ultra-lightweight, standalone native Windows app — in one click.</b><br/>
  Zero bundled Chromium. Isolated profiles. Native taskbar icons. Dynamic RAM governor. Built-in Ad Shield.
</p>

<p align="center">
  <a href="https://github.com/amralhakim/liteapp/releases/latest"><b>Download LiteApp.exe (1.7 MB)</b></a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#cli-usage">CLI</a> ·
  <a href="#build-from-source">Build from source</a>
</p>

---

## Why LiteApp?

Most desktop web apps ship an entire copy of Chromium (120–300 MB *each*) via Electron. **LiteApp** is a single `1.7 MB` Rust binary that reuses Windows' built-in WebView2 runtime, strips telemetry/sync/extension overhead, isolates each site's session & taskbar icon, and manages memory dynamically as your system load changes.

| | LiteApp | Electron apps | Browser tabs |
| :--- | :--- | :--- | :--- |
| **App executable** | **1.7 MB** (single file) | 120–300 MB per app | Shared browser |
| **Host process RAM** | **~24 MB** (+ shared WebView2) | 150–400 MB+ per app | Shared + per-tab |
| **Memory governor** | **Dynamic V8 ceiling + soft idle trim** | None by default | Partial tab sleeping |
| **Taskbar & Start Menu** | **Own `AppUserModelID` + `.ico`** | Manual | Grouped under browser |
| **Isolated logins/cookies** | **Yes (per-app profile)** | Yes | Shared |
| **Built-in Ad & Tracker Shield** | **Yes (zero extensions)** | No | Needs extensions |
| **Optional `0% GPU Lock`** | **Yes (1-click per app)** | No | Global flag only |

> **Honest note on WebView2:** LiteApp does *not* ship a custom browser engine — it wraps Windows' pre-installed WebView2 runtime (`msedgewebview2.exe`). The host binary itself is `1.7 MB` / `~24 MB` RAM, and the site renders using the system's shared Chromium/WebView2 engine so modern SPAs and WebAssembly apps (like Chess.com / Stockfish, YouTube, ChatGPT, and Linear) work reliably.

---

## Interface

Designed as a tactile **Cartridge Press** deck — type any URL, watch the preview card grab its favicon and mode badge, and hit **Press App**.

<p align="center">
  <img src="assets/screenshot.png" alt="LiteApp Tactile Cartridge Press UI" width="600" />
</p>

---

## How It Works

### Dynamic RAM Governor (`src/perf.rs`)
Hard-capping V8 memory crashes heavy WASM/React sites (we learned that the hard way with Chess.com + Stockfish), and throttling WebView2's GPU compositor stalls frames. Instead, LiteApp scales dynamically to your machine:

1. **Dynamic V8 heap ceiling at launch:** Queries installed memory via `GlobalMemoryStatusEx` and sets `--js-flags=--max-old-space-size` to `12.5%` of total RAM, clamped between `1024 MB` and `4096 MB` — enough headroom for heavy apps while still catching runaway leaks.
2. **Soft idle working-set trim:** After a LiteApp window sits unfocused for `20 seconds`, it checks each process in the app's tree against a dynamic threshold (`avail_ram / 16`, clamped `180–450 MB`) and calls `SetProcessWorkingSetSizeEx` with `QUOTA_LIMITS_HARDWS_MIN_DISABLE | QUOTA_LIMITS_HARDWS_MAX_DISABLE` — a **soft hint** that lets Windows page out cold RAM without ever blocking allocations or OOM-killing the tab.
3. **Host priority scaling:** Gently lowers only the Rust host process to `BELOW_NORMAL_PRIORITY_CLASS` while unfocused, leaving WebView2's GPU compositor untouched.

### Native Windows Integration
- **Single-instance per app:** Named Win32 mutex (`Local\LiteApp_Instance_<slug>`) focuses your existing window instead of spawning duplicate locked profiles.
- **Built-in Ad & Tracker Shield (`src/adblock.js`):** Blocks common ad/analytics endpoints at `fetch`/`XHR` level and hides ad containers with zero browser extensions.
- **Smart popup & OAuth handling:** Same-site links and common OAuth flows (Google, Apple, Microsoft, Auth0) navigate inside the app; external links open in your default browser.
- **Direct hi-res icon scraper & `.ico` packer (`src/shortcut.rs`):** Scrapes `apple-touch-icon`, `<link rel="icon">`, and web app `manifest` JSON directly from the website (picking the sharpest `128–512px` PNG/ICO), wraps it into a Vista+ `.ico` in pure Rust, and creates Desktop & Start Menu `.lnk` shortcuts.
- **Dark titlebar & geometry persistence:** Uses `DWMWA_USE_IMMERSIVE_DARK_MODE` and remembers each app's window size & maximized state.
- **Optional `0% GPU Lock`:** Per-app toggle passes `--disable-gpu --disable-gpu-compositing` if you want zero GPU usage (useful when rendering, gaming, or running heavy GPU workloads).

---

## Keyboard Shortcuts (Inside Any App)

| Shortcut | Action |
| :--- | :--- |
| `F11` | Toggle borderless fullscreen |
| `F5` / `Ctrl + R` | Reload page |
| `Alt + ←` / `Alt + →` | Back / Forward |
| `Ctrl + +` / `Ctrl + -` / `Ctrl + 0` | Persistent per-app zoom |
| `Ctrl + Shift + C` | Copy current URL |
| `Ctrl + Shift + O` | Open current page in default browser |
| `Ctrl + Shift + M` | Open LiteApp Manager |

---

## CLI Usage

```powershell
# Open the LiteApp Manager UI
LiteApp.exe

# Create & launch a standalone app from the command line
LiteApp.exe --create https://www.chess.com --name "Chess.com" --launch

# Launch an existing app by slug
LiteApp.exe --app chess-com

# Open any URL directly in a temporary window
LiteApp.exe --url https://news.ycombinator.com --name "Hacker News"

# Optional flags: --no-gpu (0% GPU Lock) | --no-adblock
```

---

## Build from Source

Requires **Rust (stable MSVC toolchain)** and **Windows 10/11** (WebView2 is pre-installed on Windows 11).

```powershell
git clone https://github.com/amralhakim/liteapp.git
cd liteapp
cargo build --release
```

The single-file executable builds to `target\release\LiteApp.exe` (`~1.7 MB`, LTO + stripped).

---

## License

MIT — see [LICENSE](LICENSE).
