// localhotel UI. Plain JS, no build step. Talks to the Rust side via Tauri's invoke.
const invoke = window.__TAURI__.core.invoke;
const $ = (sel) => document.querySelector(sel);

let apps = [];
let lastRender = "";
let selectedLogId = null;
let editingId = null;
const busy = new Set();

// ---------- helpers ----------

function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") node.className = v;
    else if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
    else if (v !== undefined && v !== null && v !== false) node.setAttribute(k, v === true ? "" : v);
  }
  for (const c of children.flat()) {
    if (c === null || c === undefined || c === false) continue;
    node.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return node;
}

// 20x20 glyphs in the design system's style (file, edit and remove are its own drawings).
const ICONS = {
  start: '<path d="M6.4 4.4v11.2L15.4 10Z" fill="currentColor" stroke="currentColor" stroke-width="2.3" stroke-linejoin="round"/>',
  stop: '<rect x="4.6" y="4.6" width="10.8" height="10.8" rx="2.4" fill="currentColor"/>',
  open: '<path d="M8.4 4.2H5.6a1.8 1.8 0 0 0-1.8 1.8v8.4a1.8 1.8 0 0 0 1.8 1.8H14a1.8 1.8 0 0 0 1.8-1.8v-2.8M11.6 3.8h4.6v4.6M15.8 4.2 9.4 10.6" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"/>',
  logs: '<path d="M5.5 3.2h5.8l4.2 4.2v8.2a1.8 1.8 0 0 1-1.8 1.8H5.5a1.8 1.8 0 0 1-1.8-1.8V5a1.8 1.8 0 0 1 1.8-1.8Z" stroke="currentColor" stroke-width="2.3" stroke-linejoin="round"/><path d="M10.8 3.2V8h4.7L10.8 3.2Z" fill="currentColor"/>',
  edit: '<path fill-rule="evenodd" clip-rule="evenodd" d="M8.7 2.5a1.3 1.3 0 0 1 2.6 0l.2 1.2a5.8 5.8 0 0 1 1.7.7l1-.7a1.3 1.3 0 0 1 1.8 1.8l-.7 1c.3.5.5 1.1.7 1.7l1.2.2a1.3 1.3 0 0 1 0 2.6l-1.2.2a5.8 5.8 0 0 1-.7 1.7l.7 1a1.3 1.3 0 0 1-1.8 1.8l-1-.7a5.8 5.8 0 0 1-1.7.7l-.2 1.2a1.3 1.3 0 0 1-2.6 0l-.2-1.2a5.8 5.8 0 0 1-1.7-.7l-1 .7a1.3 1.3 0 0 1-1.8-1.8l.7-1a5.8 5.8 0 0 1-.7-1.7l-1.2-.2a1.3 1.3 0 0 1 0-2.6l1.2-.2c.2-.6.4-1.2.7-1.7l-.7-1a1.3 1.3 0 0 1 1.8-1.8l1 .7c.5-.3 1.1-.5 1.7-.7l.2-1.2ZM10 7.4a2.6 2.6 0 1 0 0 5.2 2.6 2.6 0 0 0 0-5.2Z" fill="currentColor"/>',
  folder: '<path d="M3.4 14.6V5.8A1.6 1.6 0 0 1 5 4.2h2.8l1.9 2.2H15a1.6 1.6 0 0 1 1.6 1.6v6.6a1.6 1.6 0 0 1-1.6 1.6H5a1.6 1.6 0 0 1-1.6-1.6Z" stroke="currentColor" stroke-width="2.3" stroke-linejoin="round"/><path d="M3.4 8.6h13.2" stroke="currentColor" stroke-width="2.3"/>',
  remove: '<path d="M4 5.8h12M8 3.2h4M6 5.8l.8 10.2a1.8 1.8 0 0 0 1.8 1.6h2.8a1.8 1.8 0 0 0 1.8-1.6L14 5.8M10 9v5.2" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>',
};

function icon(name) {
  const t = document.createElement("template");
  t.innerHTML = `<svg class="ui-icon" viewBox="0 0 20 20" fill="none" aria-hidden="true">${ICONS[name]}</svg>`;
  return t.content.firstChild;
}

let toastTimer;
function toast(msg) {
  const t = $("#toast");
  t.textContent = msg;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.hidden = true), 5000);
}

async function call(cmd, args) {
  try {
    return await invoke(cmd, args);
  } catch (e) {
    toast(String(e));
    throw e;
  }
}

function stateOf(a) {
  if (a.running && (a.listening || !a.url)) return { cls: "ready", room: "on", text: "Running" };
  if (a.running) return { cls: "starting", room: "starting", text: "Starting…" };
  if (a.listening) return { cls: "warn", room: "off", text: "Port already in use" };
  return { cls: "", room: "off", text: "Stopped" };
}

// ---------- list ----------

// The windows are drawn with Anybody. It loads alongside the first list, not before it.
const fontsReady = document.fonts.load("800 40px Anybody", "a").catch(() => {});

async function refresh() {
  try {
    apps = await invoke("list_apps");
  } catch (e) {
    return;
  }
  await fontsReady;
  render();
}

function render() {
  const key = JSON.stringify([apps, [...busy], selectedLogId]);
  if (key === lastRender) return;
  lastRender = key;

  const running = apps.filter((a) => a.running).length;
  $("#summary").textContent = apps.length
    ? `${apps.length} app${apps.length === 1 ? "" : "s"}, ${running} running`
    : "Your local web apps";
  $("#empty").hidden = apps.length > 0;

  const list = $("#app-list");
  list.replaceChildren(
    ...apps.map((a) => {
      const st = stateOf(a);
      const isBusy = busy.has(a.id);
      const room = el("canvas", { class: "room", title: st.text });
      Chrome.paintRoom(room, a.name, st.room);
      const mainBtn = a.running
        ? el("button", { class: "stop main-btn", disabled: isBusy, onclick: () => stop(a.id) }, icon("stop"), "Stop")
        : el("button", { class: "primary main-btn", disabled: isBusy, onclick: () => start(a.id) }, icon("start"), "Start");
      return el(
        "li",
        { class: "app" + (selectedLogId === a.id ? " selected" : "") },
        room,
        el(
          "div",
          { class: "info" },
          el("div", { class: "name" }, a.name, el("span", { class: "state " + st.cls }, st.text)),
          el("div", { class: "meta" }, el("code", {}, a.command), "  ·  ", a.url || "no URL"),
          el("div", { class: "meta dir", title: a.dir }, a.dir)
        ),
        el(
          "div",
          { class: "buttons" },
          mainBtn,
          el("button", { class: "icon", "aria-label": "Open", disabled: !a.url, title: a.url ? `Open ${a.url}` : "Add a URL to open it", onclick: () => call("open_in_browser", { id: a.id }) }, icon("open")),
          el("button", { class: "icon", "aria-label": "Logs", title: "Logs", onclick: () => showLogs(a.id) }, icon("logs")),
          el("button", { class: "icon", "aria-label": "Edit", title: "Edit", onclick: () => openEditor(a) }, icon("edit")),
          el("button", { class: "icon", "aria-label": "Folder", title: "Open the folder", onclick: () => call("open_folder", { id: a.id }) }, icon("folder")),
          el("button", { class: "icon danger", "aria-label": "Remove", title: "Remove", onclick: () => remove(a) }, icon("remove"))
        )
      );
    })
  );
}

async function start(id) {
  busy.add(id);
  render();
  try {
    await call("start_app", { id });
    showLogs(id);
  } catch (_) {
    showLogs(id);
  } finally {
    busy.delete(id);
    refresh();
  }
}

async function stop(id) {
  busy.add(id);
  render();
  try {
    await call("stop_app", { id });
  } catch (_) {
  } finally {
    busy.delete(id);
    refresh();
  }
}

async function remove(a) {
  const msg = a.running
    ? `Stop and remove ${a.name}? Its files stay where they are.`
    : `Remove ${a.name} from localhotel? Its files stay where they are.`;
  if (!confirm(msg)) return;
  await call("remove_app", { id: a.id });
  if (selectedLogId === a.id) hideLogs();
  refresh();
}

// ---------- logs ----------

function showLogs(id) {
  selectedLogId = id;
  const a = apps.find((x) => x.id === id);
  $("#log-title").textContent = `Logs: ${a ? a.name : ""}`;
  $("#log-panel").hidden = false;
  lastRender = "";
  render();
  refreshLogs();
}

function hideLogs() {
  selectedLogId = null;
  $("#log-panel").hidden = true;
  lastRender = "";
  render();
}

let lastLogText = null;
async function refreshLogs() {
  if (!selectedLogId) return;
  let lines;
  try {
    lines = await invoke("app_logs", { id: selectedLogId });
  } catch (_) {
    return;
  }
  const text = lines.length ? lines.join("\n") : "No output yet. Press Start to run the app.";
  if (text === lastLogText) return;
  lastLogText = text;
  const body = $("#log-body");
  body.textContent = text;
  if ($("#log-follow").checked) body.scrollTop = body.scrollHeight;
}

$("#log-close").addEventListener("click", hideLogs);

// ---------- register / edit ----------

const dialog = $("#editor");
const form = $("#editor-form");

function envToText(env) {
  return Object.entries(env || {}).map(([k, v]) => `${k}=${v}`).join("\n");
}

function textToEnv(text) {
  const env = {};
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const i = line.indexOf("=");
    if (i <= 0) throw new Error(`"${line}" isn't KEY=value`);
    env[line.slice(0, i).trim()] = line.slice(i + 1);
  }
  return env;
}

function openEditor(a) {
  editingId = a ? a.id : null;
  $("#editor-title").textContent = a ? `Edit ${a.name}` : "Register app";
  form.dir.value = a ? a.dir : "";
  form.name.value = a ? a.name : "";
  form.command.value = a ? a.command : "";
  form.url.value = a ? a.url : "";
  form.env.value = a ? envToText(a.env) : "";
  $("#editor-error").hidden = true;
  dialog.showModal();
  form.dir.focus();
}

// Fill blank fields from what's in the folder (package.json, manage.py, ...).
function applyGuess(guess) {
  if (!guess) return;
  form.dir.value = guess.dir;
  for (const f of ["name", "command", "url"]) {
    if (!form[f].value.trim() && guess[f]) form[f].value = guess[f];
  }
}

$("#browse").addEventListener("click", async () => {
  try {
    applyGuess(await invoke("pick_folder"));
  } catch (e) {
    showFormError(String(e));
  }
});

form.dir.addEventListener("change", async () => {
  if (!form.dir.value.trim()) return;
  try {
    applyGuess(await invoke("detect_folder", { dir: form.dir.value }));
  } catch (_) {
    // A typo'd folder gets reported on Start; no need to nag while typing.
  }
});

function showFormError(msg) {
  const e = $("#editor-error");
  e.textContent = msg;
  e.hidden = false;
}

$("#editor-cancel").addEventListener("click", () => dialog.close());

form.addEventListener("submit", async (ev) => {
  ev.preventDefault();
  let env;
  try {
    env = textToEnv(form.env.value);
  } catch (e) {
    showFormError(e.message);
    return;
  }
  const app = {
    id: editingId || "",
    name: form.name.value,
    dir: form.dir.value,
    command: form.command.value,
    url: form.url.value,
    env,
  };
  try {
    await invoke("save_app", { app });
  } catch (e) {
    showFormError(String(e));
    return;
  }
  dialog.close();
  refresh();
});

$("#add-btn").addEventListener("click", () => openEditor(null));
$("#empty-add").addEventListener("click", () => openEditor(null));

// ---------- go ----------

Chrome.onLettersReady = () => {
  lastRender = "";
  render();
};
refresh();
const paintHeader = () => Chrome.paintSky($("#sky"));
paintHeader();
let resizeFrame = 0;
addEventListener("resize", () => {
  cancelAnimationFrame(resizeFrame);
  resizeFrame = requestAnimationFrame(paintHeader);
});

// Port checks happen in the background; this arrives as soon as one changes.
window.__TAURI__.event.listen("apps-changed", refresh);
setInterval(refresh, 1500);
setInterval(refreshLogs, 1000);
