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

// Solid shapes with one narrow cut, drawn on a 16-cell grid: sharpest at 16px. Add and close are in index.html.
const ICONS = {
  start: '<path fill-rule="evenodd" d="M3.75 4.732A2 2 0 0 1 6.758 3.005L15.788 8.272A2 2 0 0 1 15.788 11.728L6.758 16.995A2 2 0 0 1 3.75 15.268Z" fill="currentColor"/>',
  stop: '<path fill-rule="evenodd" d="M6.25 2.5H13.75A3.75 3.75 0 0 1 17.5 6.25V13.75A3.75 3.75 0 0 1 13.75 17.5H6.25A3.75 3.75 0 0 1 2.5 13.75V6.25A3.75 3.75 0 0 1 6.25 2.5Z" fill="currentColor"/>',
  open: '<path fill-rule="evenodd" d="M5 3.125H7.5V9.375A3.125 3.125 0 0 0 10.625 12.5H16.875V15A3.75 3.75 0 0 1 13.125 18.75H5A3.75 3.75 0 0 1 1.25 15V6.875A3.75 3.75 0 0 1 5 3.125ZM11.92 3.17A1.125 1.125 0 0 1 12.716 1.25L17.25 1.25A1.5 1.5 0 0 1 18.75 2.75L18.75 7.284A1.125 1.125 0 0 1 16.83 8.08L15.75 7L12.795 9.955A1.125 1.125 0 0 1 11.205 9.955L10.045 8.795A1.125 1.125 0 0 1 10.045 7.205L13 4.25Z" fill="currentColor"/>',
  logs: '<path fill-rule="evenodd" d="M5.625 1.25H11.25V5.625A3.125 3.125 0 0 0 14.375 8.75H17.5V15A3.75 3.75 0 0 1 13.75 18.75H6.25A3.75 3.75 0 0 1 2.5 15V4.375A3.125 3.125 0 0 1 5.625 1.25ZM13.125 1.5L17.25 5.75A.75 .75 0 0 1 16.75 6.875H14.375A1.25 1.25 0 0 1 13.125 5.625ZM6.5 11.563A.938 .938 0 0 1 6.5 9.688L10 9.688A.938 .938 0 0 1 10 11.563ZM6.5 15.688A.938 .938 0 0 1 6.5 13.813L13.5 13.813A.938 .938 0 0 1 13.5 15.688Z" fill="currentColor"/>',
  edit: '<path fill-rule="evenodd" d="M13.265 3.89A.375 .375 0 0 1 13.265 3.36L13.976 2.649A1.625 1.625 0 0 1 16.274 2.649L17.351 3.726A1.625 1.625 0 0 1 17.351 6.024L16.64 6.735A.375 .375 0 0 1 16.11 6.735ZM11.36 5.265A.375 .375 0 0 1 11.89 5.265L14.735 8.11A.375 .375 0 0 1 14.735 8.64L6.606 16.769A.625 .625 0 0 1 6.357 16.921L3.6 17.817A1.125 1.125 0 0 1 2.183 16.4L3.079 13.643A.625 .625 0 0 1 3.231 13.394ZM12 18.5A1.25 1.25 0 0 1 12 16L17.5 16A1.25 1.25 0 0 1 17.5 18.5Z" fill="currentColor"/>',
  folder: '<path fill-rule="evenodd" d="M4.375 2.5H7.75A2.5 2.5 0 0 1 9.625 3.375L11 5H15.625A3.125 3.125 0 0 1 18.75 8.125H1.25V5.625A3.125 3.125 0 0 1 4.375 2.5ZM1.25 10H18.75V14.375A3.125 3.125 0 0 1 15.625 17.5H4.375A3.125 3.125 0 0 1 1.25 14.375Z" fill="currentColor"/>',
  search: '<path fill-rule="evenodd" d="M8.125 1.25A6.875 6.875 0 0 1 13.75 12.08L18.2 16.53A1.18 1.18 0 0 1 16.53 18.2L12.08 13.75A6.875 6.875 0 1 1 8.125 1.25ZM8.125 4.375A3.75 3.75 0 1 0 8.125 11.875A3.75 3.75 0 0 0 8.125 4.375Z" fill="currentColor"/>',
  copy: '<path fill-rule="evenodd" d="M4.375 1.25H10.625A3.125 3.125 0 0 1 13.75 4.375V5H8.125A3.125 3.125 0 0 0 5 8.125V13.75H4.375A3.125 3.125 0 0 1 1.25 10.625V4.375A3.125 3.125 0 0 1 4.375 1.25ZM9.375 6.25H15.625A3.125 3.125 0 0 1 18.75 9.375V15.625A3.125 3.125 0 0 1 15.625 18.75H9.375A3.125 3.125 0 0 1 6.25 15.625V9.375A3.125 3.125 0 0 1 9.375 6.25Z" fill="currentColor"/>',
  clear: '<path fill-rule="evenodd" d="M14.58 2.65A8.75 8.75 0 0 0 2.65 14.58ZM17.35 5.42A8.75 8.75 0 0 1 5.42 17.35Z" fill="currentColor"/>',
  done: '<path d="M3.5 10.5L8 15L16.5 5.5" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>',
  remove: '<path fill-rule="evenodd" d="M6.875 3.125A1.875 1.875 0 0 1 8.75 1.25H11.25A1.875 1.875 0 0 1 13.125 3.125H17.188A1.563 1.563 0 0 1 17.188 6.25H2.813A1.563 1.563 0 0 1 2.813 3.125ZM3.5 8.125H16.5L15.625 15.875A3.25 3.25 0 0 1 12.375 18.75H7.625A3.25 3.25 0 0 1 4.375 15.875ZM7.125 11.25A.875 .875 0 0 1 8.875 11.25L8.875 15A.875 .875 0 0 1 7.125 15ZM11.125 11.25A.875 .875 0 0 1 12.875 11.25L12.875 15A.875 .875 0 0 1 11.125 15Z" fill="currentColor"/>',
};

// Kinds of git branch that are easy to tell apart, with the names people give them. A name counts
// when it's the whole branch or its first word: fix, fix/spinner, fix-spinner.
const BRANCH_KINDS = {
  feat: "feat feature features",
  fix: "fix fixes bug bugfix hotfix",
  test: "test tests testing",
  experiment: "experiment experimental exp spike wip try",
  dev: "dev develop development staging",
  release: "release releases rc",
  docs: "doc docs",
  tidy: "chore refactor cleanup polish perf optimize optimization style ci build deps",
};
// Each is a solid shape, then the parts cut out of it. Main has none, so a whole tile means main.
const BRANCH_ICONS = {
  feat: [
    '<path d="M10 .6C11.7 5.8 14.2 8.3 19.4 10C14.2 11.7 11.7 14.2 10 19.4C8.3 14.2 5.8 11.7 .6 10C5.8 8.3 8.3 5.8 10 .6Z"/>',
  ],
  fix: [
    '<path d="M13.9 .8A5.9 5.9 0 0 0 7 8.5L1.5 14A3.2 3.2 0 0 0 6 18.5L11.5 13A5.9 5.9 0 0 0 19.2 6.1L15.6 9.7L11.6 8.4L10.3 4.4Z"/>',
  ],
  test: [
    '<g transform="rotate(28 10 10)"><rect x="4.6" y=".4" width="10.8" height="3.6" rx="1.5"/><path d="M6 3H14V15.6A4 4 0 0 1 6 15.6Z"/></g>',
    '<g transform="rotate(28 10 10)"><rect x="7.7" y="5" width="4.6" height="3.6" rx=".6"/></g>',
  ],
  experiment: [
    '<path d="M6.8 1H13.2A1.4 1.4 0 0 1 13.2 3.8H12.8V7.6L18.3 15.6A2.3 2.3 0 0 1 16.4 19.2H3.6A2.3 2.3 0 0 1 1.7 15.6L7.2 7.6V3.8H6.8A1.4 1.4 0 0 1 6.8 1Z"/>',
    '<path d="M4.6 12.3H15.4L14.5 10.9H5.5Z"/>',
  ],
  dev: [
    '<rect x=".8" y="2.2" width="18.4" height="15.6" rx="3.8"/>',
    '<path d="M4.6 6.6L8 10L4.6 13.4" fill="none" stroke="var(--row)" stroke-width="2"/><rect x="10" y="12.3" width="5.4" height="2"/>',
  ],
  release: [
    '<path d="M10 .4C13.8 3 15.2 6.6 15.2 10.4L18.4 13.6V18.2L13.4 16.4H6.6L1.6 18.2V13.6L4.8 10.4C4.8 6.6 6.2 3 10 .4ZM8 17.4H12L10 20Z"/>',
    '<circle cx="10" cy="8.2" r="2.1"/>',
  ],
  docs: [
    '<path d="M5 .9H12L17.2 6.1V16.6A2.6 2.6 0 0 1 14.6 19.2H5.4A2.6 2.6 0 0 1 2.8 16.6V3.1A2.2 2.2 0 0 1 5 .9Z"/>',
    '<rect x="6" y="8.6" width="8" height="1.7"/><rect x="6" y="12.8" width="8" height="1.7"/>',
  ],
  tidy: [
    '<g transform="rotate(40 10 10)"><rect x="8.4" y="-1.4" width="3.2" height="10" rx="1.6"/><path d="M7 7.6H13A2 2 0 0 1 15 9.6V11H5V9.6A2 2 0 0 1 7 7.6ZM5 11H15L16.6 20H3.4Z"/></g>',
    '<g transform="rotate(40 10 10)"><rect x="4.4" y="11.2" width="11.2" height="1.4"/></g>',
  ],
  other: [
    '<circle cx="5.2" cy="4.2" r="3.4"/><circle cx="5.2" cy="15.8" r="3.4"/><circle cx="15" cy="5.6" r="3.4"/><path d="M3.7 5H6.7V10.2C7.6 9.7 8.6 9.5 10 9.5C12.4 9.5 13.5 8.6 13.5 6H16.5C16.5 10.4 14 12.5 10.2 12.5C7.8 12.5 6.7 13.2 6.7 15H3.7Z"/>',
  ],
};

function branchKind(branch) {
  const name = branch.toLowerCase();
  if (["main", "master", "trunk"].includes(name)) return "main";
  const first = name.split(/[/_-]/)[0];
  return Object.keys(BRANCH_KINDS).find((kind) => BRANCH_KINDS[kind].split(" ").includes(first)) || "other";
}

// Sits on the corner of the app's tile. The shape is drawn twice: first fatter and in the row's own
// colour, which takes a bite out of the tile, then in ink.
function branchIcon(kind) {
  const [shape, cuts = ""] = BRANCH_ICONS[kind];
  const t = document.createElement("template");
  t.innerHTML = `<svg class="branch-icon" viewBox="-3.2 -3.2 26.4 26.4" aria-hidden="true"><g class="bite">${shape}</g><g>${shape}</g><g class="cuts">${cuts}</g></svg>`;
  return t.content.firstChild;
}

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
  if (a.outside?.yours) return { cls: "ready", room: "on", text: `Running, started by ${a.outside.by}` };
  if (a.outside) return { cls: "warn", room: "off", text: `Port used by ${a.outside.program}` };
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

  const running = apps.filter((a) => a.running || a.outside?.yours).length;
  $("#summary").textContent = apps.length
    ? `${apps.length} app${apps.length === 1 ? "" : "s"}, ${running} running`
    : "Your local web apps";
  $("#empty").hidden = apps.length > 0;

  const list = $("#app-list");
  list.replaceChildren(
    ...apps.map((a) => {
      const st = stateOf(a);
      const isBusy = busy.has(a.id);
      const letter = el("canvas", { class: "room", title: st.text });
      Chrome.paintRoom(letter, a.name, st.room);
      const mainBtn = a.running || a.outside?.yours
        ? el("button", { class: "stop main-btn", disabled: isBusy, onclick: () => (a.running ? stop(a.id) : stopOutside(a)) }, icon("stop"), "Stop")
        : el("button", { class: "primary main-btn", disabled: isBusy, onclick: () => start(a.id) }, icon("start"), "Start");
      // The lit or dark letter stands in for an app without an icon.
      const tile = a.icon
        ? el("img", { class: `room app-icon ${st.room}`, src: a.icon, alt: "", title: st.text, onerror: (e) => e.target.replaceWith(letter) })
        : letter;
      const kind = a.branch ? branchKind(a.branch) : "main";
      const link = a.url
        ? el("a", { class: "url", href: a.url, title: `Open ${a.url}`, onclick: (e) => { e.preventDefault(); call("open_in_browser", { id: a.id }); } }, a.url.replace(/^https?:\/\//, ""))
        : "no URL";
      return el(
        "li",
        { class: "app" + (selectedLogId === a.id ? " selected" : "") },
        el("div", { class: "tile" }, tile, kind !== "main" && branchIcon(kind)),
        el(
          "div",
          { class: "info" },
          el("div", { class: "name" }, a.name, el("span", { class: "state " + st.cls }, st.text),
            // The open logs already show why.
            a.failed && selectedLogId !== a.id && el("span", { class: "failed", role: "img", "aria-label": "Stopped with an error", title: "It stopped by itself with an error. Open its logs to see why." })),
          el("div", { class: "meta" }, el("code", {}, a.command), "  ·  ", link),
          el(
            "div",
            { class: "meta dir" },
            a.branch && el("span", { class: "branch", title: `On git branch ${a.branch}` }, a.branch),
            el("span", { class: "path", title: a.dir }, a.dir)
          )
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

// Something else started it and may still need it, so ask first.
async function stopOutside(a) {
  const { by, token } = a.outside;
  const who = by[0].toUpperCase() + by.slice(1);
  if (!confirm(`${who} started ${a.name}, not localhostel, and may still be using it. Stop it anyway?`)) return;
  busy.add(a.id);
  render();
  try {
    await call("stop_outside", { id: a.id, token });
  } catch (_) {
  } finally {
    busy.delete(a.id);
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

const logPanel = $("#log-panel"), logBody = $("#log-body"), logFollow = $("#log-follow");
for (const [id, name] of [["#log-search-btn", "search"], ["#log-copy", "copy"], ["#log-clear", "clear"]]) $(id).append(icon(name));

let logShown = null; // the app whose lines are in the panel
let logNext = 0; // how many lines it had printed by then: only later ones are asked for
const MAX_WHILE_READING = 6000;

function showLogs(id) {
  selectedLogId = id;
  const a = apps.find((x) => x.id === id);
  if (a) a.failed = false;
  $("#log-title").textContent = `Logs: ${a ? a.name : ""}`;
  logPanel.hidden = false;
  setFollow(true);
  lastRender = "";
  render();
  refreshLogs();
}

function hideLogs() {
  closeSearch();
  selectedLogId = null;
  logPanel.hidden = true;
  lastRender = "";
  render();
}

async function refreshLogs() {
  const id = selectedLogId;
  if (!id) return;
  // Nothing goes from under someone who scrolled up or is selecting. A very chatty app has to wait
  // for them once the panel is full.
  const reading = () => logShown === id && (!logFollow.checked || !!logSelection());
  if (reading() && logBody.childElementCount >= MAX_WHILE_READING) return;
  const have = () => (logShown === id ? logNext : 0);
  const after = have();
  let page;
  try {
    page = await invoke("app_logs", { id, after });
  } catch (_) {
    return;
  }
  // Another app was opened, or another answer or a clear came first.
  if (id !== selectedLogId || after !== have()) return;
  const a = apps.find((x) => x.id === id);
  if (logShown !== id) logBody.replaceChildren();
  logShown = id;
  logNext = page.next;
  logBody.dataset.none = a?.outside?.yours
    ? `No output here, because ${a.outside.by} started this app. Look for it there.`
    : a?.running
      ? "No new output yet."
      : "No output yet. Press Start to run the app.";
  const pattern = linkPattern(a?.dir || "");
  logBody.append(...page.lines.map((line) => logLine(line, pattern)));
  const extra = reading() ? 0 : logBody.childElementCount - page.kept;
  for (let i = 0; i < extra; i++) logBody.firstElementChild.remove();
  if (logFollow.checked) toLogEnd();
  if (page.lines.length || extra > 0) search();
}

function clearShownLogs(next) {
  logBody.replaceChildren();
  logNext = next;
  setFollow(true);
  search();
}

// One line of output. Everything goes in as text, never as HTML.
function logLine(line, pattern) {
  if (line.at) return el("div", { class: "run" }, clock(line.at));
  const row = el("div", { class: [line.note && "note", line.level].filter(Boolean).join(" ") || null });
  if (!line.spans.length) row.append(el("br")); // a blank line stays one when it's copied
  const links = line.note ? [] : findLinks(line.spans.map((s) => s.t).join(""), pattern);
  // A link can run over several colors, like Vite's bold port, so go piece by piece.
  let pos = 0, link = links.shift(), a = null;
  for (const { t, c, b } of line.spans) {
    for (let i = 0; i < t.length; ) {
      const inside = link && pos >= link.start;
      const n = Math.min(t.length - i, link ? (inside ? link.end : link.start) - pos : Infinity);
      const text = t.slice(i, i + n);
      const piece = c || b ? el("span", { class: `${c ? `c${c}` : ""}${b ? " b" : ""}` }, text) : text;
      if (inside) (a ??= linkTo(link)).append(piece);
      else row.append(piece);
      i += n;
      pos += n;
      if (inside && pos === link.end) {
        row.append(a);
        a = null;
        link = links.shift();
      }
    }
  }
  return row;
}

function clock(ms) {
  const at = new Date(ms);
  const time = at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  return at.toDateString() === new Date().toDateString() ? time : `${at.toLocaleDateString()} ${time}`;
}

// ---------- links in the logs ----------

const plain = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

// Web links, then file paths: in quotes, starting at a drive, or with a folder and an extension
// (src/app.js). The app's own folder is spelled out because it may have spaces in it.
let patternFor = null, pattern = null;
function linkPattern(dir) {
  if (dir === patternFor) return pattern;
  patternFor = dir;
  const own = dir.split(/[\\/]+/).filter(Boolean).map(plain).join("[\\\\/]");
  const part = "[^\\s:\"'`<>|?*(),;]+";
  const name = "[\\p{L}\\p{N}_@.\\-\\[\\]]+";
  pattern = new RegExp(
    [
      "https?:\\/\\/[^\\s<>\"'`]+",
      "(?<=\")[a-z]:[\\\\/][^\"<>|?*]+(?=\")",
      `(?:file:\\/\\/\\/|(?<![\\p{L}\\p{N}_]))(?:${own ? `${own}|` : ""}[a-z]:)[\\\\/]${part}`,
      `(?<![\\p{L}\\p{N}_@.\\-\\[\\]\\\\/:])(?:${name}[\\\\/])+${name}\\.[a-z][a-z0-9]{0,7}(?![\\p{L}\\p{N}_\\\\/])`,
    ].join("|"),
    "giu"
  );
  return pattern;
}

function findLinks(text, pattern) {
  if (!/[\\/]/.test(text)) return [];
  return Array.from(text.matchAll(pattern), (m) => {
    let found = m[0];
    // The full stop or bracket after a link isn't part of it, unless the bracket opened inside.
    while (/[.,;:!?)\]}]$/.test(found)) {
      const open = { ")": "(", "]": "[", "}": "{" }[found.at(-1)];
      if (open && found.split(open).length >= found.split(found.at(-1)).length) break;
      found = found.slice(0, -1);
    }
    return { start: m.index, end: m.index + found.length, to: found, web: /^https?:/i.test(found) };
  });
}

function linkTo({ to, web }) {
  const a = el("a", { role: "link", tabindex: 0, title: web ? "Open in the browser" : "Show in its folder" });
  a.follow = () => {
    if (web) return call("open_link", { url: to });
    let path = to;
    if (/^file:/i.test(to)) {
      path = to.slice(8);
      try {
        path = decodeURI(path);
      } catch (_) {}
    }
    return call("show_file", { id: logShown, path });
  };
  return a;
}

logBody.addEventListener("click", (e) => {
  if (!logSelection()) e.target.closest("a")?.follow().catch(() => {});
});
logBody.addEventListener("keydown", (e) => {
  if (e.key === "Enter") e.target.closest("a")?.follow().catch(() => {});
});

// The text selected in the logs, if any.
function logSelection() {
  const s = getSelection();
  return !s.isCollapsed && logBody.contains(s.anchorNode) && logBody.contains(s.focusNode) ? s.toString() : "";
}

// ---------- following ----------

// Follow is on while the end is in view: scrolling up turns it off, coming back turns it on.
function toLogEnd() {
  logBody.scrollTop = logBody.scrollHeight;
}

function setFollow(on) {
  logFollow.checked = on;
  if (on) toLogEnd();
}

logFollow.addEventListener("change", () => setFollow(logFollow.checked));

// A new size moves the text too. That isn't someone scrolling.
let logSize = "";
const logSizeNow = () => `${logBody.clientWidth}x${logBody.clientHeight}`;
new ResizeObserver(() => {
  logSize = logSizeNow();
  if (logFollow.checked) toLogEnd();
}).observe(logBody);

logBody.addEventListener("scroll", () => {
  if (logSize !== logSizeNow()) return;
  logFollow.checked = logBody.scrollHeight - logBody.scrollTop - logBody.clientHeight < 8;
});

// ---------- the panel's height ----------

const logGrip = $("#log-grip");
const LOG_HEIGHT = "log-height";

function setLogHeight(px) {
  if (px) logPanel.style.setProperty("--log-height", `${px}px`);
  else logPanel.style.removeProperty("--log-height");
}

function keepLogHeight() {
  localStorage.setItem(LOG_HEIGHT, logPanel.offsetHeight);
}

setLogHeight(Number(localStorage.getItem(LOG_HEIGHT)));
logGrip.addEventListener("pointerdown", (e) => {
  if (e.button) return;
  e.preventDefault(); // no text selection
  logGrip.setPointerCapture(e.pointerId);
  const from = logPanel.offsetHeight + e.clientY;
  const drag = (m) => setLogHeight(Math.max(1, from - m.clientY));
  logGrip.addEventListener("pointermove", drag);
  logGrip.addEventListener("lostpointercapture", () => {
    logGrip.removeEventListener("pointermove", drag);
    keepLogHeight();
  }, { once: true });
});
logGrip.addEventListener("dblclick", () => {
  localStorage.removeItem(LOG_HEIGHT);
  setLogHeight(0);
});
logGrip.addEventListener("keydown", (e) => {
  const step = { ArrowUp: 24, ArrowDown: -24 }[e.key];
  if (!step) return;
  e.preventDefault();
  setLogHeight(logPanel.offsetHeight + step);
  keepLogHeight();
});

// ---------- find, copy, clear ----------

const MAX_FOUND = 5000;
const logFind = $("#log-find"), logSearch = $("#log-search");
let found = []; // a Range for each match, top to bottom
let foundAt = -1;

// A piece of a line's text as a Range, whatever spans it's split over.
function rangeIn(row, start, end) {
  const range = document.createRange();
  const texts = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
  let pos = 0, started = false;
  for (let node = texts.nextNode(); node; node = texts.nextNode()) {
    const next = pos + node.length;
    if (!started && start < next) {
      range.setStart(node, start - pos);
      started = true;
    }
    if (end <= next) {
      range.setEnd(node, end - pos);
      break;
    }
    pos = next;
  }
  return range;
}

// Mark every match. Painted over the text, so the lines and the selection are left alone.
function search(typed) {
  if (logSearch.hidden) return;
  const was = found[foundAt];
  found = [];
  if (logFind.value) {
    const wanted = new RegExp(plain(logFind.value), "giu");
    // The newest lines count most, so start there in case there are too many.
    for (let row = logBody.lastElementChild; row && found.length < MAX_FOUND; row = row.previousElementSibling) {
      const inRow = Array.from(row.textContent.matchAll(wanted), (m) => rangeIn(row, m.index, m.index + m[0].length));
      found.push(...inRow.reverse());
    }
    found.reverse();
  }
  if (typed || !was) {
    // The first one in view, or the last one there is.
    const top = logBody.getBoundingClientRect().top;
    const first = found.findIndex((r) => r.getBoundingClientRect().top >= top);
    foundAt = first < 0 ? found.length - 1 : first;
  } else {
    const same = found.findIndex((r) => r.startContainer === was.startContainer && r.startOffset === was.startOffset);
    foundAt = same < 0 ? Math.min(foundAt, found.length - 1) : same;
  }
  showFound(typed);
}

function showFound(scroll) {
  const now = found[foundAt];
  CSS.highlights.set("log-find", new Highlight(...found));
  CSS.highlights.set("log-find-now", now ? new Highlight(now) : new Highlight());
  CSS.highlights.get("log-find-now").priority = 1;
  const many = found.length >= MAX_FOUND ? "+" : "";
  $("#log-found").textContent = !logFind.value ? "" : now ? `${foundAt + 1} of ${found.length}${many}` : "None";
  if (!now || !scroll) return;
  const at = now.getBoundingClientRect(), box = logBody.getBoundingClientRect();
  if (at.top < box.top + 8 || at.bottom > box.bottom - 8) logBody.scrollTop += at.top - box.top - box.height / 2;
}

function openSearch() {
  logSearch.hidden = false;
  logFind.focus();
  logFind.select();
  search(true);
}

function closeSearch() {
  if (logSearch.hidden) return;
  if (logSearch.contains(document.activeElement)) logBody.focus({ preventScroll: true });
  logSearch.hidden = true;
  found = [];
  foundAt = -1;
  CSS.highlights.clear();
}

$("#log-search-btn").addEventListener("click", () => (logSearch.hidden ? openSearch() : closeSearch()));
logFind.addEventListener("input", () => search(true));
logFind.addEventListener("keydown", (e) => {
  if (e.key === "Escape") closeSearch();
  if (e.key !== "Enter" || !found.length) return;
  foundAt = (foundAt + (e.shiftKey ? -1 : 1) + found.length) % found.length;
  showFound(true);
});
addEventListener("keydown", (e) => {
  if (!e.ctrlKey || e.shiftKey || e.altKey || e.key.toLowerCase() !== "f" || logPanel.hidden || dialog.open) return;
  e.preventDefault();
  openSearch();
});

let copiedTimer;
$("#log-copy").addEventListener("click", async () => {
  const text = logSelection() || Array.from(logBody.children, (row) => row.textContent).join("\n");
  try {
    await navigator.clipboard.writeText(text);
  } catch (e) {
    return toast(`Couldn't copy: ${e.message}`);
  }
  $("#log-copy").replaceChildren(icon("done"));
  clearTimeout(copiedTimer);
  copiedTimer = setTimeout(() => $("#log-copy").replaceChildren(icon("copy")), 1200);
});

$("#log-clear").addEventListener("click", async () => {
  const id = logShown;
  const next = await call("clear_logs", { id }).catch(() => null);
  if (next !== null && id === logShown) clearShownLogs(next);
});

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

// ---------- right click ----------

// The web view's own menu (Back, Refresh, Print) has no place here. It stays where it's for text:
// in the fields, and on a selection in the logs.
addEventListener("contextmenu", (e) => {
  const field = e.target.closest('textarea, input:not([type="checkbox"], [type="radio"])');
  if (!field && !(logBody.contains(e.target) && logSelection())) e.preventDefault();
});

// ---------- updates ----------

const updateBtn = $("#update-btn");
let newer = null;

async function showUpdate() {
  newer = await invoke("newer_version").catch(() => null);
  updateBtn.hidden = !newer;
  if (newer) updateBtn.title = `localhostel ${newer.version} is out`;
}

updateBtn.addEventListener("click", async () => {
  if (newer.installs) {
    // Not the ones started elsewhere: those keep running.
    const running = apps.filter((a) => a.running).length;
    const stops = running ? ` and stops the ${running === 1 ? "project" : `${running} projects`} it runs` : "";
    if (!confirm(`Install localhostel ${newer.version}? localhostel closes for it${stops}, then opens again.`)) return;
    updateBtn.textContent = "Updating…";
  }
  updateBtn.disabled = true;
  try {
    await call("update");
  } catch (_) {
  } finally {
    updateBtn.disabled = false;
    updateBtn.textContent = "Update";
  }
});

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

matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
  paintHeader();
  lastRender = "";
  render();
});

// Port checks happen in the background; this arrives as soon as one changes.
window.__TAURI__.event.listen("apps-changed", refresh);
window.__TAURI__.event.listen("update-found", showUpdate).then(showUpdate);
setInterval(refresh, 1500);
setInterval(refreshLogs, 1000);
