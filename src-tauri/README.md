# Study Desk in Rust (Tauri)

This folder is the Rust version of the desktop program. It replaces Electron (`desktop/`) and, later, Capacitor (`mobile/`).
The page `app/index.html` stays exactly as it is; Rust only supplies what the page asks the program for.

**Why:** one code base for every device, and less power and memory. Tauri shows the page in the system web view
(WebView2 on Windows, WebKit on Mac) instead of shipping a whole Chromium.

## Layout

| Place | What it is |
|---|---|
| `core/` | `studydesk-core`: everything that needs no window. Tested anywhere with `cargo test -p studydesk-core`. |
| `src/lib.rs` | The window shell: opens the page, forwards calls to the core, keeps links safe. |
| `src/bridge.js` | Gives the page `window.studyDesk` (same shape as `desktop/preload.js`), so the page does not change. |
| `core/data/*.json` | Copies of `desktop/ai/catalog.json` and `desktop/voice/catalog.json`. Move them here for good when `desktop/` is removed. |
| `tauri.conf.json`, `capabilities/` | Program settings and what the window may do. |

## Status of the move from Electron

| Part | Electron file | Rust | State |
|---|---|---|---|
| Sync keys and sealed messages | `desktop/sync/crypto.js` | `core/src/sync_crypto.rs` | Done. Byte-compatible: test vectors come from the Node code. |
| Settings: storage, folders, meters | `desktop/settings/*` | `core/src/settings/*` | Done and wired to the page. |
| Safe links | `desktop/security.js` | `core/src/links.rs` | Done and wired. |
| Catalog readers | `desktop/ai/catalog.js`, `voice/catalog.js` | `core/src/catalog.rs` | Readers done. The download validators come with the AI part. |
| Sync: Wi-Fi door, relay client, service | `desktop/sync/*` | `core/src/sync/*`, `src/lib.rs`, `src/bridge.js` | Done in code and tested with real sockets. The window side (events, `postMessage` under the page CSP) is not yet run in a real window. |
| AI Tutor: hardware, levels, picker, download, engine, local chat, CLI | `desktop/ai/*` | `core/src/ai/*`, `src/lib.rs`, `src/bridge.js` | Done in code. Tested with a stand-in engine program, real sockets and real child processes. The real llama.cpp engine and the window side are not yet run. |
| Voice: packs, speaking, listening | `desktop/voice/*` | `core/src/voice/*`, `src/lib.rs`, `src/bridge.js`, `src/main.rs` | Done in code. The engine (sherpa-onnx) is called through its C library in a helper process (this same program started with `--voice-worker`). Tested for real on Linux: Kokoro and Supertonic spoke, Moonshine heard it back, through the helper process. Windows/Mac libraries, the window side and the microphone are not yet run. |
| Android | `mobile/` (Capacitor) | not yet | Needs the Android SDK/NDK on the build machine (`tauri android init`). |

A feature that is not ported is simply not offered: the page looks for `window.studyDesk.ai`, `.sync`, `.voice` and `.settings`
one by one. **Do not release this build to people before sync, AI and voice are ported**, or they lose those features.

## Things to know

- **Planner data does not move by itself.** Events, to-dos and grades live in the old Electron window's browser storage. The system web view
  has its own, empty storage. Before switching a PC from the Electron version, sync it to the phone (or export) first.
- The page's CSP blocks Tauri's fast IPC address, so Tauri falls back to its `postMessage` channel. It works, but it must be checked
  in a real window (the browser console shows one CSP notice at start). If it bothers, add `ipc: http://ipc.localhost` to `connect-src`
  in the page and its tests.
- Downloads from the Electron version are found again: if `<config dir>/Study Desk/ai` or `voice-data` exists, it is used.

## Build

```
node scripts/prepare-tauri.js          # puts app/index.html into src-tauri/dist
cd src-tauri
cargo test -p studydesk-core           # works on any machine
npx @tauri-apps/cli@2 build            # needs the system web view libraries (Linux) / WebView2 (Windows) / Xcode (Mac)
```

CI (`.github/workflows/tauri-check.yml`) compiles, tests and lints on Linux, Windows and Mac for every push to `tauri-rust`.
