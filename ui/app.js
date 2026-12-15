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
  if (a.running && (a.listening || !a.url)) return { cls: "ready", text: "Running" };
  if (a.running) return { cls: "starting", text: "Starting…" };
  if (a.listening) return { cls: "warn", text: "Port already in use" };
  return { cls: "", text: "Stopped" };
}

// ---------- list ----------

async function refresh() {
  try {
    apps = await invoke("list_apps");
  } catch (e) {
    return;
  }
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
      const mainBtn = a.running
        ? el("button", { class: "stop main-btn", disabled: isBusy, onclick: () => stop(a.id) }, "Stop")
        : el("button", { class: "primary main-btn", disabled: isBusy, onclick: () => start(a.id) }, "Start");
      return el(
        "li",
        { class: "app" + (selectedLogId === a.id ? " selected" : "") },
        el("span", { class: "dot " + st.cls, title: st.text }),
        el(
          "div",
          { class: "info" },
          el("div", { class: "name" }, a.name, el("span", { class: "state " + st.cls }, st.text)),
          el("div", { class: "meta" }, el("code", {}, a.command), "  ·  ", a.url || "no URL"),
          el("div", { class: "meta", title: a.dir }, a.dir)
        ),
        el(
          "div",
          { class: "buttons" },
          mainBtn,
          el("button", { disabled: !a.url, title: a.url || "Add a URL to open it", onclick: () => call("open_in_browser", { id: a.id }) }, "Open"),
          el("button", { onclick: () => showLogs(a.id) }, "Logs"),
          el("button", { onclick: () => openEditor(a) }, "Edit"),
          el("button", { title: "Open the folder", onclick: () => call("open_folder", { id: a.id }) }, "Folder"),
          el("button", { class: "danger", onclick: () => remove(a) }, "Remove")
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

refresh();
setInterval(refresh, 1500);
setInterval(refreshLogs, 1000);
