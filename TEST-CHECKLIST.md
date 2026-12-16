# Study Desk: test checklist

Nobody could run the Windows program or the Android app while they were being built, so these checks are the real test. Do them once after the first GitHub build (Windows) and once after you build the app in Android Studio (Android). Tick each box. If something fails, write down the step number and what you saw, then send me that (plus the GitHub log or the Android Studio error if there is one).

## A. Windows installer (`Study-Desk-Setup-<version>.exe`)

Use a Windows 64-bit PC. Download the file from the Release page or the download page.

- [ ] A1. Double-click the file. Windows may show "Windows protected your PC" (the "unknown publisher" warning). Click **More info**, then **Run anyway**. This is expected, because the program is not signed with a paid certificate. If Windows 11 blocks it with no "Run anyway" button, **Smart App Control** is on: turn it off under Windows Security, App & browser control (it cannot be turned back on), or test on another PC.
- [ ] A2. The installer finishes without asking for an administrator password.
- [ ] A3. A **Study Desk** icon appears on the desktop and in the Start menu, and it shows the Study Desk icon (not a blank or default icon).
- [ ] A4. The program opens in its own window titled "Study Desk". There is no menu bar.
- [ ] A5. Resize the window as small as it goes. It stops at a small phone-like size (about 360 x 600) and nothing is cut off or overlapping.
- [ ] A6. Add a to-do, a deadline and an exam. They all show up.
- [ ] A7. Close the program with the X. Open it again from the desktop icon. **Everything you added is still there.**
- [ ] A8. Try to open a second copy while the first is running. No second window appears; the first one comes to the front.
- [ ] A9. Click any shortcut or link in the app that goes to a website. It opens in your normal browser, and the Study Desk window stays where it was.
- [ ] A10. Open the **Tutor** page. The page opens and shows the "add your API key" setup (the AI Tutor itself still needs your own key until the local AI step is built).
- [ ] A11. Restart the PC (or sign out and in), open Study Desk again. Your data is still there.
- [ ] A12. Uninstall it: Windows **Settings > Apps > Installed apps > Study Desk > Uninstall**. It is removed, and the desktop and Start menu icons are gone.
- [ ] A13. Install it again. Check if your old data is still there (the uninstall may keep or remove it; just note which).

## B. Windows portable (`Study-Desk-<version>-portable.exe`)

- [ ] B1. Put the file in any folder (for example `Documents`, or a folder with a space or a Turkish letter in its name, like `Çalışma Dosyaları`). Double-click it. After the same "unknown publisher" warning (A1), the program opens.
- [ ] B2. Nothing was installed: no new desktop or Start menu icon.
- [ ] B3. Do A4, A6, A7 (add data, close, reopen from the same file). Data is still there.
- [ ] B4. Do A9 and A10 (links and Tutor page).
- [ ] B5. Move the portable file to a different folder and open it. Say whether your data is still there or not (it is fine either way, but I need to know).

## C. Download page (after the first tag is built and GitHub Pages is on)

- [ ] C1. Open the page address `https://<your-github-name>.github.io/<repository-name>/`.
- [ ] C2. It shows the version number, the date, and two buttons: **installer** and **portable**.
- [ ] C3. Both buttons download the right file (names match the Release page).
- [ ] C3b. Download page, section **Tell us what you think**: choose where and which part, write a sentence under **What went wrong?** and press **Open the report on GitHub**. GitHub opens in a new tab with the form already filled in (title, where, part, version, text). With fewer than 10 characters the button explains what is missing and opens nothing.
- [ ] C3c. Same section, **Write the review on GitHub**: GitHub opens the review form with the rating, the program and the text filled in. Submit one test review, then add the label `review-approved` to it on GitHub: after a few minutes it appears under **Reviews** without any name, and the average is shown. Remove the label to hide it again. Then delete the test issue.
- [ ] C4. The Android card says "coming soon on Google Play" until you publish or attach an APK to the release. With no APK attached to the release there is **no** APK link anywhere. With a file named `Study-Desk-<version>-android.apk` attached, the card shows **Download the Android app (APK)** with the file name and size, and on a phone the big button at the top downloads it. Once the Google Play address is set, **Get it on Google Play** comes first and the APK button stays as a second choice.
- [ ] C5. Open the page on your phone. Nothing is cut off at the sides, and the dark mode follows the phone's setting.

## D. Android app (after you build it in Android Studio, before uploading to Google Play)

Run it on a real phone (USB cable, with Developer options and USB debugging turned on) or in the Android Studio emulator. Use the **debug** run first. After you build the signed `.aab`, repeat D4 to D12 through a Play Console **internal testing** release if you can, because that is the build users will get.

- [ ] D1. In the `mobile` folder you ran `npm install` and `npm run sync` (see `PLAY-STORE.md`). Android Studio opens the `mobile/android` folder and Gradle sync finishes without errors.
- [ ] D2. The app installs and opens. The launcher icon is the Study Desk icon and looks right in both the square and round shapes.
- [ ] D3. The app name under the icon is "Study Desk".
- [ ] D4. The planner opens full screen, nothing is cut off by the camera notch or the bottom bar.
- [ ] D5. Add a to-do, a deadline and an exam. They show up.
- [ ] D6. Close the app fully (swipe it away from recent apps). Open it again. **Your data is still there.**
- [ ] D7. Turn the phone sideways and back. Nothing breaks or is lost.
- [ ] D8. Tap a link that goes to a website. It opens in the phone's browser, not inside the app.
- [ ] D9. Open the **Tutor** page. It opens and shows the key setup. With airplane mode on, the app still opens and your data is visible (only the AI needs internet).
- [ ] D10. Press the phone's Back button on the main screen. The app closes or goes back sensibly and does not crash.
- [ ] D11. Open **Settings > Apps > Study Desk > Permissions**. The only access it lists is internet (that one is not shown as a permission to allow). No camera, location, contacts or storage access is requested.
- [ ] D12. Uninstall it and check the icon is gone.

## E. Before you press "Publish" in Google Play

- [ ] E1. The `versionCode` in `mobile/version.json` is higher than any version you uploaded before (Google Play rejects a repeated number).
- [ ] E2. You kept your upload key file and its passwords in a safe place **outside** the project folder, and have a backup.
- [ ] E3. You read the Play Console's current requirements list (account verification, testing period for new accounts, minimum Android target level, data safety form, content rating, privacy policy page). `PLAY-STORE.md` explains each one.
- [ ] E4. You decided what to do about the AI Tutor's Google Play rules (AI-generated content and data sent to a third party). `PLAY-STORE.md` explains this.

## F. If something fails

Send me:
1. The step number (for example "A7").
2. What you expected and what happened (a screenshot is great).
3. For a GitHub build problem: the red step's log text from the **Actions** tab.
4. For an Android problem: the error text from Android Studio's **Build** or **Logcat** panel.
Do not send any API key or keystore password.

## G. Mac app (`Study-Desk-<version>-mac-arm64.zip` for M1 or newer, `-x64.zip` for Intel)

- [ ] G1. Unzip, drag Study Desk to Applications. On the first open the Mac blocks it: macOS 15 or newer: System Settings > Privacy & Security > Open Anyway; older macOS: right-click the app > Open. It must start after that.
- [ ] G2. The window opens with the planner; the Study Desk menu is at the top of the screen.
- [ ] G3. Add a to-do, press Cmd+C and Cmd+V in a text field (copy and paste work), then quit with Cmd+Q and open again: the to-do is still there.
- [ ] G4. A link in the planner opens in your browser, not inside the app.
- [ ] G5. If macOS says the app is "damaged": run `xattr -cr "/Applications/Study Desk.app"` in Terminal once and try again.

## H. Local AI (Windows and Mac program only; needs about 3 to 20 GB free disk space and an internet connection for the one-time download)

- [ ] H1. AI Tutor > Local. The screen shows your device: memory in GB, number of cores and your graphics card (or "no separate graphics card"). Compare with Task Manager (Windows) or About This Mac. It says what it will recommend and why.
- [ ] H2. Press each power level (Light, Medium, High, Extra high, Max). The recommended model line updates each time, and the "may use up to ... of memory" text grows with the level. On a small PC a low level may offer only the smaller model.
- [ ] H3. Press Download. You see the license link first. The progress bar moves; press Cancel, then Download again: it continues, it does not start over. Let it finish.
- [ ] H4. Windows only: antivirus or SmartScreen may react to the downloaded engine (`llama-server`). If it asks, choose to allow it, and tell me exactly what it said.
- [ ] H5. Mac only: if macOS blocks `llama-server` the first time, System Settings > Privacy & Security > Open Anyway, then press Start again.
- [ ] H6. Press Start. After up to a minute you land on the Tutor. Build a course in English and a lesson. Check that it answers in plain, sensible text (not empty, not cut off).
- [ ] H7. While it answers, open Task Manager (Windows) or Activity Monitor (Mac). Memory use of `llama-server` must stay below the level's limit at Light, Medium, High, Extra high and Max (try two of them). With a graphics card, GPU use should rise (Vulkan on Windows, Metal on Apple Silicon).
- [ ] H8. The token counter under the chat shows "Last answer" and "This session" and grows with each answer. Roughly compare the numbers with the length of the text.
- [ ] H9. Choose another language (for example Turkish): a weak-language warning must appear for a Nemotron model; Qwen3 must not show it.
- [ ] H9a. Under **Choose another model** you see every downloadable model (Nemotron 3 Nano 4B and 30B, Nemotron Nano 9B v2, Nemotron 3.5 Bolt and Lightning, GLM-4-9B, GLM-4.7-Flash, Qwen3 4B and 8B). Models that are too big for the power level say "Too big for this level". Nemotron 3 Super, 3.5 Super VL and 3 Ultra are in a separate "too big" box, cannot be clicked and say what they need.
- [ ] H9b. Download and start one model that is not the first one (for example Qwen3 8B). Build a lesson. It must show coloured tip, note or warning boxes, a formula block or numbered steps where the AI used them, then the quiz. Switch light and dark: all boxes stay readable.
- [ ] H10. Quit the program. In Task Manager or Activity Monitor no `llama-server` may remain after a few seconds. Open it again: Start works without downloading again.
- [ ] H11. Back on the Local screen press Delete downloaded model: Start becomes disabled and the disk space is freed.

## I. CLI AI (Windows and Mac program only; only for tools you have installed)

- [ ] I1. AI Tutor > CLI. Every tool is listed: OpenAI Codex CLI, Gemini CLI, goose. Installed ones say Found with a version, the others say Not found, show how to install them and cannot be chosen. Install one in a terminal and press Check again: it turns to Found.
- [ ] I2. Each tool says where your questions go (cloud or your PC). Confirm that matches how you set the tool up; for goose it depends on the provider you chose in `goose configure`.
- [ ] I3. For each tool you have, sign in once in a terminal (the screen shows the command), choose the tool, build a course and ask a chat question. The answer must be plain text and the tool must not change any file in your folders.
- [ ] I4. If you are not signed in, the error must say to sign in (login), not show a stack trace.
- [ ] I5. Press Stop during a long answer: it stops, and nothing keeps running in Task Manager or Activity Monitor afterwards.
- [ ] I6. The token counter appears. Compare its numbers with the tool's own usage numbers if it shows any (CLI numbers are estimates and say "about").
- [ ] I7. Online key: Use an online key instead still works as before (key, test, save, build a course).
- [ ] I8. Run the manual GitHub run **Verify AI catalog** once (see `FIRST-BUILD.md`) and tell me the result.

## J. Sync (PC program and Android app; needs a real Android phone)

- [ ] J1. PC: Sync > Same Wi-Fi > Show QR code. Windows asks about private networks once: Allow. A QR code appears.
- [ ] J2. Phone (same Wi-Fi): Sync > Scan the code. The camera permission is asked; allow it. It pairs and says Synced within a few seconds.
- [ ] J3. Add an exam on the PC: it appears on the phone within about 10 seconds. Add a to-do on the phone: it appears on the PC.
- [ ] J4. Delete an item on one device: it disappears on the other. Edit the same item on both, a minute apart: the newer edit wins.
- [ ] J5. Close the PC program, change something on the phone, open the PC program again: the change arrives.
- [ ] J6. Turn Wi-Fi off on the phone: the phone says it cannot find the PC and nothing breaks. Turn it on: it syncs again by itself.
- [ ] J7. Restart the router (or move the PC to another Wi-Fi): the phone finds the PC again without scanning.
- [ ] J8. Camera denied: the window says so and the paste option still pairs.
- [ ] J9. Forget this connection on the PC: the phone can no longer sync (it says it cannot find the PC). Pair again with the new code.
- [ ] J10. AI Tutor: build a course on the PC; it shows up on the phone. The AI key you typed on the PC is NOT on the phone.
- [ ] J11. Relay: deploy it with `relay/README.md`, choose Over the internet, pair, turn the phone's Wi-Fi off (mobile data): changes still arrive within about 30 seconds.
- [ ] J12. Both: works at home on Wi-Fi, and keeps working away from home.

## K. Voice tutor (Windows and Mac program; the device voice also works on Android and in the browser)
K1. Open a lesson. A **Voice tutor** button is shown. Press it: a small card opens in the corner and nothing else on the page changes.
K2. Press **Start** without downloading anything. The tutor thinks, then reads out loud with the computer's own voice. Check that you can hear it and that the words on the card follow the sound.
K3. **Pause**, then **Resume**: it continues from the same sentence. **Stop** goes to the answer box.
K4. Type an explanation and press **Send** (or Enter). The tutor answers it out loud and asks another question.
K5. Under **More voices**, press **Download** for Kokoro (English) or Supertonic 3 (Turkish and others). A bar shows progress. When it ends the new voice is picked. Check it sounds right and the first sentence does not take more than a few seconds.
K6. Change the voice and the speed while it is speaking: it carries on with the new setting.
K7. Close the card with the button and with Esc: the sound stops at once.
K8. Disconnect the internet and read a lesson that was already read once: the downloaded voice still works.
K9. Press **Remove** on a voice: it goes back to "not downloaded".
K10. Mac only: if the first voice does not start, note the message on the card and tell us. (The downloaded engine is signed on the Mac only with an ad-hoc signature.)
K11. If you run VoiceStudio on this device: press **Check again**; its voices appear in the voice list.

## L. Speaking your answers (Windows and Mac program only)
L1. Under **More**, **Voices and listening**, press **Download** on **English (small)**. A bar shows progress, then it says installed. Without a listener, the Voice tutor card shows a note to download one and no microphone button.
L2. Open a lesson, start the Voice tutor, let it ask its question. Press the microphone button. **Windows:** the first time, allow the microphone. **Mac:** the system asks "Study Desk would like to access the microphone": press OK. If you pressed Don't Allow, the card says the microphone is blocked and where to change it (Windows: Settings, Privacy, Microphone; Mac: System Settings, Privacy & Security, Microphone).
L3. **Push to talk** is selected by default. Press **Speak**, say a sentence, press **Stop**. The words appear in the answer box. Check they are right and that you can edit them, then press **Send**.
L4. Watch the level bar while you talk: it moves with your voice and stays still when you are quiet.
L5. Pick **Mic open**. Reload the program: **Mic open** is still selected. On the next question press the microphone button once, talk and then stay quiet: it stops by itself after a moment and fills the answer box.
L6. Mic open: after you send that answer, on the next question the microphone should open by itself (the level bar appears). Type a few letters in the answer box first: it must NOT open then.
L7. Mic open: say nothing for about 12 seconds. It closes and says nothing was heard. Nothing is typed.
L8. Press **Esc** while the microphone is open: it stops first; a second **Esc** closes the card.
L9. Switch back to **Push to talk** and check that the microphone never opens by itself.
L10. Try a very short sound (a cough): you get "too short" or "nothing heard", not an error.
L11. Disconnect the internet and speak: it still works (the listener is on this device).
L12. Press **Remove** on the listener: the microphone button goes away.
L13. Android: there is no microphone button and nothing is asked.
L14. Mac only: if the listener does not start, note the message on the card and tell us.

## M. Settings (Windows and Mac program; Appearance, General (days and language) and Notifications also work on Android)
These need a real computer: the automatic tests use a pretend one.
M1. Open **Settings** in the menu, then **General**. Storage lists what you downloaded (AI models, engine, voices, listening). The total matches what Windows Explorer or Finder shows for the AI and voice folders, roughly.
M2. Press **Remove** on a voice, then **Yes, remove**. The size drops, the voice is gone from **Voices and listening**, and your calendar and grades are untouched.
M3. Set a **Download limit** a little above what you use, then try to download a big model in the AI Tutor: it must refuse with a clear message and download nothing. Clear the limit: the download works again.
M4. **Performance:** the memory and processor bars move while you open a heavy page or start the AI. Compare with Task Manager (Windows) or Activity Monitor (Mac); they should be close.
M5. **Graphics (GPU):** on Windows with an NVIDIA, AMD or Intel card the bar moves while the AI runs (it follows the "GPU engine" counters, like Task Manager). On a Mac it says Mac does not let apps read graphics usage. This is the part that could not be tested before release: write down which card you tried.
M6. **Study Desk files:** each **Open folder** button opens the right folder in Explorer or Finder.
M7. **Language:** pick Turkish, then Arabic. Menus, Settings, Overview, Calendar, To-Do, Grades, Shortcuts, the add windows, the banner and the status line all change, with dates in that language; Arabic reads right to left and nothing runs off the screen. Reload: the choice is remembered. Open the AI Tutor: setup, new course, lessons, quiz, exam, usage line (and, on the desktop app, Local AI, CLI and voice) are in that language too. Only the Sync window and texts supplied by the desktop program (model descriptions, install text, error messages) stay English.
M8. **Appearance:** switch Auto, Light and Dark: the menu and the right side are always the same tone, the dark theme is neutral grey (#252525), and the round sun, moon or half-circle button in the menu follows the choice. Pick a background colour or gradient: it only tints. Change the accent colour, interface size (computer only), corners and Animations: each one applies at once and survives a restart. Settings shows a section list on the left (a row of tabs on a phone) and the version at the bottom right.
M9. Android: Settings shows the gear button at the top, Appearance, General (days and language) and Notifications work, and Performance says it is for the Windows and Mac program. There is no Storage or Files part in General on the phone.
