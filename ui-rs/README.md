# Study Desk interface in Rust (1.3.0-alpha, stage 1)

The new interface is written in Rust with [Leptos](https://leptos.dev) and compiled to WebAssembly. The classic page
(`app/index.html`) stays the app people use until the new one does everything it does.

## What stage 1 has

- Side menu (bottom bar on phones), light / dark / auto theme button.
- Settings > Appearance: theme, liquid glass, background colour or gradient, accent colour, interface size, corners, animations, reset.
- Settings > General: days shown in "Coming up", interface language (all 20).
- Overview, Calendar, To-Do and Grades are placeholders.

Settings are saved under the same keys as the classic page (`sd-prefs-v1`, `sd-theme`, `study-desk-lang-v1`), so both read each other's choices.
The translations are the files in `app/lang/`, built into the program.

## Layout

| File | What it is |
|---|---|
| `src/color.rs` | hex, blend, luminance, contrast |
| `src/prefs.rs` | the settings, their checks, and `look()` (the port of `applyLook`) |
| `src/i18n.rs` | the 20 languages, `{name}` holes, plural forms |
| `src/app.rs` | the Leptos page |
| `style.css` | colours and layout (same tokens as the classic page) |

## Test and build

```
cd ui-rs
cargo test            # logic, on any computer
cargo clippy --all-targets -- -D warnings
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
trunk build --release # writes dist/
```

GitHub builds it in `.github/workflows/ui-rs.yml` and keeps `dist/` as the `ui-rs-dist` artifact.

## Not done yet

Stages 2 to 4: the planner screens, sync / voice / AI / reminders, and loading this page in the desktop program and in the phone app.
The desktop and phone content-security rules need `'wasm-unsafe-eval'` before they can run WebAssembly.
