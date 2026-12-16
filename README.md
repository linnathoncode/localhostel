# localhotel

A small desktop app for the web apps you run on your own machine. Register a project once
(folder, start command, URL), then start it, stop it, open it in the browser and watch its
output with one click.

![localhotel](docs/screenshot.png)

## What it does

- **Register an app:** pick its folder and localhotel suggests a name, start command and URL
  from what's inside (`package.json` with npm, pnpm, yarn or bun; Django's `manage.py`;
  `app.py` / `main.py`; a plain `index.html`). You can change anything before saving.
- **Start / Stop:** runs the command in that folder, with any environment variables you set.
  Stop ends the whole process tree (npm → node → vite), so nothing is left holding the port.
- **Status:** each app is a window with its first letter: pale = stopped, dim = starting, lit = running and answering on its URL.
  If something else is already using an app's port, it says so.
- **Open:** opens the app's URL in your default browser. **Folder** opens the project folder.
- **Logs:** the last 1,000 lines of output for each app.
- Closing localhotel stops every app it started.

The list is saved to `%APPDATA%\com.linnathoncode.localhotel\apps.json`, a plain JSON file
you can back up or edit by hand.

## Why Tauri

localhotel is built with [Tauri 2](https://tauri.app): a Rust backend and a plain HTML/JS
window (no framework, no frontend build step). On Windows it uses the WebView2 runtime that
ships with Windows 10/11, so the app is a single exe of a few MB that idles at a small
amount of memory, instead of bundling a whole Chromium like Electron does.

## Get the exe

Every push to `main` builds the app on GitHub Actions:

1. Open the repo's **Actions** tab and the latest **Build Windows app** run.
2. Download the **localhotel-windows** artifact and unzip it.
3. Run `localhotel.exe` directly, or `localhotel_0.1.0_x64-setup.exe` to install it with a
   Start menu entry.

Pushing a tag like `v0.1.0` also puts both files on a GitHub Release.

## Build it yourself on Windows

You need, once:

- [Node.js](https://nodejs.org) 18 or newer
- [Rust](https://rustup.rs) (stable, the default `x86_64-pc-windows-msvc` toolchain)
- Microsoft C++ Build Tools: in the Visual Studio Installer pick
  **Desktop development with C++** (rustup offers to install this for you)

Then in the repo folder:

```powershell
npm install
npm run dev     # run it with live reload of the ui/ folder
npm run build   # build the release exe and installer
```

The release build lands in `src-tauri\target\release\localhotel.exe`, and the installer in
`src-tauri\target\release\bundle\nsis\`.

Run the tests with `cargo test` inside `src-tauri`.

## Tips

- Commands run through `cmd`, so anything you'd type in a terminal works:
  `npm run dev`, `pnpm dev -- --port 4000`, `.venv\Scripts\python manage.py runserver`.
- Set `PORT=4000` (or similar) under environment variables to move an app off a busy port,
  and update its URL to match.
- Apps keep running only while localhotel is open.

## Layout

```
ui/              the window: index.html, style.css, app.js, chrome.js (draws the chrome)
src-tauri/src/
  main.rs        commands the window calls (list, save, start, stop, logs, open)
  runner.rs      starting/stopping processes, log capture, port checks
  store.rs       apps.json and the folder auto-detect
.github/workflows/build.yml   builds and tests on Windows
```
