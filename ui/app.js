// localhostel UI. Plain JS, no build step. Talks to the Rust side via Tauri's invoke.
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
  lookForIcons();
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
      // The app's own icon sits on its window when it has one; the window keeps its first letter otherwise.
      const tile = a.icon ? el("span", { class: "tile" }, room, el("img", { class: "app-icon", src: a.icon, alt: "" })) : room;
      const link = a.url
        ? el("a", { class: "url", href: a.url, title: `Open ${a.url}`, onclick: (e) => { e.preventDefault(); call("open_in_browser", { id: a.id }); } }, a.url.replace(/^https?:\/\//, ""))
        : "no URL";
      return el(
        "li",
        { class: "app" + (selectedLogId === a.id ? " selected" : "") },
        tile,
        el(
          "div",
          { class: "info" },
          el("div", { class: "name" }, a.name, el("span", { class: "state " + st.cls }, st.text)),
          el("div", { class: "meta" }, el("code", {}, a.command), "  ·  ", link),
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
    : `Remove ${a.name} from localhostel? Its files stay where they are.`;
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
  hideDiscovery();
  iconRun++;
  iconChoice = a ? a.icon_choice || (a.icon ? "picked" : "") : "";
  setIcon(a ? a.icon : "", "");
  dialog.showModal();
  form.dir.focus();
  if (a && !a.icon && iconChoice !== "removed") findIcon();
}

// ---------- discovery ----------

// What the last discovery filled in. A field still holding that value was never touched by hand, so
// a new folder or a different pick can replace it; anything typed stays.
let autoFilled = { name: "", command: "", url: "" };
let autoEnv = ""; // the KEY=value line discovery added for a port, if any
let discoverRun = 0;
let portRun = 0;

function fill(field, value) {
  const cur = form[field].value.trim();
  if (cur && cur !== autoFilled[field]) return;
  form[field].value = value || "";
  autoFilled[field] = value || "";
}

// Add, change or take out the one env line that picking a port added; lines typed by hand stay.
function setAutoEnv(line) {
  const lines = form.env.value.split(/\r?\n/).filter((l) => l.trim() && l !== autoEnv);
  if (line) lines.push(line);
  form.env.value = lines.join("\n");
  autoEnv = line || "";
}

function useWay(way) {
  form.dir.value = way.dir;
  if (way.name) fill("name", way.name);
  fill("command", way.command);
  fill("url", way.url);
  setAutoEnv("");
  suggestIcon(way);
  showPort(way);
}

// Point the app at another port: through its command where it takes one, else an env variable.
function usePort(way, port) {
  fill("url", `http://localhost:${port}`);
  if (way.port_command) fill("command", port === way.port ? way.command : way.port_command.replaceAll("{port}", port));
  else if (way.port_env) setAutoEnv(port === way.port ? "" : `${way.port_env}=${port}`);
}

// A port the project sets and that's free is used as is. Otherwise (no port set, or it's taken)
// offer a few free ones, the first free one from the framework's default up already picked.
async function showPort(way) {
  const run = ++portRun;
  const box = $("#port-box"), msg = $("#port-msg"), choices = $("#port-choices");
  if (!way.port) {
    box.hidden = true;
    return;
  }
  let c;
  try {
    c = await invoke("check_port", { port: way.port, near: way.port, id: editingId || "" });
  } catch (_) {
    box.hidden = true;
    return;
  }
  if (run !== portRun) return;
  box.hidden = false;
  choices.replaceChildren();
  const taken = c.app ? `already used by ${c.app}` : "in use by another program right now";
  if (way.port_stated && c.free) {
    msg.textContent = `Port ${way.port} is free. It's set in ${way.url_from}.`;
    box.className = "ok";
    return;
  }
  box.className = c.free ? "" : "warn";
  msg.textContent = way.port_stated
    ? `Port ${way.port}, set in ${way.url_from}, is ${taken}.`
    : c.free
      ? `The project doesn't set a port, so pick a free one. ${way.port} is ${way.url_from}.`
      : `The project doesn't set a port, and ${way.url_from} (${way.port}) is ${taken}.`;
  if (!way.port_command && !way.port_env) {
    msg.textContent += ` This app picks its port itself, so change it in ${way.port_stated ? way.url_from : "its config"} to move it.`;
    return;
  }
  if (!c.suggestions.length) return;
  msg.textContent += " Free ports:";
  choices.replaceChildren(
    ...c.suggestions.map((p, i) => {
      const radio = el("input", { type: "radio", name: "port", checked: i === 0 });
      radio.addEventListener("change", () => usePort(way, p));
      return el("label", { class: "port" }, radio, String(p));
    }),
  );
  usePort(way, c.suggestions[0]);
}

// Show what the folder was checked for, then every way found to start it, grouped by app.
async function showDiscovery(lookup) {
  const run = ++discoverRun;
  const box = $("#discover"), title = $("#discover-title"), list = $("#discover-checks");
  const ways = $("#ways"), note = $("#discover-note");
  let found;
  try {
    found = await lookup();
  } catch (e) {
    if (run === discoverRun) showFormError(String(e));
    return;
  }
  if (run !== discoverRun || !found) return; // a newer pick, or the folder dialog was cancelled
  box.hidden = false;
  $("#port-box").hidden = true;
  title.textContent = "Looking for ways to run it…";
  ways.replaceChildren();
  note.hidden = true;
  list.hidden = false;
  // Tick each kind of setup off in turn, so it's clear what was looked for. Instant with reduced motion.
  const step = matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 32;
  const items = found.checks.map((c) => el("li", {}, c.label));
  list.replaceChildren(...items);
  for (let i = 0; i < items.length; i++) {
    if (step) await new Promise((r) => setTimeout(r, step));
    if (run !== discoverRun) return;
    items[i].className = found.checks[i].found ? "yes" : "no";
  }
  if (step) await new Promise((r) => setTimeout(r, 180));
  if (run !== discoverRun) return;

  form.dir.value = found.dir;
  fill("name", found.name);
  const looked = `Looked in ${found.folders} folder${found.folders === 1 ? "" : "s"} in ${found.millis} ms.`;
  if (!found.ways.length) {
    title.textContent = "No start command found";
    const checked = found.checks.map((c) => c.label).join(", ");
    note.textContent = `Checked for ${checked}. ${looked} Type the command you'd run in a terminal in that folder, and its URL if it has one.`;
    note.hidden = false;
    fill("command", "");
    fill("url", "");
    if (iconIsOpen()) findIcon();
    form.command.focus();
    return;
  }
  list.hidden = true;
  const apps = [...new Set(found.ways.map((w) => w.dir))];
  const n = found.ways.length;
  title.textContent =
    apps.length > 1
      ? `Found ${apps.length} apps in ${found.name}. Pick the one to register:`
      : n === 1
        ? `Found a way to run ${found.ways[0].name}`
        : `Found ${n} ways to run ${found.ways[0].name}`;
  ways.className = "ways";
  const rows = [];
  for (const dir of apps) {
    const group = found.ways.filter((w) => w.dir === dir);
    if (apps.length > 1) rows.push(el("p", { class: "group" }, group[0].name, group[0].rel ? el("small", {}, ` ${group[0].rel}`) : null));
    for (const w of group) {
      const radio = el("input", { type: "radio", name: "way", checked: w === found.ways[0] });
      radio.addEventListener("change", () => useWay(w));
      const where = w.port ? `localhost:${w.port}, ${w.url_from}` : "no port found";
      rows.push(el("label", { class: "way" }, radio, el("code", {}, w.command), el("small", {}, `${w.source} · ${where}`)));
    }
  }
  ways.replaceChildren(...rows);
  note.textContent = looked;
  note.hidden = false;
  useWay(found.ways[0]);
}

function hideDiscovery() {
  discoverRun++;
  portRun++;
  $("#discover").hidden = true;
  $("#port-box").hidden = true;
  autoFilled = { name: "", command: "", url: "" };
  autoEnv = "";
}

// A URL typed by hand gets the same port check, as a note.
form.url.addEventListener("change", async () => {
  const m = form.url.value.match(/^(?:https?:\/\/)?(?:localhost|127\.0\.0\.1|\[::1\]|0\.0\.0\.0):(\d+)/i);
  const box = $("#port-box");
  if (!m) return;
  portRun++;
  const port = Number(m[1]);
  let c;
  try {
    c = await invoke("check_port", { port, near: port, id: editingId || "" });
  } catch (_) {
    return;
  }
  $("#port-choices").replaceChildren();
  box.hidden = c.free;
  box.className = "warn";
  const others = c.suggestions.length ? ` Free ports nearby: ${c.suggestions.slice(0, 3).join(", ")}.` : "";
  $("#port-msg").textContent = `Port ${port} is ${c.app ? `already used by ${c.app}` : "in use by another program right now"}.${others}`;
});

// ---------- icon ----------

let formIcon = "";
// "found" in the project, "picked" or "removed" by hand, or "" when there's none yet. Saved with the
// app: only a found icon may be replaced by another, and a removed one isn't looked for again.
let iconChoice = "";
let iconRun = 0;
const iconIsOpen = () => iconChoice === "" || iconChoice === "found";

function setIcon(src, from) {
  formIcon = src || "";
  const box = $("#icon-preview");
  box.replaceChildren(formIcon ? el("img", { src: formIcon, alt: "" }) : (form.name.value.trim()[0] || "?").toUpperCase());
  box.classList.toggle("letter", !formIcon);
  $("#icon-clear").hidden = !formIcon;
  $("#icon-find").hidden = !!formIcon;
  $("#icon-from").textContent = from || "";
}

// Any picture becomes a 64px PNG, so the registry stays small. A found one also has to show up on
// the white badge: a blank picture, or a white one made for dark pages, comes back empty.
function shrink(src, mustShow) {
  return new Promise((done) => {
    const img = new Image();
    img.onload = () => {
      const c = document.createElement("canvas");
      c.width = c.height = 64;
      const w = img.naturalWidth || 64, h = img.naturalHeight || 64;
      const k = Math.min(64 / w, 64 / h);
      const g = c.getContext("2d");
      g.imageSmoothingQuality = "high";
      g.drawImage(img, (64 - w * k) / 2, (64 - h * k) / 2, w * k, h * k);
      try {
        done(mustShow && !showsOnWhite(g) ? "" : c.toDataURL("image/png"));
      } catch (_) {
        done("");
      }
    };
    img.onerror = () => done("");
    img.src = src;
  });
}

function showsOnWhite(g) {
  const px = g.getImageData(0, 0, 64, 64).data;
  let seen = 0;
  for (let i = 0; i < px.length; i += 4) {
    const darkest = 255 - Math.min(px[i], px[i + 1], px[i + 2]);
    if ((darkest * px[i + 3]) / 255 > 30) seen++;
  }
  return seen > 40;
}

// Put what was found in the form, unless a picture was picked or removed by hand meanwhile.
async function suggestIcon(found) {
  if (!iconIsOpen()) return;
  const run = ++iconRun;
  const icon = found.icon ? await shrink(found.icon, true) : "";
  if (run !== iconRun) return;
  iconChoice = icon ? "found" : "";
  setIcon(icon, icon ? `From ${found.icon_from}. Choose another any time.` : "No icon found in this project.");
}

async function findIcon() {
  const dir = form.dir.value.trim();
  if (!dir) {
    $("#icon-from").textContent = "Pick the app's folder first.";
    return;
  }
  const run = ++iconRun;
  $("#icon-from").textContent = "Looking for an icon…";
  let found = {};
  try {
    found = await invoke("find_icon", { dir, command: form.command.value });
  } catch (_) {}
  if (run === iconRun) suggestIcon(found);
}

// Apps without an icon get their project's own, in the background: once per app and folder each
// time localhostel runs, and only after the window has settled.
const iconLooks = new Map();
let canLookForIcons = false;
let lookingForIcons = false;
setTimeout(() => {
  canLookForIcons = true;
  lookForIcons();
}, 1500);

async function lookForIcons() {
  if (!canLookForIcons || lookingForIcons) return;
  const due = apps.filter((a) => !a.icon && a.icon_choice !== "removed" && iconLooks.get(a.id) !== a.dir);
  if (!due.length) return;
  lookingForIcons = true;
  let changed = false;
  for (const a of due) {
    iconLooks.set(a.id, a.dir);
    try {
      const found = await invoke("find_icon", { dir: a.dir, command: a.command });
      const icon = found.icon ? await shrink(found.icon, true) : "";
      if (!icon) continue;
      await invoke("set_found_icon", { id: a.id, dir: a.dir, icon });
      changed = true;
    } catch (_) {} // the app keeps its letter
  }
  lookingForIcons = false;
  if (changed) refresh();
}

$("#icon-find").addEventListener("click", () => {
  if (iconChoice === "removed") iconChoice = "";
  findIcon();
});

$("#icon-pick").addEventListener("click", () => $("#icon-file").click());
$("#icon-file").addEventListener("change", () => {
  const file = $("#icon-file").files[0];
  $("#icon-file").value = "";
  if (!file) return;
  const reader = new FileReader();
  reader.onload = async () => {
    const icon = await shrink(reader.result);
    if (!icon) return showFormError("That file couldn't be read as a picture.");
    iconRun++;
    iconChoice = "picked";
    setIcon(icon, "");
  };
  reader.readAsDataURL(file);
});
$("#icon-clear").addEventListener("click", () => {
  iconRun++;
  iconChoice = "removed";
  setIcon("", "");
});
form.name.addEventListener("input", () => {
  if (!formIcon) setIcon("", $("#icon-from").textContent);
});

$("#browse").addEventListener("click", () => {
  $("#editor-error").hidden = true;
  showDiscovery(() => invoke("pick_folder"));
});

form.dir.addEventListener("change", () => {
  if (!form.dir.value.trim()) return;
  showDiscovery(() => invoke("detect_folder", { dir: form.dir.value }));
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
    icon: formIcon,
    icon_choice: iconChoice,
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
const paintHeader = () => Chrome.paintSky($("#sky"), $(".wordmark"));
// The band plays in once the wordmark is there to measure; a resize just repaints it still.
const intro = () => Chrome.playIntro($("#sky"), $(".wordmark"), $("#glint"));
if ($(".wordmark").complete) intro();
else $(".wordmark").addEventListener("load", intro, { once: true });
let resizeFrame = 0;
addEventListener("resize", () => {
  cancelAnimationFrame(resizeFrame);
  resizeFrame = requestAnimationFrame(paintHeader);
});

// Port checks happen in the background; this arrives as soon as one changes.
window.__TAURI__.event.listen("apps-changed", refresh);
setInterval(refresh, 1500);
setInterval(refreshLogs, 1000);
