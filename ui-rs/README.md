# Study Desk interface in Rust (1.3.0-alpha, stages 1 to 3)

The new interface is written in Rust with [Leptos](https://leptos.dev) and compiled to WebAssembly. The classic page
(`app/index.html`) stays the app people use until the new one does everything it does.

## What it has

- Side menu (bottom bar on phones), light / dark / auto theme button.
- **Overview**: pending, due in 7 days, next exam, average grade; "Coming up" and pending lists; shortcuts.
- **Calendar**: month grid, day list, add an exam, assignment, project or other item, delete.
- **To-Do**: add, filter (all / pending / done), complete, delete with a question first.
- **Grades**: per-course lists with bars, overall average, best result, add an exam, add or change a score.
- **Settings** > Appearance (theme, liquid glass, background colour or gradient, accent colour, interface size, corners, animations, reset)
  and General (days in "Coming up", interface language, all 20).

The planner is kept in the same saved document as the classic page (`study-desk-v1`), the settings under `sd-prefs-v1`, `sd-theme`
and `study-desk-lang-v1`, so both pages read each other's choices. Shortcuts and calendar groups are not edited here yet but are
kept whenever this page saves.
The translations are the files in `app/lang/`, built into the program.

## Layout

| File | What it is |
|---|---|
| `src/color.rs` | hex, blend, luminance, contrast |
| `src/prefs.rs` | the settings, their checks, and `look()` (the port of `applyLook`) |
| `src/i18n.rs` | the 20 languages, `{name}` holes, plural forms |
| `src/model.rs` | the planner document, its checks, dates, counting, adding and changing (all tested) |
| `src/screens.rs` | Overview, Calendar, To-Do, Grades |
| `src/app.rs` | the page frame, theme, Settings |
| `smoke.cjs` | opens the built page in Chrome and uses every screen (runs in GitHub) |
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

GitHub builds it in `.github/workflows/ui-rs.yml`, opens it in Chrome with `smoke.cjs`, and keeps `dist/` (`ui-rs-dist`) and
screenshots (`ui-rs-screenshots`) as artifacts. To try it yourself: unzip `ui-rs-dist` and serve the folder
(`python3 -m http.server`); WebAssembly does not load from `file://`.

## Not done yet

- Needs the desktop or phone program (stage 4): sync, voice, AI tutor, phone reminders, and the storage, files and performance meters. Settings shows the same notes the classic page shows in a browser.
- Stage 3 is done: editing an item, calendar groups, the Shortcuts screen (add, move, remove), the example-entries banner, and every Settings tab.
- A first visit shows an empty planner (the classic page seeds example entries; this page only shows and removes them).
- The date shown for "today" is read when a screen opens; it does not roll over at midnight by itself.
- Stage 4: loading this page in the desktop program and in the phone app. Their content-security rules need `'wasm-unsafe-eval'` first.
