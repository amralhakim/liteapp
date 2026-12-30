# LiteApp

**Turn any website into an ultra-lightweight, standalone native Windows app — in one click.**

Built in Rust (`~1.7 MB` single executable) on top of Windows' native WebView2 runtime, with **Windows 11 EcoQoS Efficiency Mode**, automatic background **working-set RAM trimming**, per-app isolated sessions, native `.ico` taskbar/Desktop/Start Menu shortcuts, and a built-in Ad & Tracker Shield.

---

## Why LiteApp?

| Feature | LiteApp | Electron Apps | Chrome / Browser Tabs |
| :--- | :--- | :--- | :--- |
| **Binary size** | **~1.7 MB** | 120–300 MB per app | Shared browser (~400 MB) |
| **Host RAM overhead** | **6–25 MB** | 150–400 MB+ | 300 MB – 2 GB+ |
| **Background hibernation** | **Native Win32 EcoQoS + `SetProcessWorkingSetSizeEx`** | Rarely | Tab sleep (partial) |
| **Isolated profiles & taskbar icons** | **Automatic (`AppUserModelID` + `.ico`)** | Manual | Grouped under Chrome |
| **Built-in Ad & Tracker Shield** | **Yes (zero extensions)** | No | Needs extensions |
| **Optional 0% GPU Lock** | **Yes (1-click per app)** | No | Global flag only |

---

## Key Features

- **Tactile Cartridge Press UI:** Type any URL (e.g. `chess.com`, `youtube.com`, `chatgpt.com`), watch the live cartridge preview grab its favicon, and hit **Press App**.
- **Native Rust Performance Engine (`src/perf.rs`):**
  - Full smooth GPU acceleration while you're using the app.
  - 3 seconds after you switch away or minimize, LiteApp walks its process tree (`LiteApp.exe` + WebView2 child processes), enables **Windows 11 Efficiency Mode (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`)**, drops priority to `BELOW_NORMAL`, and trims unused RAM via `SetProcessWorkingSetSizeEx`.
  - Instantly wakes back to `NORMAL` priority the millisecond you focus the window.
- **Single-Instance Per App:** Clicking an already-open app focuses the existing window instead of spawning duplicate processes.
- **Smart Popup & OAuth Handling:** Same-site links and OAuth sign-in flows (Google, Apple, Microsoft) stay inside the app window; external links open cleanly in your default browser.
- **Lean Chromium Flags:** Disables telemetry, sync, extensions, background networking, and caps V8 heap & renderer count out of the box.
- **Real Windows Integration:** Generates native Vista+ PNG-in-ICO `.ico` icons (zero external image dependencies), Desktop & Start Menu `.lnk` shortcuts, dark titlebar (`DWMWA_USE_IMMERSIVE_DARK_MODE`), and saves each app's window size & maximized state.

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

## Build from Source (Windows)

Requires **Rust (MSVC toolchain)** and Windows 10/11 (WebView2 is built into Windows 11).

```powershell
git clone https://github.com/amralhakim/liteapp.git
cd liteapp
cargo build --release
```

The single-file binary will be at `target\release\LiteApp.exe`.

---

## License

MIT — see [LICENSE](LICENSE).
