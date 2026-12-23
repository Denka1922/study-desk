# Languages in Study Desk

Study Desk's menus, Settings page and main buttons come in 20 languages. This folder holds them.

## Which languages, and why

The list follows the most spoken languages on Earth by **total speakers (first and second language)**, from Ethnologue's 2026 edition as shown on Wikipedia's [List of languages by total number of speakers](https://en.wikipedia.org/wiki/List_of_languages_by_total_number_of_speakers), checked against Britannica.

In order: English, Mandarin Chinese (Simplified), Hindi, Spanish, Arabic, French, Bengali, Portuguese, Indonesian, Urdu, Russian, German, Japanese, Marathi, Vietnamese, Telugu, Swahili, Hausa, Turkish and Filipino.

Three entries in the real top 25 are replaced on purpose, because an app interface needs a standard written form:

- **Nigerian Pidgin** has no standard written form that apps use.
- **Egyptian Arabic** is covered by Arabic (Modern Standard Arabic is what apps are written in).
- **Western Punjabi** is taught and written in Urdu, which is already in the list.

**Filipino** (Tagalog), the next language with a written standard, takes the 20th place.

Arabic and Urdu are written right to left, and the page switches direction automatically.

## What is translated

The menus, the Settings page, the Overview, Calendar, To-Do, Grades and Shortcuts screens, the add and edit windows, the status texts, the Sync button, and dates and "in 3 days" style times in each language's own form. The AI Tutor (setup, courses, lessons, quizzes, exams, results, usage counter), the local AI, CLI and voice screens are translated too. Still in English: the Sync window, and texts the desktop program itself supplies (model descriptions, tool install and sign-in text, voice-pack blurbs, error messages from the program).

Some languages have more than one plural form (for example Russian and Arabic). Their files hold extra keys such as `rel.in.few`; `scripts/build-lang.js` accepts them only next to the matching `.other` key.

**These translations were made by a machine and may contain mistakes.** If you speak one of these languages, please fix them. It is the quickest way to help.

## How to fix or add a translation

1. Open the file for your language, for example `tr.json` for Turkish. Each line is `"key": "text"`.
2. Change only the text on the right. Keep anything in `{curly braces}` exactly as it is: the app fills those in (a size, a name, a number). You can move them to fit your grammar.
3. `en.json` is the English original. Do not add HTML or line breaks.
4. Send a pull request on GitHub. Before you do, run `node scripts/build-lang.js` (it tells you if a key is missing or broken), and `node scripts/check.js`. The interface in `ui-rs/` has these files built in.

To add a 21st language, add it to `languages.json`, copy `en.json` to `<code>.json`, translate it, and run the same command.
