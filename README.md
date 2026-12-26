# localhostel

A small Windows app for the web projects you run on your own machine. Add a project once, then
start it, stop it, open it and read its output from one window.

![The list of projects](docs/screenshot.png)

## What it does

- **Finds the start command.** Pick a folder and localhostel looks through it and three levels of
  subfolders. It knows `package.json` scripts, Python, Docker Compose, Procfile, Makefile, justfile,
  Deno, Go, Rust, Ruby, PHP, .NET, Spring Boot and plain static sites. If it finds nothing, type the
  command yourself.
- **Sorts out ports.** It reads the port from the project where it can. If the port is taken, you
  pick a free one and localhostel changes the command or `PORT` to match, unless the project sets its own
  port. Then you change it in the project.
- **Stops everything it started.** Stop ends the whole process tree, so nothing keeps holding the
  port. Closing localhostel stops all your running projects.
- **Notices projects started elsewhere.** If a terminal or a coding agent is already running a
  project, its row says who started it. You can stop it from there, and localhostel asks first.
- **Shows the git branch.** Each project that uses git has its current branch next to its folder.
  An icon on its tile shows the kind of branch, like feat, fix or test. On main there is none.
- **Shows each project's icon.** It uses the favicon or logo it finds in the project, or a picture
  you choose. Without one, you see its first letter.
- **Notices new versions.** Once a day it asks GitHub whether a newer release is out. If so,
  **Update** shows in the menu under the app icon, below **Theme**. It opens the release page, or
  installs the update if the release is signed.

![Adding a project whose usual port is taken](docs/register.png)

![The output of a running project](docs/logs.png)

## Let a coding agent add projects

The exe is also a command line, so an agent needs only the built app. Tell it something like:

> Add this project to localhostel. Run `C:\path\to\localhostel.exe --help` to see how.

```powershell
localhostel.exe add "C:\code\my site"
localhostel.exe list
```

`add` finds the start command the same way the window does. If there are several, or the port is
taken, it adds nothing and tells the agent what to choose from. It never starts, stops or removes a
project. `--json` gives output a program can read.

The installer puts the exe in `%LOCALAPPDATA%\localhostel`. It isn't on `PATH`.

Keep localhostel open if the agent runs inside a packaged app such as Claude's desktop app. Windows
can give those apps a private copy of your project list. When that happens and localhostel is closed,
`add` refuses and says why.

## Install

Open the latest **Build Windows app** run under
[Actions](https://github.com/linnathoncode/localhostel/actions/workflows/build.yml) and download
**localhostel-windows**. The zip has an installer and a `localhostel.exe` that runs without
installing.

Your list is in `%APPDATA%\com.linnathoncode.localhostel\apps.json`.

## Build it

You need [Node.js](https://nodejs.org) 18 or newer, stable [Rust](https://rustup.rs), and **Desktop
development with C++** from the Visual Studio Installer.

```powershell
npm install
npm run dev     # run it
npm run build   # exe and installer, in src-tauri\target\release
```

Run `cargo test` in `src-tauri` for the tests. Set `LOCALHOSTEL_DATA_DIR` to another folder to try a
build without touching your own list.

It's a [Tauri 2](https://tauri.app) app: Rust in `src-tauri`, plain HTML, CSS and JS in `ui`.
