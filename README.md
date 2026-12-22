# localhostel

A small desktop app for the web apps you run on your own machine. Register a project once
(folder, start command, URL), then start it, stop it, open it in the browser and watch its
output with one click.

![localhostel](docs/screenshot.png)

## What it does

- **Register an app:** pick its folder and localhostel looks through it, and up to three levels
  of subfolders, for the usual ways to start a local web app, then says what it found:
  `package.json` scripts (npm, pnpm, yarn, bun; Vite, Next, Nuxt, Astro, Angular, SvelteKit,
  Remix, Gatsby, Create React App, plain Node servers), Python (Django, Flask, FastAPI, Streamlit,
  Gradio, `http.server`), Docker Compose, a Procfile, Makefile or justfile targets, Deno, Go,
  Rust (Axum, Actix, Rocket and others), Rails and Rack, PHP and Laravel, ASP.NET, Spring Boot,
  and plain static sites. It skips `node_modules`, build output and virtualenvs, and stops after
  400 ms. When a folder holds several apps, you pick one. If nothing turns up, type the command.
- **Ports:** the URL comes from the project where it says (a port flag in the script, the
  Vite or Astro config, `PORT` in `.env`, Compose `ports`, the server file, the README),
  otherwise from the framework's default, and the form says which. A port the project sets is
  used as is when it's free. When it isn't set, or it's taken by another program or another
  of your apps, you pick from a few free ports and the command or `PORT` is set to match.
  Start checks the port again.
- **Icon:** each app shows its project's own icon, found by itself: first the one its page or web
  manifest declares, then the usual favicon and icon files, then a short search for a favicon or a
  square logo. An app in a subfolder also gets its parent project looked at. This happens when you
  register an app, when you change its folder, and in the background after localhostel opens for
  apps without an icon. You can pick another picture in the form, which is never replaced, or
  remove it, and it stays removed until you press **Find icon**. Without one, the app's window
  shows its first letter.
- **Start / Stop:** runs the command in that folder, with any environment variables you set.
  Stop ends the whole process tree (npm → node → vite), so nothing is left holding the port.
- **Status:** each app is a window with its first letter: pale = stopped, dim = starting, lit = running and answering on its URL.
  If something else is already using an app's port, it says so.
- **Open:** opens the app's URL in your default browser, from the button or the link under its name. **Folder** opens the project folder.
- **Logs:** the last 1,000 lines of output for each app.
- Closing localhostel stops every app it started.

The list is saved to `%APPDATA%\com.linnathoncode.localhostel\apps.json`, a plain JSON file
you can back up or edit by hand.

## Why Tauri

localhostel is built with [Tauri 2](https://tauri.app): a Rust backend and a plain HTML/JS
window (no framework, no frontend build step). On Windows it uses the WebView2 runtime that
ships with Windows 10/11, so the app is a single exe of a few MB that idles at a small
amount of memory, instead of bundling a whole Chromium like Electron does.

## Get the exe

Every push to `main` builds the app on GitHub Actions:

1. Open the repo's **Actions** tab and the latest **Build Windows app** run.
2. Download the **localhostel-windows** artifact and unzip it.
3. Run `localhostel.exe` directly, or `localhostel_0.1.0_x64-setup.exe` to install it with a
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

The release build lands in `src-tauri\target\release\localhostel.exe`, and the installer in
`src-tauri\target\release\bundle\nsis\`.

Run the tests with `cargo test` inside `src-tauri`.

## Tips

- Commands run through `cmd`, so anything you'd type in a terminal works:
  `npm run dev`, `pnpm dev -- --port 4000`, `.venv\Scripts\python manage.py runserver`.
- Set `PORT=4000` (or similar) under environment variables to move an app off a busy port,
  and update its URL to match.
- Apps keep running only while localhostel is open.

## Layout

```
ui/              the window: index.html, style.css, app.js, chrome.js (draws the chrome)
src-tauri/src/
  main.rs        commands the window calls (list, save, start, stop, logs, open)
  runner.rs      starting/stopping processes, log capture, port checks
  discover.rs    finding the ways to start what's in a folder
  icons.rs       finding a project's own icon
  store.rs       apps.json
.github/workflows/build.yml   builds and tests on Windows
```
