# Study Desk: project map

Read this first. It says where things are, so you can open the one right file instead of searching.
Study Desk = a personal student planner (calendar, exams and grades, deadlines, to-dos, shortcuts, AI Tutor) shipped as one HTML page inside a Windows/Mac program (Electron), an Android app (Capacitor) and a download page.

## The page comes from `ui-rs/`
The whole interface (planner, settings, AI Tutor, voice, sync) is Rust: Leptos, built to WebAssembly. `bash scripts/build-ui.sh` builds it into **one file**, `app/index.html` (`ui-rs/src/bin/bundle.rs` puts the program, the style and a content security policy inside). That file is not in the repository; never edit it. The programs open it from disk, at the same place as the old page, so saved planners stay.

| In `ui-rs/src/` | What it holds |
|---|---|
| `model.rs`, `prefs.rs`, `i18n.rs` | saved data and its checks, look settings, languages (from `app/lang/`) |
| `app.rs`, `screens.rs` | the frame, settings, and the planner screens |
| `aitutor.rs`, `aisetup.rs`, `ai_core.rs` | the AI Tutor |
| `voice.rs`, `voice_core.rs` | the voice tutor |
| `syncdoc.rs`, `syncrt.rs`, `syncui.rs` | sync (rules, running, screen) |
| `bridge.rs`, `device.rs`, `devpanels.rs`, `reminders.rs`, `update.rs` | what the programs offer (`window.studyDesk`, Capacitor) |

Tests: `cargo test` in `ui-rs/`, and `node smoke.cjs` there (the built page in a real browser).

## This ZIP
| Path | What it is |
|---|---|
| `ui-rs/` | the interface, in Rust (see above); `app/index.html` is built from it |
| `desktop/` | Electron program. `main.js` window and startup, `preload.js` the only bridge to the page (`window.studyDesk.ai`), `security.js` link rules |
| `desktop/ai/` | the Local and CLI AI, main process only (below) |
| `mobile/` | Android (Capacitor); open `mobile/android` in Android Studio. Android has the API key only |
| `site/index.html` | download page, with the **Tell us what you think** section (`initFeedback`, `parseReview`, `loadReviews`): bug form and review form open a filled-in GitHub issue form from `.github/ISSUE_TEMPLATE/` (`bug_report.yml`, `review.yml`; the page fills fields by their `id`); reviews shown are open issues with the label `review-approved`, read as plain text without names |
| `desktop/sync/` | `crypto.js`, `lan-server.js` (phone-facing door), `relay-client.js`, `service.js`, `ipc.js`; the page reaches it through `window.studyDesk.sync` (see `preload.js`) |
| `desktop/voice/` | The Voice tutor, PC side: `catalog.json` (engine and voice files, pinned), `install.js` + `extract.js` (download and unpack), `worker.js` (a separate process that makes the sound), `host.js` (starts and stops it), `service.js` (checks every request, cache, VoiceStudio), `studio.js`, `cache.js`, `ipc.js`; the listener (speech to text) is `ears-config.js` (settings for the engine), `ears-worker.js` (a separate process: voice-activity detection plus the recogniser) and `ears-host.js` (starts and stops it); the page reaches it through `window.studyDesk.voice` (`hear`, `listenInstall`, `listenRemove`). `desktop/permissions.js` lets the app page use the microphone (audio only) and nothing else. In the page: `ui-rs/src/voice.rs` |
| `relay/` | `worker.js` (Cloudflare Worker), `wrangler.toml`, `README.md` |
| `SYNC.md` | the contract for all of the above |
| `scripts/` | `check.js` (all tests), `build-ui.sh` (builds the page), `mac-check.js` (run by the Mac check workflow on real Macs), `make-zip.py`, icons, version scripts |
| `scripts/tests/` | tests of the programs, the relay, the download page and the language files |
| `.github/workflows/` | `build.yml` (test, build Windows and Mac, publish), `verify-catalog.yml` (manual: re-check model file fingerprints), `verify-turkish-listener.yml` (manual: measures the Turkish listener model and tests it; `scripts/verify-turkish-listener.js`) |
| `README.md`, `FIRST-BUILD.md`, `PLAY-STORE.md`, `TEST-CHECKLIST.md` | guides for the owner |

## Settings and languages
- `desktop/settings/`: `storage.js` (sizes and removal), `meters.js` (RAM, CPU, GPU), `files.js` (folders), `ipc.js` (the five `study-desk:settings:*` channels). Started by `startSettings()` in `desktop/main.js`; the page reaches it through `studyDesk.settings` in `preload.js`.
- `app/lang/`: `languages.json`, `en.json` (the keys), one file per language. After changing any of them run `node scripts/build-lang.js` (checks them) and build the page.
- In the page the Settings screens are in `ui-rs/src/app.rs` and `devpanels.rs`.
- Tests: `settings-*.test.js`, `lang.test.js`, `ui-rs/smoke.cjs`.

## Local and CLI AI (`desktop/ai/`)
Flow: page -> `preload.js` -> `ipc.js` (checks the sender and every argument) -> `service.js` (one place that decides) -> the parts below. The page never gets a path, command, port or token.

| File | Job |
|---|---|
| `catalog.json`, `catalog.js` | pinned engine (llama.cpp tag b12360) and models with SHA-256; only https hosts of GitHub and Hugging Face; Qwen3 and GLM are `enabled:false` until verified |
| `levels.js` | the five power levels: memory share, threads, context size |
| `hardware.js`, `picker.js` | read the PC; choose the model and engine build; fit rule `size + KV + 600 MB` |
| `download.js` | verified, resumable download (`DownloadError` codes host, http, network, disk, checksum, cancelled) |
| `engine.js` | install and run `llama-server` on 127.0.0.1 with random port and token; pid file and `reapStale` for a killed app |
| `localchat.js`, `usage.js` | one chat request, thinking-text stripping, token estimates |
| `cli.js`, `cli-tools.json` | Codex, Gemini CLI, goose in read-only one-shot mode; prompt on stdin only; `augmentPath` for Mac |
| `service.js` | `createAiService`: install, start (serialised), chat, CLI, idle stop, errors with plain messages |
| `ipc.js` | the 12 channels and progress throttle |
| `tools/` | maintainer scripts (`pin-catalog.js`), not shipped |

Error kinds seen by the page: auth, quota, rate, network, timeout, cancelled, bad, disk, checksum, ram, engine, nocli.

## Commands
- All tests: `node scripts/check.js` (needs Playwright); no browser: `node scripts/check.js --ci`.
- One file: `node --test scripts/tests/<name>.test.js`. Files ending `.pw.test.js` need Playwright.
- Old page suites (working folder): `bash run-suite.sh $(cat /tmp/suites.txt)`.
- Secret scan, must print nothing: `grep -rIl "AQ\.Ab8RN6" study-desk planner`.
- Project ZIP: `python3 scripts/make-zip.py --out <file>`.
- Windows installer: in `desktop/`, `npm ci` then `npx electron-builder --win nsis --x64 --publish never`. Mac zips: `--mac zip --arm64 --x64`, then ad-hoc sign the `.app` with `rcodesign sign` and re-zip with `zip -ry` (keeps links).

## Test habits
- Write the test, watch it fail for the right reason, then fix.
- Tests of the Local/CLI parts use fakes (fake spawn, fake downloads, a fake llama-server script). Nothing has run on a real Windows or Mac PC, GPU or signed-in CLI; say so when reporting.
- Legacy page tests must keep passing: with no desktop bridge the Tutor works exactly as before (first visit opens the key setup, Gemini preselected).

## Facts about the owner's choices
Unsigned Windows program; Mac ad-hoc signed; Android built by the owner in Android Studio and published to Google Play (GitHub builds no APK; an APK the owner builds and attaches to a release as `Study-Desk-<version>-android.apk` is offered by `site/index.html`); installers are handed over as files (GitHub Pages is not used because of cost); Local AI uses the built-in engine, not Ollama; reply in simple English, the owner is Turkish.
