// Exodus in a page: the application compiled to WebAssembly (exodus-wasm.js holds its bytes,
// because the page's policy forbids every network request, fetching the .wasm included).
// This file is the browser's side of crates/platform-web: it forwards pointer, wheel, key,
// text, resize and frame events as calls into the module, and draws what the module asks for
// on a Canvas 2D context. It sends nothing anywhere. docs/web.md.

import wasmBase64 from "./exodus-wasm.js";

const canvas = document.getElementById("screen");
const sink = document.getElementById("sink");
const picker = document.getElementById("picker");
const tipBox = document.getElementById("tip");
const noteBox = document.getElementById("note");
const main = canvas.getContext("2d");
const measureCtx = document.createElement("canvas").getContext("2d");

// Flags every call returns (crates/platform-web/src/host.rs).
const FRAME = 1, HANDLED = 2, TEXT = 4, EDITED = 8;
const CURSORS = ["default", "pointer", "grab", "grabbing", "text", "ew-resize", "ns-resize", "crosshair"];

let wasm = null;
let dead = false;
let textMode = false;
let edited = false;
let raf = 0;
let docTitle = "Exodus";

const decoder = new TextDecoder();
const encoder = new TextEncoder();
const mem = () => wasm.memory.buffer;
const str = (ptr, len) => decoder.decode(new Uint8Array(mem(), ptr, len));
const css = (c) => {
  c >>>= 0;
  return `rgba(${c >>> 24},${(c >>> 16) & 255},${(c >>> 8) & 255},${((c & 255) / 255).toFixed(3)})`;
};

// -- fonts: a system stack, no web fonts ---------------------------------------------------------------
const DOC = ['Helvetica, Arial, "Liberation Sans", sans-serif', 'Times, "Times New Roman", "Liberation Serif", serif', 'Menlo, Consolas, "Liberation Mono", monospace', 'Times, "Times New Roman", "Liberation Serif", serif'];
const UI = ['system-ui, -apple-system, "Segoe UI", sans-serif', 'system-ui, -apple-system, "Segoe UI", sans-serif', 'ui-monospace, "SF Mono", Menlo, Consolas, monospace', 'system-ui, -apple-system, "Segoe UI", sans-serif'];
const fontCache = new Map();
function fontOf(face, size) {
  const key = face + ":" + size;
  let f = fontCache.get(key);
  if (!f) {
    const ui = face & 1;
    const family = (ui ? UI : DOC)[(face >> 1) & 3];
    const weight = face & 8 ? (ui ? 600 : 700) : 400;
    f = `${face & 16 ? "italic " : ""}${weight} ${size}px ${family}`;
    if (fontCache.size > 512) fontCache.clear();
    fontCache.set(key, f);
  }
  return f;
}

// -- drawing -------------------------------------------------------------------------------------------------
let ctx = main;
let scale = 1;
let offscreen = null;
let layerStack = [];
const layers = new Map();
const pictures = new Map();

const gfx = {
  target_begin(kind, w, h, sx, sy) {
    scale = sx;
    layerStack = [];
    if (kind === 0) {
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      ctx = main;
      offscreen = null;
    } else {
      offscreen = document.createElement("canvas");
      offscreen.width = w;
      offscreen.height = h;
      ctx = offscreen.getContext("2d", { willReadFrequently: true });
    }
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, w, h);
    ctx.setTransform(sx, 0, 0, sy, 0, 0);
  },
  target_end() {
    ctx = main;
    offscreen = null;
    layerStack = [];
  },
  target_read(ptr, len) {
    if (!offscreen) return 0;
    const data = ctx.getImageData(0, 0, offscreen.width, offscreen.height).data;
    if (data.length !== len) return 0;
    new Uint8Array(mem(), ptr, len).set(data);
    return 1;
  },
  draw_path(ptr, n, fill, stroke, width, flags, dashPtr, nd) {
    const o = new Float64Array(mem(), ptr, n);
    ctx.beginPath();
    for (let i = 0; i < n; ) {
      switch (o[i]) {
        case 0: ctx.moveTo(o[i + 1], o[i + 2]); i += 3; break;
        case 1: ctx.lineTo(o[i + 1], o[i + 2]); i += 3; break;
        case 2: ctx.bezierCurveTo(o[i + 1], o[i + 2], o[i + 3], o[i + 4], o[i + 5], o[i + 6]); i += 7; break;
        default: ctx.closePath(); i += 1;
      }
    }
    if (flags & 1) {
      ctx.fillStyle = css(fill);
      ctx.fill();
    }
    if (flags & 2) {
      ctx.strokeStyle = css(stroke);
      ctx.lineWidth = width;
      ctx.lineCap = ["butt", "round", "square"][(flags >> 2) & 3] || "butt";
      ctx.lineJoin = ["miter", "round", "bevel"][(flags >> 4) & 3] || "miter";
      ctx.setLineDash(nd ? Array.from(new Float64Array(mem(), dashPtr, nd)) : []);
      ctx.stroke();
      if (nd) ctx.setLineDash([]);
    }
  },
  draw_text(atx, aty, rot, x, y, ptr, len, face, size, color, underline) {
    const s = str(ptr, len);
    ctx.save();
    ctx.translate(atx, aty);
    if (rot) ctx.rotate(rot);
    ctx.font = fontOf(face, size);
    ctx.textBaseline = "alphabetic";
    ctx.textAlign = "left";
    ctx.fillStyle = css(color);
    ctx.fillText(s, x, y);
    if (underline > 0) ctx.fillRect(x, y + size * 0.12, underline, Math.max(size / 14, 0.5));
    ctx.restore();
  },
  push_clip(x, y, w, h) {
    ctx.save();
    ctx.beginPath();
    ctx.rect(x, y, w, h);
    ctx.clip();
  },
  pop_clip() {
    ctx.restore();
  },
  draw_image(lo, hi, ptr, w, h, x, y, rw, rh) {
    const key = hi * 4294967296 + (lo >>> 0) + ":" + w + "x" + h;
    let pic = pictures.get(key);
    if (!pic) {
      pic = document.createElement("canvas");
      pic.width = w;
      pic.height = h;
      const px = new Uint8ClampedArray(w * h * 4);
      px.set(new Uint8Array(mem(), ptr, w * h * 4));
      pic.getContext("2d").putImageData(new ImageData(px, w, h), 0, 0);
      if (pictures.size >= 64) pictures.delete(pictures.keys().next().value);
      pictures.set(key, pic);
    }
    ctx.imageSmoothingEnabled = true;
    ctx.drawImage(pic, x, y, rw, rh);
  },
  layer_begin(id, x, y, w, h) {
    const c = document.createElement("canvas");
    c.width = Math.max(1, Math.round(w * scale));
    c.height = Math.max(1, Math.round(h * scale));
    const lc = c.getContext("2d");
    lc.setTransform(scale, 0, 0, scale, -x * scale, -y * scale);
    layerStack.push({ id, parent: ctx, canvas: c, x, y, w, h });
    ctx = lc;
  },
  layer_end(id) {
    const top = layerStack.pop();
    if (!top || top.id !== id) return;
    ctx = top.parent;
    ctx.drawImage(top.canvas, top.x, top.y, top.w, top.h);
    layers.set(id, top);
  },
  layer_reuse(id, cx, cy, cw, ch, sx, sy, dx, dy) {
    const k = layers.get(id);
    if (!k) return;
    ctx.save();
    ctx.beginPath();
    ctx.rect(cx, cy, cw, ch);
    ctx.clip();
    ctx.translate(dx, dy);
    ctx.scale(sx, sy);
    ctx.drawImage(k.canvas, k.x, k.y, k.w, k.h);
    ctx.restore();
  },
  layers_retain(ptr, n) {
    const keep = new Set(new Uint32Array(mem(), ptr, n));
    for (const id of layers.keys()) if (!keep.has(id)) layers.delete(id);
  },
  measure(ptr, len, face, size, out) {
    measureCtx.font = fontOf(face, size);
    const m = measureCtx.measureText(str(ptr, len));
    const o = new Float64Array(mem(), out, 3);
    o[0] = m.width;
    o[1] = m.fontBoundingBoxAscent ?? m.actualBoundingBoxAscent ?? size * 0.8;
    o[2] = m.fontBoundingBoxDescent ?? m.actualBoundingBoxDescent ?? size * 0.2;
  },
};

// -- files, clipboard, messages ------------------------------------------------------------------------
let handle = null; // FileSystemFileHandle of the open document, where the browser gave one
let saveAsNext = false;
let pickWanted = false;
let lastError = "";
let clipEvent = null;
let clipWrote = false;

function say(text) {
  lastError = text;
  noteBox.textContent = text;
  noteBox.hidden = !text;
}
noteBox.addEventListener("click", () => { noteBox.hidden = true; });

function download(name, mime, bytes) {
  const url = URL.createObjectURL(new Blob([bytes], { type: mime }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.hidden = true;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60000);
}

const isProject = (name) => /\.opju?$/i.test(name);
const projectType = (name) => [{ description: "Origin project", accept: { "application/octet-stream": [isProject(name) ? name.slice(name.lastIndexOf(".")).toLowerCase() : ".opju"] } }];

async function writeInto(h, bytes) {
  const w = await h.createWritable(); // writes a temporary file, replaces the original on close
  try {
    await w.write(bytes);
    await w.close();
  } catch (e) {
    try { await w.abort(); } catch { /* already closed */ }
    throw e;
  }
}

async function saveInPlace(h, name, mime, bytes) {
  try {
    let p = await h.queryPermission({ mode: "readwrite" });
    if (p !== "granted") p = await h.requestPermission({ mode: "readwrite" });
    if (p !== "granted") throw new Error("permission to write was refused");
    await writeInto(h, bytes);
  } catch (e) {
    download(name, mime, bytes);
    say(`Could not write into ${h.name} (${e.message || e.name}). Downloaded ${name} instead.`);
  }
}

const imports = {
  ...gfx,
  now: () => performance.now() / 1000,
  wall: () => Date.now() / 1000,
  // Returns 1 when the bytes go into a file (the one opened, or the one Save As picks),
  // 0 when they are downloaded.
  download(np, nl, mp, ml, dp, dl) {
    const name = str(np, nl);
    const mime = str(mp, ml);
    const bytes = new Uint8Array(mem(), dp, dl).slice();
    if (saveAsNext && isProject(name)) {
      saveAsNext = false;
      if (!window.showSaveFilePicker) {
        download(name, mime, bytes);
        return 0;
      }
      window
        .showSaveFilePicker({ suggestedName: name, types: projectType(name) })
        .then(async (h) => {
          await writeInto(h, bytes);
          handle = h;
        })
        .catch((e) => {
          if (e && e.name === "AbortError") return;
          download(name, mime, bytes);
          say(`Could not write the file (${e.message || e.name}). Downloaded ${name} instead.`);
        });
      return 1;
    }
    saveAsNext = false;
    if (isProject(name) && handle && handle.createWritable) {
      saveInPlace(handle, name, mime, bytes);
      return 1;
    }
    download(name, mime, bytes);
    return 0;
  },
  save_as_next() { saveAsNext = true; },
  pick_file() { pickWanted = true; },
  set_title(ptr, len, isEdited) {
    docTitle = str(ptr, len) || "Exodus";
    document.title = (isEdited ? "• " : "") + docTitle + (docTitle === "Exodus" ? "" : " · Exodus");
  },
  show_error(ptr, len) { say(str(ptr, len)); },
  show_tooltip(ptr, len) {
    const t = str(ptr, len);
    if (!t) { tipBox.hidden = true; return; }
    tipBox.textContent = t;
    tipBox.hidden = false;
    tipBox.style.left = Math.min(lastX + 14, innerWidth - 360) + "px";
    tipBox.style.top = Math.min(lastY + 18, innerHeight - 80) + "px";
  },
  clipboard_write(ptr, len) {
    const t = str(ptr, len);
    if (clipEvent) {
      clipEvent.clipboardData.setData("text/plain", t);
      clipWrote = true;
    } else if (navigator.clipboard) {
      navigator.clipboard.writeText(t).catch(() => say("The browser did not allow copying."));
    }
  },
  clipboard_write_data(mp, ml, dp, dl) {
    const mime = str(mp, ml);
    const blob = new Blob([new Uint8Array(mem(), dp, dl).slice()], { type: mime });
    if (navigator.clipboard && window.ClipboardItem) {
      navigator.clipboard.write([new ClipboardItem({ [mime]: blob })]).catch(() => say("The browser did not allow copying the picture."));
    }
  },
  clipboard_read() {
    if (!navigator.clipboard || !navigator.clipboard.readText) { say("Press Ctrl+V to paste in this browser."); return; }
    navigator.clipboard.readText().then((t) => call("exodus_paste", ...text(t))).catch(() => say("Allow the page to read the clipboard, or press Ctrl+V."));
  },
  log_error(ptr, len) { console.error("exodus: " + str(ptr, len)); },
};

// -- calling into the module ------------------------------------------------------------------------------
function text(s) {
  const b = encoder.encode(s);
  const p = wasm.exodus_alloc(b.length);
  new Uint8Array(mem(), p, b.length).set(b);
  return [p, b.length, () => wasm.exodus_free(p, b.length)];
}

function call(name, ...args) {
  if (dead || !wasm) return 0;
  // A trailing function among the arguments frees what was allocated for the call.
  const free = typeof args[args.length - 1] === "function" ? args.pop() : null;
  let r = 0;
  try {
    r = wasm[name](...args);
  } catch (e) {
    dead = true;
    say("Exodus stopped because of an internal error. Reload the page to continue.");
    console.error("exodus: " + (e && e.stack || e));
    return 0;
  } finally {
    if (free) free();
  }
  settle(r);
  return r;
}

const callText = (name, s, ...rest) => {
  const [p, n, free] = text(s);
  return call(name, p, n, ...rest, free);
};

function settle(r) {
  canvas.style.cursor = CURSORS[(r >>> 8) & 255] || "default";
  const wasText = textMode;
  textMode = !!(r & TEXT);
  if (textMode !== wasText) sink.inputMode = textMode ? "text" : "none";
  if (textMode) placeSink();
  edited = !!(r & EDITED);
  if (r & FRAME) schedule();
  serve();
}

function placeSink() {
  const p = wasm.exodus_alloc(32);
  try {
    if (wasm.exodus_caret(p)) {
      const o = new Float64Array(mem(), p, 4);
      sink.style.left = Math.max(0, o[0]) + "px";
      sink.style.top = Math.max(0, o[1] + o[3]) + "px";
    }
  } finally {
    wasm.exodus_free(p, 32);
  }
}

function schedule() {
  if (!raf && !dead) raf = requestAnimationFrame(tick);
}

function tick(t) {
  raf = 0;
  const r = call("exodus_frame", t);
  canvas.dataset.frames = String((Number(canvas.dataset.frames) || 0) + 1);
  return r;
}

addEventListener("beforeunload", (e) => {
  if (edited) { e.preventDefault(); e.returnValue = ""; }
});

// -- opening ----------------------------------------------------------------------------------------------------
async function openFile(file, h) {
  say("");
  let buf;
  try {
    buf = new Uint8Array(await file.arrayBuffer());
  } catch (e) {
    say(`Could not read ${file.name}: ${e.message || e.name}`);
    return;
  }
  const [np, nl, freeName] = text(file.name);
  const dp = wasm.exodus_alloc(buf.length);
  new Uint8Array(mem(), dp, buf.length).set(buf);
  call("exodus_open", np, nl, dp, buf.length, () => { freeName(); wasm.exodus_free(dp, buf.length); });
  if (!lastError) {
    handle = h || null;
    document.body.classList.add("open");
  }
}

// The example travels like the module: as a script of the page's own origin, because the page
// may not fetch. It is loaded only when asked for.
async function openExample() {
  say("Opening the example project\u2026");
  try {
    const { default: b64 } = await import("./example-data.js");
    const bytes = Uint8Array.fromBase64
      ? Uint8Array.fromBase64(b64)
      : Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    await openFile(new File([bytes], "example.opju"), null);
  } catch (e) {
    say("Could not open the example: " + (e && e.message || e));
  }
}

function servePick() {
  if (window.showOpenFilePicker) {
    window
      .showOpenFilePicker({ multiple: false, types: [{ description: "Origin project", accept: { "application/octet-stream": [".opj", ".opju"] } }] })
      .then(async ([h]) => openFile(await h.getFile(), h))
      .catch((e) => {
        if (e && (e.name === "NotAllowedError" || e.name === "SecurityError")) pickWanted = true;
        else if (e && e.name !== "AbortError") say(`Could not open the file (${e.message || e.name}).`);
      });
  } else {
    picker.click();
  }
}

// A pick the module asked for is served at the end of the event that asked, while the page
// still holds the person's click or key press (a file picker needs it).
let touching = false;
function serve() {
  if (!pickWanted || touching) return;
  pickWanted = false;
  servePick();
}

picker.addEventListener("change", () => {
  const f = picker.files && picker.files[0];
  picker.value = "";
  if (f) openFile(f, null);
});

addEventListener("dragover", (e) => { e.preventDefault(); });
addEventListener("drop", (e) => {
  e.preventDefault();
  const item = e.dataTransfer && e.dataTransfer.items && e.dataTransfer.items[0];
  const file = e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files[0];
  if (!file) return;
  // The handle has to be asked for during the event.
  const hp = item && item.getAsFileSystemHandle ? item.getAsFileSystemHandle().catch(() => null) : Promise.resolve(null);
  hp.then((h) => openFile(file, h && h.kind === "file" ? h : null));
});

// -- pointer ----------------------------------------------------------------------------------------------------
let lastX = 0, lastY = 0;
let pressed = null; // the button held, for drags
let clicks = { n: 0, t: 0, x: 0, y: 0, b: -1 };
let tipTimer = 0;
const touches = new Map();
let pinch = 0;

const mods = (e) => (e.shiftKey ? 1 : 0) | (e.altKey ? 2 : 0) | (e.ctrlKey || e.metaKey ? 4 : 0);
const buttonOf = (b) => (b === 0 ? 0 : b === 2 ? 1 : 2);

function point(e) {
  lastX = e.clientX;
  lastY = e.clientY;
}

function scheduleTip() {
  clearTimeout(tipTimer);
  tipBox.hidden = true;
  tipTimer = setTimeout(() => { if (wasm && !dead) wasm.exodus_tooltip(lastX, lastY); }, 550);
}

function mouseDown(e, button) {
  const now = e.timeStamp;
  const near = Math.abs(e.clientX - clicks.x) <= 4 && Math.abs(e.clientY - clicks.y) <= 4;
  clicks = { n: now - clicks.t < 500 && near && clicks.b === button ? clicks.n + 1 : 1, t: now, x: e.clientX, y: e.clientY, b: button };
  pressed = button;
  call("exodus_pointer", 0, e.clientX, e.clientY, button, mods(e), clicks.n);
}

canvas.addEventListener("pointerdown", (e) => {
  point(e);
  e.preventDefault(); // the keyboard stays on the sink
  sink.focus({ preventScroll: true });
  canvas.setPointerCapture(e.pointerId);
  if (e.pointerType === "touch") {
    touching = true;
    touches.set(e.pointerId, { x: e.clientX, y: e.clientY, sx: e.clientX, sy: e.clientY, moved: false });
    if (touches.size === 2) pinch = spread();
    return;
  }
  if (pressed !== null) return;
  mouseDown(e, buttonOf(e.button));
});

canvas.addEventListener("pointermove", (e) => {
  point(e);
  if (e.pointerType === "touch") {
    const t = touches.get(e.pointerId);
    if (!t) return;
    if (touches.size >= 2) {
      t.x = e.clientX; t.y = e.clientY;
      t.moved = true;
      const d = spread();
      if (pinch > 0 && d > 0) call("exodus_magnify", lastX, lastY, d / pinch - 1, 0);
      pinch = d;
      return;
    }
    if (!t.moved && Math.hypot(e.clientX - t.sx, e.clientY - t.sy) < 8) return;
    t.moved = true;
    call("exodus_wheel", e.clientX, e.clientY, e.clientX - t.x, e.clientY - t.y, 1, 0);
    t.x = e.clientX; t.y = e.clientY;
    return;
  }
  call("exodus_pointer", pressed === null ? 2 : 3, e.clientX, e.clientY, pressed === null ? 0 : pressed, mods(e), 0);
  scheduleTip();
});

function spread() {
  const p = [...touches.values()];
  return p.length >= 2 ? Math.hypot(p[0].x - p[1].x, p[0].y - p[1].y) : 0;
}

function release(e) {
  point(e);
  if (e.pointerType === "touch") {
    const t = touches.get(e.pointerId);
    touches.delete(e.pointerId);
    if (touches.size === 0) touching = false;
    if (t && !t.moved && touches.size === 0 && e.type === "pointerup") {
      mouseDown(e, 0);
      call("exodus_pointer", 1, e.clientX, e.clientY, 0, 0, 0);
      pressed = null;
    }
    pinch = 0;
    serve();
    return;
  }
  if (pressed === null) return;
  const b = pressed;
  pressed = null;
  call("exodus_pointer", 1, e.clientX, e.clientY, b, mods(e), 0);
}
canvas.addEventListener("pointerup", release);
canvas.addEventListener("pointercancel", release);
canvas.addEventListener("contextmenu", (e) => e.preventDefault());
canvas.addEventListener("pointerleave", () => { clearTimeout(tipTimer); tipBox.hidden = true; });

canvas.addEventListener(
  "wheel",
  (e) => {
    e.preventDefault();
    point(e);
    if (e.ctrlKey) {
      // A pinch on a trackpad arrives as Control and the wheel.
      const d = Math.max(-0.25, Math.min(0.25, -e.deltaY * 0.01));
      call("exodus_magnify", e.clientX, e.clientY, d, mods(e) & ~4);
      return;
    }
    const k = e.deltaMode === 1 ? 1 : e.deltaMode === 2 ? 40 : 1;
    call("exodus_wheel", e.clientX, e.clientY, -e.deltaX * k, -e.deltaY * k, e.deltaMode === 0 ? 1 : 0, mods(e));
  },
  { passive: false },
);

// -- keys -------------------------------------------------------------------------------------------------------
// The Mac virtual key codes the application names, by the character a key types.
const CHAR = { a: 0, s: 1, d: 2, f: 3, h: 4, g: 5, z: 6, x: 7, c: 8, v: 9, b: 11, q: 12, w: 13, e: 14, r: 15, y: 16, t: 17, o: 31, u: 32, i: 34, p: 35, l: 37, j: 38, k: 40, n: 45, m: 46, 1: 18, 2: 19, 3: 20, 4: 21, 6: 22, 5: 23, 9: 25, 7: 26, 8: 28, 0: 29, "=": 24, "+": 24, "-": 27, "_": 27, "]": 30, "[": 33, "'": 39, ";": 41, "\\": 42, ",": 43, "/": 44, ".": 47, "`": 50, " ": 49 };
const NAMED = { Enter: 36, Tab: 48, Backspace: 51, Escape: 53, Delete: 117, Insert: 114, Home: 115, End: 119, PageUp: 116, PageDown: 121, ArrowLeft: 123, ArrowRight: 124, ArrowDown: 125, ArrowUp: 126 };

function keyCode(e) {
  if (e.code === "NumpadEnter") return 76;
  if (e.key.length === 1) return CHAR[e.key.toLowerCase()];
  return NAMED[e.key];
}

// The key's character without shift, for the menu's shortcuts.
function plainChar(e) {
  if (e.code.startsWith("Key")) return e.code.slice(3).toLowerCase();
  if (e.code.startsWith("Digit")) return e.code.slice(5);
  if (e.code === "Equal") return "=";
  if (e.code === "Minus") return "-";
  return e.key.length === 1 ? e.key.toLowerCase() : "";
}

document.addEventListener("keydown", (e) => {
  if (e.isComposing || e.key === "Process" || e.keyCode === 229 || /^F\d+$/.test(e.key)) return;
  if (e.key === "Shift" || e.key === "Control" || e.key === "Alt" || e.key === "Meta") return;
  const cmd = e.ctrlKey || e.metaKey;
  const printable = e.key.length === 1;
  if (textMode && printable && !cmd) return; // arrives as text, through the input method
  const code = keyCode(e);
  if (code === undefined) return;
  // Control with Tab or Page Up and Down cycles tabs, as on the Mac; elsewhere it is Command.
  const cycles = e.ctrlKey && !e.metaKey && (e.key === "Tab" || e.key === "PageUp" || e.key === "PageDown");
  const m = (e.shiftKey ? 1 : 0) | (e.altKey ? 2 : 0) | (cmd && !cycles ? 4 : 0) | (cycles ? 8 : 0);
  const [tp, tl, freeText] = text(printable ? e.key : "");
  const [cp, cl, freeCh] = text(plainChar(e));
  const r = call("exodus_key", tp, tl, code, cp, cl, m, e.repeat ? 1 : 0, () => { freeText(); freeCh(); });
  if (r & HANDLED) e.preventDefault();
  touching = false;
  serve();
});

sink.addEventListener("input", (e) => {
  const v = sink.value;
  sink.value = "";
  if (e.isComposing || e.inputType === "insertCompositionText" || !v) return;
  if (textMode) callText("exodus_text", v);
});
sink.addEventListener("compositionupdate", (e) => {
  const n = [...e.data].length;
  callText("exodus_compose", e.data, n, n);
});
sink.addEventListener("compositionend", (e) => {
  callText("exodus_compose", "", 0, 0);
  if (e.data && textMode) callText("exodus_text", e.data);
  sink.value = "";
});

for (const kind of ["copy", "cut"]) {
  document.addEventListener(kind, (e) => {
    clipEvent = e;
    clipWrote = false;
    call("exodus_clipboard", kind === "copy" ? 0 : 1);
    clipEvent = null;
    if (clipWrote) e.preventDefault();
  });
}
document.addEventListener("paste", (e) => {
  e.preventDefault();
  const t = e.clipboardData ? e.clipboardData.getData("text/plain") : "";
  if (t) callText("exodus_paste", t);
});

// Keep the keyboard on the sink: a click anywhere else on the page lands there again.
addEventListener("focus", () => sink.focus({ preventScroll: true }));
document.addEventListener("visibilitychange", () => { if (!document.hidden) schedule(); });

// -- boot -------------------------------------------------------------------------------------------------------
function resize() {
  call("exodus_resize", innerWidth, innerHeight, devicePixelRatio || 1);
  schedule();
}

function scheme() {
  call("exodus_scheme", matchMedia("(prefers-color-scheme: dark)").matches ? 1 : 0, matchMedia("(prefers-reduced-motion: reduce)").matches ? 1 : 0);
}

// -- launch with a file (installed app registered for .opj / .opju) and install --------------------------------
// The launch queue may deliver before boot has finished: the files wait here until it has.
let booted = false;
const launched = [];
function openLaunched() {
  const h = launched.shift();
  launched.length = 0; // one window shows one project: the first file wins
  if (h) h.getFile().then((f) => openFile(f, h.createWritable ? h : null), (e) => say(`Could not open the file (${e.message || e.name}).`));
}
if (window.launchQueue) {
  launchQueue.setConsumer((params) => {
    for (const h of params.files || []) if (h.kind !== "directory") launched.push(h);
    if (booted) openLaunched();
  });
}

let installEvent = null;
const installBtn = document.getElementById("install");
addEventListener("beforeinstallprompt", (e) => {
  e.preventDefault();
  installEvent = e;
  installBtn.hidden = false;
});
addEventListener("appinstalled", () => { installEvent = null; installBtn.hidden = true; });
installBtn.addEventListener("click", async () => {
  if (!installEvent) return;
  const e = installEvent;
  installEvent = null;
  installBtn.hidden = true;
  await e.prompt().catch(() => {});
});

function registerWorker() {
  if (!("serviceWorker" in navigator)) return;
  if (location.protocol !== "https:" && location.hostname !== "localhost" && location.hostname !== "127.0.0.1") return;
  navigator.serviceWorker.register("/sw.js", { scope: "/" }).catch((e) => console.warn("exodus: no offline copy: " + (e && e.message || e)));
}

async function boot() {
  const bytes = Uint8Array.fromBase64
    ? Uint8Array.fromBase64(wasmBase64)
    : Uint8Array.from(atob(wasmBase64), (c) => c.charCodeAt(0));
  const { instance } = await WebAssembly.instantiate(bytes, { exodus: imports });
  wasm = instance.exports;
  wasm.main(0, 0);
  scheme();
  resize();
  addEventListener("resize", resize);
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", scheme);
  matchMedia("(prefers-reduced-motion: reduce)").addEventListener("change", scheme);
  document.getElementById("try").addEventListener("click", openExample);
  sink.focus({ preventScroll: true });
  schedule();
  booted = true;
  openLaunched();
  registerWorker();
}

boot().catch((e) => {
  say("Exodus could not start in this browser: " + (e && e.message || e));
  console.error("exodus: " + (e && e.stack || e));
});
