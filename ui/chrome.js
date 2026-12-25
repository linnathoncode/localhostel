// Draws the chrome pieces that can't be ready-made images: the header's band of grain, which depends
// on the window width and plays in once at launch, and each app's window, which shows its first
// letter lit or unlit.
// The chrome and the curve come from the undone brand renderer (undone/gradient/brand.js), in greys only.
window.Chrome = (() => {
  const SCALE = 2; // canvas pixels per CSS pixel
  const ROOM = 44; // CSS size of a window tile

  // 8x8 ordered dither, 0..1
  const BAYER = [0,32,8,40,2,34,10,42,48,16,56,24,50,18,58,26,12,44,4,36,14,46,6,38,60,28,52,20,62,30,54,22,3,35,11,43,1,33,9,41,51,19,59,27,49,17,57,25,15,47,7,39,13,45,5,37,63,31,55,23,61,29,53,21];
  const dither = (x, y) => (BAYER[(y & 7) * 8 + (x & 7)] + 0.5) / 64;

  const darkMode = matchMedia("(prefers-color-scheme: dark)");

  function makeCanvas(w, h) {
    const c = document.createElement("canvas");
    c.width = Math.max(1, Math.round(w));
    c.height = Math.max(1, Math.round(h));
    return c;
  }

  // ---------- chrome letters ----------

  // What the metal reflects, top to bottom: a bright studio sky, a hard dark horizon, a lit floor.
  const REFLECTION = [[0, 30], [0.1, 128], [0.2, 242], [0.36, 255], [0.45, 184], [0.5, 44], [0.535, 15], [0.68, 90], [0.84, 227], [1, 255]];
  // Brighter than undone's own greys, so a small letter stays readable on a black tile.
  const GREYS = [[74, 79, 87], [104, 111, 121], [138, 145, 155], [176, 183, 191], [201, 206, 212], [255, 255, 255]];

  function reflect(t) {
    t = Math.min(1, Math.max(0, t));
    for (let i = 1; i < REFLECTION.length; i++) {
      const [t0, a] = REFLECTION[i - 1];
      const [t1, b] = REFLECTION[i];
      if (t <= t1) return a + ((b - a) * (t - t0)) / (t1 - t0);
    }
    return 255;
  }

  // One letter in Anybody 800 at full width, cropped to its ink.
  function inkOf(letter, px) {
    const c = makeCanvas(px * 3, px * 2.4);
    const x = c.getContext("2d");
    x.font = `normal 800 extra-expanded ${px}px Anybody`;
    if ("fontStretch" in x) x.fontStretch = "extra-expanded";
    x.fillStyle = "#fff";
    x.fillText(letter, px * 0.5, px * 1.6);
    const d = x.getImageData(0, 0, c.width, c.height).data;
    let x0 = c.width, y0 = c.height, x1 = -1, y1 = -1;
    for (let j = 0; j < c.height; j++) {
      for (let i = 0; i < c.width; i++) {
        if (d[(j * c.width + i) * 4 + 3] <= 8) continue;
        x0 = Math.min(x0, i); x1 = Math.max(x1, i);
        y0 = Math.min(y0, j); y1 = Math.max(y1, j);
      }
    }
    if (x1 < 0) return makeCanvas(1, 1);
    const out = makeCanvas(x1 - x0 + 1, y1 - y0 + 1);
    out.getContext("2d").drawImage(c, -x0, -y0);
    return out;
  }

  // Bevel the letter from a blurred height field, light it, then shrink it onto a coarse dithered grid.
  function renderLetter(letter) {
    const OVER = 4;
    let px = 40 * OVER;
    let ink = inkOf(letter, px);
    px *= Math.min(1, (30 * OVER) / ink.height, (32 * OVER) / ink.width);
    ink = inkOf(letter, px);

    const bevel = px * 0.075;
    const pad = Math.ceil(px * 0.2 / OVER) * OVER;
    const W = Math.ceil((ink.width + pad * 2) / OVER) * OVER;
    const H = Math.ceil((ink.height + pad * 2) / OVER) * OVER;
    const sharp = makeCanvas(W, H);
    const sx = sharp.getContext("2d");
    sx.drawImage(ink, pad, pad);
    const soft = makeCanvas(W, H);
    const fx = soft.getContext("2d");
    fx.filter = `blur(${bevel}px)`;
    fx.drawImage(ink, pad, pad);
    const img = sx.getImageData(0, 0, W, H);
    const a = img.data;
    const b = fx.getImageData(0, 0, W, H).data;

    const L = [-0.45, -0.72, 1.53];
    const len = Math.hypot(...L);
    for (let y = 1; y < H - 1; y++) {
      for (let x = 1; x < W - 1; x++) {
        const k = (y * W + x) * 4;
        if (!a[k + 3]) continue;
        const dx = ((b[k + 7] - b[k - 1]) / 255) * bevel * 1.15;
        const dy = ((b[k + W * 4 + 3] - b[k - W * 4 + 3]) / 255) * bevel * 1.15;
        const n = Math.hypot(dx, dy, 1);
        const shine = Math.max(0, (-dx * L[0] - dy * L[1] + L[2]) / n / len) ** 48 * 255;
        a[k] = a[k + 1] = a[k + 2] = Math.min(255, reflect(((y - pad) / ink.height) * 0.82 + 0.06 + (dy / n) * 0.45) + shine);
      }
    }
    sx.putImageData(img, 0, 0);

    const small = makeCanvas(W / OVER, H / OVER);
    const x = small.getContext("2d");
    x.imageSmoothingQuality = "high";
    x.drawImage(sharp, 0, 0, small.width, small.height);
    const out = x.getImageData(0, 0, small.width, small.height);
    const d = out.data;
    for (let j = 0; j < small.height; j++) {
      for (let i = 0; i < small.width; i++) {
        const k = (j * small.width + i) * 4;
        if (d[k + 3] < 115) { d[k + 3] = 0; continue; }
        const level = (d[k] / 255) * 5;
        const step = Math.floor(level);
        [d[k], d[k + 1], d[k + 2]] = GREYS[Math.min(5, step + (level - step > dither(i, j) ? 1 : 0))];
        d[k + 3] = 255;
      }
    }
    x.putImageData(out, 0, 0);
    return small;
  }

  // A letter takes tens of milliseconds to light, so each one is kept between launches.
  // Bump the version when renderLetter changes.
  const STORE = "localhostel.chrome-letters.v1";
  let stored = {};
  try {
    stored = JSON.parse(localStorage.getItem(STORE)) || {};
  } catch (_) {}

  function fromStore(letter) {
    const s = stored[letter];
    if (!s) return null;
    try {
      const bytes = Uint8ClampedArray.from(atob(s.px), (c) => c.charCodeAt(0));
      const c = makeCanvas(s.w, s.h);
      c.getContext("2d").putImageData(new ImageData(bytes, s.w, s.h), 0, 0);
      return c;
    } catch (_) {
      return null;
    }
  }

  function toStore(letter, c) {
    try {
      const bytes = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
      let bin = "";
      for (let i = 0; i < bytes.length; i += 8192) bin += String.fromCharCode(...bytes.subarray(i, i + 8192));
      stored[letter] = { w: c.width, h: c.height, px: btoa(bin) };
      localStorage.setItem(STORE, JSON.stringify(stored));
    } catch (_) {}
  }

  const letters = new Map();
  function chromeLetter(letter) {
    if (!letters.has(letter)) {
      let glyph = fromStore(letter);
      if (!glyph) {
        glyph = renderLetter(letter);
        toStore(letter, glyph);
      }
      letters.set(letter, glyph);
    }
    return letters.get(letter);
  }

  function flat(source, color) {
    const c = makeCanvas(source.width, source.height);
    const x = c.getContext("2d");
    x.drawImage(source, 0, 0);
    x.globalCompositeOperation = "source-in";
    x.fillStyle = color;
    x.fillRect(0, 0, c.width, c.height);
    return c;
  }

  // ---------- windows ----------

  // state: "on" (lit chrome), "starting" (lights coming up) or "off" (pale and flat)
  // Finished tiles, one per letter and state, so a list refresh only copies pixels.
  const tiles = new Map();

  // Letters not lit yet: their tiles show without the letter at first, and once the list is on
  // screen the letters are lit and onLettersReady redraws it, so a new letter never holds up the list.
  const unlit = new Set();
  let onLettersReady = () => {};

  function paintRoom(canvas, name, state) {
    const letter = (name.match(/[\p{L}\p{N}]/u) || ["#"])[0].toLowerCase();
    const key = `${letter}|${state}|${darkMode.matches}`;
    if (!tiles.has(key)) {
      if (!hasLetter(letter)) {
        show(canvas, drawTile(null, state));
        if (!unlit.size) requestAnimationFrame(() => setTimeout(lightUp, 0));
        unlit.add(letter);
        return;
      }
      tiles.set(key, drawTile(letter, state));
    }
    show(canvas, tiles.get(key));
  }

  function show(canvas, tile) {
    canvas.width = canvas.height = tile.width;
    canvas.getContext("2d").drawImage(tile, 0, 0);
  }

  function hasLetter(letter) {
    if (letters.has(letter)) return true;
    const glyph = fromStore(letter);
    if (glyph) letters.set(letter, glyph);
    return !!glyph;
  }

  function lightUp() {
    for (const letter of unlit) chromeLetter(letter);
    unlit.clear();
    onLettersReady();
  }

  function drawTile(letter, state) {
    const size = ROOM * SCALE;
    const canvas = makeCanvas(size, size);
    const x = canvas.getContext("2d");
    const tile = (inset) => { x.beginPath(); x.roundRect(inset, inset, size - inset * 2, size - inset * 2, 11 * SCALE - inset); };

    const dark = darkMode.matches;
    if (state === "off") {
      x.fillStyle = dark ? "#1d1d1d" : "#ebe7de";
      tile(0); x.fill();
      x.strokeStyle = dark ? "#333" : "#d4cfc4";
      x.lineWidth = SCALE;
      tile(SCALE / 2); x.stroke();
    } else {
      const night = x.createLinearGradient(0, 0, 0, size);
      night.addColorStop(0, dark ? "#3c3c3c" : "#2b2e35");
      night.addColorStop(1, dark ? "#1a1a1a" : "#08080a");
      x.fillStyle = night;
      tile(0); x.fill();
      tile(0); x.clip();
    }

    if (letter === null) return canvas;
    const glyph = chromeLetter(letter);
    const w = glyph.width * SCALE;
    const h = glyph.height * SCALE;
    const at = [Math.round((size - w) / 2), Math.round((size - h) / 2), w, h];
    if (state === "on") {
      x.save();
      x.filter = "blur(9px)";
      x.globalAlpha = 0.45;
      x.drawImage(flat(glyph, "#e4eaff"), ...at);
      x.restore();
    }
    x.imageSmoothingEnabled = false;
    if (state === "starting") x.globalAlpha = 0.35;
    x.drawImage(state === "off" ? flat(glyph, dark ? "#666" : "#aaa498") : glyph, ...at);
    return canvas;
  }

  // ---------- header ----------

  // The band of graphite on porcelain is one shape: a thin straight line right under the wordmark,
  // dense at the top like a shadow cast by the letters, which after the last letter sweeps up and
  // widens into the curve that fans out to the right. One grain covers one CSS pixel, so the texture
  // looks the same at every window width. In the dark it's the other way round: silver dust on black.

  // darkness across the band
  const BU = [-1.4, -0.75, -0.32, -0.1, 0, 0.14, 0.5, 1.5, 3.2];
  const BA = [0, 0.17, 0.5, 0.84, 1, 0.94, 0.5, 0.19, 0];
  const darkness = (u) => {
    if (u <= BU[0]) return 0;
    for (let i = 1; i < 9; i++) {
      if (u <= BU[i]) return BA[i - 1] + ((BA[i] - BA[i - 1]) * (u - BU[i - 1])) / (BU[i] - BU[i - 1]);
    }
    return 0;
  };
  const clamp = (v) => Math.min(1, Math.max(0, v));
  const smooth = (v) => ((v = clamp(v)), v * v * (3 - 2 * v));

  // Where the band goes, measured from the wordmark (its PNG has a margin: the letters fill
  // rows 24..138 of 152, and end 22 pixels before its right edge).
  function field(canvas, mark) {
    const w = (canvas.width = Math.round(canvas.clientWidth));
    const h = (canvas.height = Math.round(canvas.clientHeight));
    if (!w || !h) return null;
    const box = canvas.getBoundingClientRect();
    const m = mark && mark.getBoundingClientRect();
    const mh = m && m.height ? m.height : 82;
    const textEnd = m && m.width ? m.right - box.left - (22 / 152) * mh : w * 0.7;
    const lineY = m && m.height ? m.top - box.top + (141.5 / 152) * mh : h * 0.67;
    const lineHalf = (6.2 * mh) / 82;

    let seed = 7; // fixed, so the grain doesn't crawl while resizing
    // (seed * 16807) % 2147483647 in whole-number steps (Schrage's method): the same sequence,
    // several times faster than a floating-point remainder.
    const random = () => {
      const hi = (seed / 127773) | 0;
      seed = 16807 * (seed - hi * 127773) - 2836 * hi;
      if (seed <= 0) seed += 2147483647;
      return seed / 2147483647;
    };
    const noise = () => (random() + random() + random() - 1.5) * 1.15;

    const center = new Float32Array(w), mix = new Float32Array(w), fade = new Float32Array(w);
    const half = new Float32Array(w);
    for (let i = 0; i < w; i++) {
      // the curve: thin on the left, fanning out to the right
      const t = 1 - i / w;
      const top = 0.58 - 0.64 * Math.exp(-(t - 0.19) / 0.17);
      const bottom = 0.645 + 0.22 * Math.exp(-(t - 0.07) / 0.05) - 0.05 * Math.exp(-(((t - 0.36) / 0.24) ** 2));
      const curveC = ((top + bottom) / 2 + 0.02) * h;
      const curveH = Math.min(h * 0.5, Math.max(h * 0.01, ((bottom - top) / 2) * h));
      // under the word it's the straight line; past it, the line blends into the curve
      const k = smooth((i - textEnd + 15) / 170);
      mix[i] = k;
      center[i] = (lineY - 2 * (i / w)) * (1 - k) + curveC * k;
      half[i] = lineHalf * (1 - k) + curveH * k;
      fade[i] = smooth((i - 4) / 26);
    }
    const n = w * h, line = new Float32Array(n), curve = new Float32Array(n);
    const n1 = new Float32Array(n), n2 = new Float32Array(n);
    for (let y = 0, k = 0; y < h; y++) {
      for (let i = 0; i < w; i++, k++) {
        const d = ((y - center[i]) / half[i]) * 0.45;
        line[k] = d > 0 ? d * 1.5 : d; // the shadow trails off downward
        curve[k] = -d;
        n1[k] = noise() * 0.16;
        n2[k] = noise() * 0.03;
      }
    }
    // How dark one grain is. grow < 1 squeezes the band toward its middle line.
    const dark = (k, i, grow) => {
      const g = mix[i];
      const d = g < 1 ? darkness(line[k] / grow + n1[k]) * (1 - g) : 0;
      const c = g > 0 ? darkness(curve[k] / grow + n1[k]) * g : 0;
      return Math.max(0, (d + c + n2[k]) * fade[i]);
    };
    return { w, h, x: canvas.getContext("2d"), dark, textEnd, burstY: center[Math.min(w - 1, Math.max(0, Math.round(textEnd)))], mark, box, mh };
  }

  function put(f, img, at) {
    const d = img.data, dark = darkMode.matches;
    for (let k = 0, p = 0; k < f.w * f.h; k++, p += 4) {
      const v = Math.min(1.15, at(k));
      if (dark) {
        d[p] = d[p + 1] = d[p + 2] = 18 + v * 180;
      } else {
        d[p] = 252 - v * 196;
        d[p + 1] = 251 - v * 193;
        d[p + 2] = 249 - v * 184;
      }
      d[p + 3] = 255;
    }
    f.x.putImageData(img, 0, 0);
  }

  function paintSky(canvas, mark) {
    stopIntro();
    const f = field(canvas, mark);
    if (!f) return;
    put(f, f.x.createImageData(f.w, f.h), (k) => f.dark(k, k % f.w, 1));
  }

  // ---------- intro ----------

  // A slide runs along the word and kicks up dust behind the letters, which falls back in its wake
  // and lies down as the shadow: a thin dense line under them. At the end of the word the band springs
  // open into the curve, overshoots and settles, and a spray of grains flies off and fades. Meanwhile
  // fine bright dust comes down on the letters, and their highlights swell where it lands.
  const SWEEP = 1.15; // seconds for the slide to cross the word
  const SETTLED = SWEEP + 0.3; // all the kicked-up dust is down by then
  const SHONE = SETTLED + 0.45; // and the bright dust, while the spray is still fading
  const LENGTH = 2.7;
  let introFrame = 0;
  let glintCanvas = null;

  function stopIntro() {
    cancelAnimationFrame(introFrame);
    introFrame = 0;
    if (glintCanvas) glintCanvas.getContext("2d").clearRect(0, 0, glintCanvas.width, glintCanvas.height);
  }

  // xorshift: always the same sequence for a seed, and quick enough for a few hundred thousand draws
  function randomFrom(s) {
    return () => {
      s ^= s << 13; s ^= s >>> 17; s ^= s << 5;
      return (s >>> 0) / 4294967296;
    };
  }

  // The dust of the slide. Each grain is let go around the front, is dragged along, thrown up and falls
  // behind. The grains that make up the line land exactly on their own pixels; the loose ones thin out
  // to nothing on the way down.
  function makeWake(f, arrive) {
    const { w, h, textEnd, burstY } = f, end = Math.min(w - 1, Math.floor(textEnd)), n = w * h;
    const scale = f.mh / 82; // a small wordmark gets a lower cloud
    const rnd = randomFrom(229651);
    const bell = () => (rnd() + rnd() + rnd() - 1.5) / 0.5; // -3..3, mostly near 0

    // the line the slide leaves behind, until the band opens
    const line = new Float32Array(n);
    for (let k = 0; k < n; k++) if (k % w <= textEnd) line[k] = f.dark(k, k % w, 0.28);

    // one row per grain: home x and y, size, ink (how dark a loose grain is, or, below 0, how much of
    // its pixel a grain of the line fills), start, life, jitter, drag, rise, spread, roll, phase of the
    // roll, and the points where x and y round to the next pixel
    const COLS = 14, rows = [];
    const add = (x, y, size, ink) => {
      const big = size > 1;
      const jitter = bell() * 17 * scale;
      // carried less far near the end of the word, so the dust gets there on time
      const drag = (10 + rnd() * 85) * scale * (big ? 0.8 : 1) * (0.3 + 0.7 * smooth((end - x) / 170));
      // let go when the front passes the place it is dragged from
      const from = Math.min(end, Math.max(0, Math.round(x - drag + jitter)));
      const start = arrive[from] - 0.05 - rnd() * rnd() * 0.06;
      const life = Math.max(0.05, Math.min((0.45 + rnd() * 0.6) * (big ? 0.8 : 1), SETTLED - rnd() * 0.22 - start));
      const rise = 130 * scale * rnd() * (0.4 + 0.6 * rnd()) * (big ? 0.75 : 1);
      rows.push(x, y, size, ink, start, life, jitter * 0.25, drag, rise, bell() * 4 * scale,
        2.5 * scale * (0.3 + 0.7 * rnd()), rnd() * 1.6, 0.02 + rnd() * 0.96, 0.02 + rnd() * 0.96);
    };
    for (let y = 0; y < h; y++) {
      for (let x = 0; x <= end; x++) {
        const v = line[y * w + x];
        if (v < 0.08) continue; // the paper's own tooth, which fades in with the front
        // a dark pixel is a few paler grains, so the dust is soft in the air and fills in by steps
        const parts = Math.min(6, Math.ceil(v / 0.36));
        for (let i = 0; i < parts; i++) add(x, y, 1, -1 / parts);
      }
    }
    for (let i = Math.round(end * 24); i > 0; i--) {
      const size = rnd() < 0.32 ? (rnd() < 0.25 ? 3 : 2) : 1;
      const x = Math.floor(rnd() * (end + 14));
      add(x, Math.round(burstY + 1 + bell() * 2.2), size, 0.62 * smooth((x - 8) / 60) * (0.35 + 0.65 * rnd()) * (size > 1 ? 0.85 : 1));
    }
    const g = Float32Array.from(rows);

    // Fills landed (how much of the line is down at each pixel, 0..1) and air (the dust still up).
    return (t, landed, air) => {
      air.fill(0);
      for (let x = 0; x < w; x++) {
        const tooth = x > textEnd ? 1 : smooth((t - arrive[x] + 0.12) / 0.34);
        for (let k = x; k < n; k += w) landed[k] = line[k] < 0.08 ? tooth : 0;
      }
      for (let r = 0; r < g.length; r += COLS) {
        const p = (t - g[r + 4]) / g[r + 5];
        if (p <= 0) continue;
        const x = g[r], y = g[r + 1], ink = g[r + 3], home = y * w + x;
        if (p >= 1) {
          if (ink < 0) landed[home] -= ink;
          continue;
        }
        const q = 1 - p, turn = t * 9 - x / 17 + g[r + 11], roll = g[r + 10] * q;
        const dx = g[r + 6] * q - g[r + 7] * q * q + roll * Math.cos(turn);
        // up fast, down slowly
        const dy = g[r + 9] * q * q - g[r + 8] * Math.sqrt(p) * q * (0.4 + 0.6 * q) + roll * (Math.sin(turn) - 0.6) * 0.8;
        const px = x + Math.floor(dx + g[r + 12]), py = y + Math.floor(dy + g[r + 13]);
        if (px < 0 || px >= w || py < 0 || py >= h) continue;
        const at = py * w + px, shown = Math.min(1, p * 5);
        if (ink < 0) {
          air[at] -= line[home] * ink * shown;
          continue;
        }
        const v = ink * shown * q * (0.6 + 0.4 * q), size = g[r + 2];
        for (let b = 0; b < size; b++) {
          for (let a = 0; a < size; a++) {
            if (size === 3 && a !== 1 && b !== 1 && (r / COLS) & 3) continue; // most big flecks lose their corners
            if (px + a < w) air[at + b * w + a] += v;
          }
        }
      }
    };
  }

  function playIntro(canvas, mark, glint) {
    stopIntro();
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return paintSky(canvas, mark);
    const f = field(canvas, mark);
    if (!f) return;
    const { w, h, textEnd, burstY } = f;
    const arrive = new Float32Array(w);
    for (let i = 0; i < w; i++) arrive[i] = SWEEP * Math.pow(clamp(Math.min(i, textEnd) / textEnd), 0.9);
    const img = f.x.createImageData(w, h);
    const sky = new Float32Array(w * h);
    const wake = makeWake(f, arrive), landed = new Float32Array(w * h), air = new Float32Array(w * h);

    // the spray: a fixed set of grains thrown out from the end of the word
    let s = 11;
    const rnd = () => (s = (s * 16807) % 2147483647) / 2147483647;
    const spray = [];
    for (let i = 0; i < 1400; i++) {
      const a = rnd() * Math.PI * 2, speed = (60 + rnd() * 520) * (rnd() < 0.15 ? 1.8 : 1);
      spray.push([Math.cos(a) * speed, Math.sin(a) * speed * 0.55, 0.35 + rnd() * 0.7, 0.3 + rnd() * 0.6]);
    }

    glintCanvas = glint;
    const lit = glint && mark ? letterMask(glint, mark, f) : null;
    const shine = lit && makeShine(glint, mark, f, lit, arrive);

    const start = performance.now();
    const frame = (now) => {
      const t = (now - start) / 1000;
      if (t >= LENGTH) {
        introFrame = 0;
        if (glint) glint.getContext("2d").clearRect(0, 0, glint.width, glint.height);
        put(f, img, (k) => f.dark(k, k % w, 1));
        return;
      }
      const tb = t - SWEEP;
      const dusty = t < SETTLED;
      if (dusty) wake(t, landed, air);
      for (let y = 0, k = 0; y < h; y++) {
        for (let i = 0; i < w; i++, k++) {
          let grow = 0.28, opened = 0, over = 0;
          if (tb > 0) {
            const tw = tb - Math.hypot(i - textEnd, (y - burstY) * 2.5) / 1400;
            if (tw > 0) {
              grow = 0.28 + 0.72 * (1 - Math.exp(-tw * 7) * Math.cos(tw * 13));
              opened = clamp(tw / 0.05);
              over = smooth(tw / 0.16); // the opening band takes over from the dust
            }
          }
          const on = i <= textEnd ? 1 : opened;
          let v = on > 0 ? f.dark(k, i, Math.max(0.05, grow)) * on : 0;
          if (dusty) v = v * Math.max(over, Math.min(1, landed[k])) + air[k] * (1 - over);
          sky[k] = v;
        }
      }
      if (tb > 0) {
        const reach = (1 - Math.exp(-tb * 4)) / 4 * 1.2;
        for (const [vx, vy, life, shade] of spray) {
          const q = tb / life;
          if (q >= 1) continue;
          const px = Math.round(textEnd + vx * reach), py = Math.round(burstY + vy * reach);
          if (px < 0 || py < 0 || px >= w || py >= h) continue;
          const k = py * w + px;
          sky[k] = Math.max(sky[k], shade * (1 - q));
        }
      }
      put(f, img, (k) => sky[k]);
      if (lit) drawGlint(glint, lit, f, t);
      if (lit && t < SHONE) shine(t);
      introFrame = requestAnimationFrame(frame);
    };
    introFrame = requestAnimationFrame(frame);
  }

  // The solid part of the letters, at the glint canvas's resolution, so the light stays on the metal.
  function letterMask(glint, mark, f) {
    const dpr = devicePixelRatio || 1;
    glint.width = Math.round(f.w * dpr);
    glint.height = Math.round(f.h * dpr);
    const r = mark.getBoundingClientRect();
    if (!r.width || !mark.complete) return null;
    const c = makeCanvas(glint.width, glint.height);
    const x = c.getContext("2d");
    x.drawImage(mark, (r.left - f.box.left) * dpr, (r.top - f.box.top) * dpr, r.width * dpr, r.height * dpr);
    try {
      const id = x.getImageData(0, 0, c.width, c.height);
      for (let j = 3; j < id.data.length; j += 4) id.data[j] = id.data[j] > 250 ? 255 : 0;
      x.putImageData(id, 0, 0);
    } catch (_) {
      return null;
    }
    return { c, dpr };
  }

  // A wide, faint sheen that drifts along with the dust and fades out at the end of the word.
  function drawGlint(glint, lit, f, t) {
    const x = glint.getContext("2d");
    x.clearRect(0, 0, glint.width, glint.height);
    const strength = 0.17 * smooth(t / 0.25) * (1 - smooth((t - SWEEP + 0.1) / 0.4));
    if (strength <= 0) return;
    const { c, dpr } = lit;
    const s = (f.mh / 82) * dpr;
    const hx = f.textEnd * Math.pow(t / SWEEP, 1 / 0.9) * dpr - 40 * s;
    x.globalCompositeOperation = "source-over";
    x.drawImage(c, 0, 0);
    x.globalCompositeOperation = "source-in";
    const g = x.createLinearGradient(hx - 190 * s, 0, hx + 190 * s, 0);
    for (let i = 0; i <= 10; i++) g.addColorStop(i / 10, `rgb(255 255 255 / ${strength * Math.sin((Math.PI * i) / 10) ** 2})`);
    x.fillStyle = g;
    x.fillRect(0, 0, glint.width, glint.height);
    x.globalCompositeOperation = "source-over";
  }

  // Where bright dust can land: dark metal two to four pixels from a highlight. The glint canvas can only
  // lighten, and white on white metal doesn't show. One place is x, y, how much dark metal is around it,
  // and the direction of the highlight.
  function shinyParts(mark, f) {
    const r = mark.getBoundingClientRect();
    const w = Math.round(r.width), h = Math.round(r.height), n = w * h;
    const x = makeCanvas(w, h).getContext("2d");
    x.imageSmoothingQuality = "high";
    x.drawImage(mark, 0, 0, w, h);
    const d = x.getImageData(0, 0, w, h).data;
    const raw = new Float32Array(n), light = new Float32Array(n).fill(-1); // -1: not solid metal
    for (let k = 0, p = 0; k < n; k++, p += 4) raw[k] = d[p + 3] > 250 ? d[p] * 0.3 + d[p + 1] * 0.59 + d[p + 2] * 0.11 : -1;
    // averaged over 3x3, so the dither in the metal doesn't count as a highlight
    for (let j = 1; j < h - 1; j++) {
      for (let i = 1; i < w - 1; i++) {
        let sum = 0, solid = true;
        for (let b = -1; b < 2; b++) {
          for (let a = -1; a < 2; a++) {
            const v = raw[(j + b) * w + i + a];
            if (v < 0) solid = false;
            sum += v;
          }
        }
        if (solid) light[j * w + i] = sum / 9;
      }
    }
    const left = Math.round(r.left - f.box.left), top = Math.round(r.top - f.box.top);
    const sides = [[1, 0], [0, 1], [-1, 0], [0, -1]], places = [];
    for (let j = 9; j < h - 9; j++) {
      for (let i = 9; i < w - 9; i++) {
        const at = (a, b) => light[(j + b) * w + i + a], v = at(0, 0);
        if (v < 0 || v > 85) continue;
        const to = sides.find(([a, b]) => at(a * 2, b * 2) > 170 || at(a * 3, b * 3) > 185 || at(a * 4, b * 4) > 200);
        if (!to) continue;
        let dark = 0;
        for (const [a, b] of sides) {
          for (let s = 1; s < 9; s++) {
            const q = at(a * s, b * s);
            if (q >= 0 && q < 100) dark++;
          }
        }
        places.push([i + left, j + top, dark, ...to]);
      }
    }
    return places;
  }

  // Bright dust that drifts over the dark metal onto the highlights once the slide has passed; where a
  // grain lands, the shine swells a little and sinks back.
  function makeShine(glint, mark, f, { c, dpr }, arrive) {
    const x = glint.getContext("2d"), scale = f.mh / 82, rnd = randomFrom(166299);

    // a soft round glow in whole pixels, like the grain around it
    const R = Math.round(11 * scale), glow = makeCanvas(R * 2 + 1, R * 2 + 1), gx = glow.getContext("2d");
    for (let j = -R; j <= R; j++) {
      for (let i = -R; i <= R; i++) {
        gx.fillStyle = `rgb(240 243 255 / ${smooth(1 - Math.hypot(i, j) / (R + 0.5)) ** 1.3})`;
        gx.fillRect(i + R, j + R, 1, 1);
      }
    }

    // one grain per slice of the word, not too close to another, with some dark metal around it
    const places = shinyParts(mark, f), count = Math.round(70 * scale), taken = [];
    let from = Infinity, to = -Infinity;
    for (const [px] of places) { from = Math.min(from, px); to = Math.max(to, px); }
    for (let i = 0; i < count; i++) {
      const x0 = from + ((to - from) * i) / count, x1 = from + ((to - from) * (i + 1)) / count;
      const free = places.filter((p) => p[0] >= x0 && p[0] <= x1 && taken.every((q) => Math.hypot(p[0] - q[0], p[1] - q[1]) >= 7 * scale));
      if (!free.length) continue;
      const pick = () => free[Math.floor(rnd() * free.length)];
      let best = pick();
      for (let j = 0; j < 3; j++) {
        const p = pick();
        if (p[2] > best[2]) best = p;
      }
      taken.push(best);
    }
    const grains = taken.map(([px, py, , a, b]) => {
      const passed = arrive[px] + 0.14;
      let fall = 0.3 + rnd() * 0.25, fade = 0.35 + rnd() * 0.2;
      const quick = Math.min(1, (SHONE - passed) / (fall + fade)); // the last letters have less time
      fall *= quick;
      fade *= quick;
      return {
        px: px + a * 2, py: py + b * 2, fall, fade,
        start: passed - 0.1 + rnd() * Math.min(0.6, Math.max(0, SHONE - fall - fade - passed)),
        dx: (-a * (5 + rnd() * 9) - 3 - rnd() * 4) * scale,
        dy: (-b * (5 + rnd() * 9) - 2 - rnd() * 6) * scale,
        ink: 0.8 + rnd() * 0.2, swell: 0.45 + rnd() * 0.35,
      };
    });

    return (t) => {
      x.imageSmoothingEnabled = false;
      x.fillStyle = "#fff";
      for (const s of grains) {
        const a = t - s.start;
        if (a <= 0 || a >= s.fall + s.fade) continue;
        if (a < s.fall) {
          const p = a / s.fall, q = (1 - p) ** 1.6;
          x.globalAlpha = s.ink * Math.min(1, p * 4);
          x.fillRect(Math.round(Math.round(s.px + s.dx * q) * dpr), Math.round(Math.round(s.py + s.dy * q) * dpr), Math.ceil(dpr), Math.ceil(dpr));
        } else {
          const p = (a - s.fall) / s.fade;
          x.globalAlpha = s.swell * Math.min(1, p * 6) * (1 - smooth(p));
          x.drawImage(glow, (s.px - R) * dpr, (s.py - R) * dpr, glow.width * dpr, glow.height * dpr);
        }
      }
      x.globalAlpha = 1;
      // only on the metal, so the shadow under the word stays dark
      x.globalCompositeOperation = "destination-in";
      x.drawImage(c, 0, 0);
      x.globalCompositeOperation = "source-over";
    };
  }

  return {
    paintRoom,
    paintSky,
    playIntro,
    set onLettersReady(fn) {
      onLettersReady = fn;
    },
  };
})();
