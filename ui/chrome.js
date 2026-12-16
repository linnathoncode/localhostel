// Draws the two chrome pieces that can't be ready-made images: the header's curve of grain, which
// depends on the window width, and each app's window, which shows its first letter lit or unlit.
// The chrome and the curve come from the undone brand renderer (undone/gradient/brand.js), in greys only.
window.Chrome = (() => {
  const SCALE = 2; // canvas pixels per CSS pixel
  const ROOM = 44; // CSS size of a window tile

  // 8x8 ordered dither, 0..1
  const BAYER = [0,32,8,40,2,34,10,42,48,16,56,24,50,18,58,26,12,44,4,36,14,46,6,38,60,28,52,20,62,30,54,22,3,35,11,43,1,33,9,41,51,19,59,27,49,17,57,25,15,47,7,39,13,45,5,37,63,31,55,23,61,29,53,21];
  const dither = (x, y) => (BAYER[(y & 7) * 8 + (x & 7)] + 0.5) / 64;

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
  const STORE = "localhotel.chrome-letters.v1";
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
    const key = letter + "|" + state;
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

    if (state === "off") {
      x.fillStyle = "#ebe7de";
      tile(0); x.fill();
      x.strokeStyle = "#d4cfc4";
      x.lineWidth = SCALE;
      tile(SCALE / 2); x.stroke();
    } else {
      const night = x.createLinearGradient(0, 0, 0, size);
      night.addColorStop(0, "#2b2e35");
      night.addColorStop(1, "#08080a");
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
    x.drawImage(state === "off" ? flat(glyph, "#aaa498") : glyph, ...at);
    return canvas;
  }

  // ---------- header ----------

  // A band of graphite along a curve on porcelain, thin on the left and fanning out to the right. One
  // grain covers one CSS pixel, so the texture looks the same at every window width.
  function paintSky(canvas) {
    const w = (canvas.width = Math.round(canvas.clientWidth));
    const h = (canvas.height = Math.round(canvas.clientHeight));
    if (!w || !h) return;
    const x = canvas.getContext("2d");
    const img = x.createImageData(w, h);
    const d = img.data;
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
    // darkness across the band, from below the curve to above it
    const BU = [-1.4, -0.75, -0.32, -0.1, 0, 0.14, 0.5, 1.5, 3.2];
    const BA = [0, 0.17, 0.5, 0.84, 1, 0.94, 0.5, 0.19, 0];
    const darkness = (u) => {
      if (u <= BU[0]) return 0;
      for (let i = 1; i < 9; i++) {
        if (u <= BU[i]) return BA[i - 1] + ((BA[i] - BA[i - 1]) * (u - BU[i - 1])) / (BU[i] - BU[i - 1]);
      }
      return 0;
    };
    const center = new Float64Array(w);
    const half = new Float64Array(w);
    for (let i = 0; i < w; i++) {
      const t = 1 - i / w;
      const top = 0.58 - 0.64 * Math.exp(-(t - 0.19) / 0.17);
      const bottom = 0.645 + 0.22 * Math.exp(-(t - 0.07) / 0.05) - 0.05 * Math.exp(-(((t - 0.36) / 0.24) ** 2));
      center[i] = ((top + bottom) / 2 + 0.02) * h;
      half[i] = Math.min(h * 0.5, Math.max(h * 0.01, ((bottom - top) / 2) * h));
    }
    let k = 0;
    for (let y = 0; y < h; y++) {
      for (let i = 0; i < w; i++, k += 4) {
        const v = Math.max(0, darkness(((center[i] - y) / half[i]) * 0.45 + noise() * 0.16) + noise() * 0.03);
        d[k] = 252 - v * 196;
        d[k + 1] = 251 - v * 193;
        d[k + 2] = 249 - v * 184;
        d[k + 3] = 255;
      }
    }
    x.putImageData(img, 0, 0);
  }

  return {
    paintRoom,
    paintSky,
    set onLettersReady(fn) {
      onLettersReady = fn;
    },
  };
})();
