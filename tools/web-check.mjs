// End to end check of the web build, with Bun and no packages: serves web/dist on localhost
// with the headers of web/_headers, starts "$CHROME" headless, talks to it over the Chrome
// DevTools Protocol, drops the example project on the page, waits for the frames, saves
// screenshots, and fails on any console error, exception or content security policy violation.
//
//   tools/build-web.sh && bun tools/web-check.mjs
//
// EXODUS_WEB_URL checks a deployed copy instead of web/dist served here.
// EXODUS_WEB_SHOTS names the folder for the screenshots (default: a folder in the system's
// temporary directory). Never the installed Chrome app: $CHROME is Chrome for Testing.
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, extname, resolve } from "node:path";
import { spawn } from "node:child_process";
import { pathToFileURL } from "node:url";
import { standalone } from "./web-single.mjs";

const root = resolve(import.meta.dir, "..");
const dist = join(root, "web", "dist");
const shots = process.env.EXODUS_WEB_SHOTS || join(tmpdir(), "exodus-web-check");
const chromePath = process.env.CHROME;
if (!chromePath) {
  console.error("web-check: set CHROME to Chrome for Testing (never the installed Chrome app)");
  process.exit(2);
}
if (!existsSync(join(dist, "index.html"))) {
  console.error("web-check: web/dist is missing, run tools/build-web.sh first");
  process.exit(2);
}
mkdirSync(shots, { recursive: true });

// -- the static server, with the headers file applied the way Cloudflare applies it ---------
function parseHeaders(text) {
  const rules = [];
  let cur = null;
  for (const line of text.split("\n")) {
    if (!line.trim() || line.startsWith("#")) continue;
    if (!/^\s/.test(line)) rules.push((cur = { path: line.trim(), headers: [] }));
    else {
      const i = line.indexOf(":");
      cur.headers.push([line.slice(0, i).trim(), line.slice(i + 1).trim()]);
    }
  }
  return rules;
}
const rules = parseHeaders(readFileSync(join(dist, "_headers"), "utf8"));
const matches = (pattern, path) => (pattern.endsWith("/*") || pattern === "/*" ? path.startsWith(pattern.slice(0, -1)) : pattern === path);
const types = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8", ".opju": "application/octet-stream", ".wasm": "application/wasm", ".png": "image/png" };
// Emulated page connectivity alone may leave a service worker online.
let serving = true;
const offlineMisses = [];
const server = Bun.serve({
  port: 0,
  hostname: "127.0.0.1",
  fetch(req) {
    let path = new URL(req.url).pathname;
    if (!serving) {
      // Chrome can look for a worker update independently of the page.
      if (path !== "/sw.js") offlineMisses.push(path);
      return new Response(null, { status: 503 });
    }
    const file = join(dist, path === "/" ? "index.html" : path);
    if (!file.startsWith(dist) || !existsSync(file)) return new Response("not found", { status: 404 });
    const headers = new Headers({ "content-type": types[extname(file)] || "application/octet-stream" });
    for (const r of rules) if (matches(r.path, path)) for (const [k, v] of r.headers) headers.append(k, v);
    return new Response(Bun.file(file), { headers });
  },
});
// EXODUS_WEB_URL checks a deployed page instead (https://exodus.kaleve.dev/ after a deploy);
// the example and the bytes it compares still come from web/dist.
const url = process.env.EXODUS_WEB_URL || `http://127.0.0.1:${server.port}/`;

// -- Chrome ---------------------------------------------------------------------------------
const profile = mkdtempSync(join(tmpdir(), "exodus-web-chrome-"));
const chrome = spawn(chromePath, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--no-default-browser-check", "--disable-gpu", "--disable-extensions", "--mute-audio", "about:blank"], { stdio: "ignore" });
let finished = false;
function cleanup() {
  if (finished) return;
  finished = true;
  try { chrome.kill("SIGKILL"); } catch {}
  try { server.stop(true); } catch {}
  try { rmSync(profile, { recursive: true, force: true }); } catch {}
}
process.on("exit", cleanup);
process.on("SIGINT", () => { cleanup(); process.exit(130); });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function waitFor(fn, what, ms = 30000) {
  const t0 = Date.now();
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() - t0 > ms) throw new Error("timed out waiting for " + what);
    await sleep(50);
  }
}

const problems = [];
const log = [];

async function main() {
  const portFile = join(profile, "DevToolsActivePort");
  await waitFor(() => existsSync(portFile), "Chrome to start");
  const [port] = readFileSync(portFile, "utf8").split("\n");
  const version = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
  const ws = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });

  let id = 0;
  const pending = new Map();
  const parsed = new Set();
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && pending.has(msg.id)) {
      const { res, rej } = pending.get(msg.id);
      pending.delete(msg.id);
      msg.error ? rej(new Error(msg.error.message)) : res(msg.result);
      return;
    }
    if (msg.method === "Page.lifecycleEvent" && msg.params.name === "DOMContentLoaded")
      parsed.add(msg.params.loaderId);
    if (msg.method === "Runtime.exceptionThrown") problems.push("exception: " + (msg.params.exceptionDetails.exception?.description || msg.params.exceptionDetails.text));
    if (msg.method === "Runtime.consoleAPICalled") {
      const text = msg.params.args.map((a) => a.value ?? a.description ?? "").join(" ");
      log.push(`${msg.params.type}: ${text}`);
      if (msg.params.type === "error" || msg.params.type === "assert") problems.push("console.error: " + text);
    }
    if (msg.method === "Log.entryAdded") {
      const e = msg.params.entry;
      log.push(`${e.level}: ${e.text}`);
      if (e.level === "error") problems.push(`log error: ${e.text} ${e.url || ""}`);
    }
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((res, rej) => {
      const i = ++id;
      // A dialog of the browser (print, for one) stops every answer: fail, never hang.
      const late = setTimeout(() => {
        pending.delete(i);
        rej(new Error(`no answer from the browser to ${method} within 60 s`));
      }, 60000);
      const done = (then) => (v) => { clearTimeout(late); then(v); };
      pending.set(i, { res: done(res), rej: done(rej) });
      ws.send(JSON.stringify({ id: i, method, params, sessionId }));
    });

  // Keep the browser's real downloads inside its disposable profile.
  const downloads = join(profile, "exodus-files");
  mkdirSync(downloads, { recursive: true });
  await send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const cdp = (method, params) => send(method, params, sessionId);
  // Events of the page arrive with its sessionId; handled above without looking at it.
  await cdp("Runtime.enable");
  await cdp("Log.enable");
  await cdp("Page.enable");
  await cdp("Page.setLifecycleEventsEnabled", { enabled: true });
  // Page.navigate resolves before a fresh document has parsed. Waiting for
  // its loader avoids reading an old frame count or an absent canvas.
  const navigate = async (target = url) => {
    const { loaderId, errorText } = await cdp("Page.navigate", { url: target });
    if (errorText) throw new Error("navigation failed: " + errorText);
    await waitFor(() => parsed.has(loaderId), "the new document to finish parsing");
  };
  await cdp("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
  await cdp("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "light" }] });
  // Policy violations are events of the page: collect them where this script can read them.
  await cdp("Page.addScriptToEvaluateOnNewDocument", {
    source: `window.__violations = []; document.addEventListener("securitypolicyviolation", (e) => window.__violations.push(e.violatedDirective + " " + e.blockedURI));
      Object.defineProperty(window, "launchQueue", { configurable: true, value: { setConsumer(c) { window.__consumer = c; } } });`,
  });
  const evaluate = async (expression) => {
    const r = await cdp("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error("evaluate: " + (r.exceptionDetails.exception?.description || r.exceptionDetails.text));
    return r.result.value;
  };
  const shot = async (name) => {
    const { data } = await cdp("Page.captureScreenshot", { format: "png" });
    const path = join(shots, name);
    writeFileSync(path, Buffer.from(data, "base64"));
    console.log("screenshot:", path);
    return path;
  };
  const frames = () => evaluate(`Number(document.getElementById("screen").dataset.frames || 0)`);
  // Frames are drawn when something changed, so there is nothing to count: wait a moment.
  const settle = () => sleep(600);
  const inkOnCanvas = () => evaluate(`(() => {
    const c = document.getElementById("screen");
    const d = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
    const seen = new Set();
    for (let i = 0; i < d.length; i += 4 * 97) seen.add((d[i] << 16) | (d[i + 1] << 8) | d[i + 2]);
    return seen.size;
  })()`);
  const key = async (k, code, vk, modifiers) => {
    await cdp("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers });
    await cdp("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers });
  };

  // 1. the empty window
  await navigate();
  await waitFor(async () => (await frames()) >= 1, "the first frame");
  await settle();
  const emptyColors = await inkOnCanvas();
  await shot("web-empty.png");
  const headline = await evaluate(`document.getElementById("example").textContent.includes("CC BY 4.0")`);
  if (!headline) problems.push("the example's attribution is missing from the page");

  // 1a. installable: the manifest parses and lists the file handler, nothing blocks the install
  const manifest = await cdp("Page.getAppManifest", {});
  for (const e of manifest.errors || []) problems.push("manifest: " + e.message);
  let manifestJson = {};
  try { manifestJson = JSON.parse(manifest.data || "{}"); } catch (e) { problems.push("manifest is not JSON: " + e.message); }
  const handlers = manifestJson.file_handlers || [];
  const exts = handlers.flatMap((h) => Object.values(h.accept || {}).flat());
  if (!(exts.includes(".opj") && exts.includes(".opju"))) problems.push("the manifest's file handler does not list .opj and .opju: " + JSON.stringify(handlers));
  const maskable = (manifestJson.icons || []).some((i) => (i.purpose || "").includes("maskable"));
  if (!maskable) problems.push("the manifest has no maskable icon");
  const { installabilityErrors } = await cdp("Page.getInstallabilityErrors", {});
  for (const e of installabilityErrors || []) problems.push("installability: " + e.errorId + " " + JSON.stringify(e.errorArguments));
  console.log(`manifest: ${manifest.errors?.length || 0} errors, file handler ${exts.join(" ")}, installability errors ${installabilityErrors?.length || 0}`);

  // 1a2. the service worker activates, then the page is offline-capable: reload under its control
  const state = await evaluate(`navigator.serviceWorker.ready.then((r) => r.active.state)`);
  await waitFor(() => evaluate(`navigator.serviceWorker.getRegistration().then((r) => r && r.active && r.active.state === "activated")`), "the service worker to activate");
  const names = await evaluate(`caches.keys()`);
  console.log(`service worker: ${state} then activated, caches ${names.join(", ")}`);
  await navigate();
  await waitFor(async () => (await evaluate(`!!navigator.serviceWorker.controller`)) && (await frames()) >= 1, "the page under the worker");
  await cdp("Network.enable");
  const cachedExample = await evaluate('caches.match("/example-data.js").then(Boolean)');
  if (!cachedExample) throw new Error("Try Example is unavailable on the first offline launch");
  serving = false;
  await cdp("Network.emulateNetworkConditions", { offline: true, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
  await navigate();
  await waitFor(async () => (await frames()) >= 1, "the first frame offline");
  await settle();
  // Download through the visible guide while the server is unreachable.
  // Read back the real browser file before any edits or other downloads.
  // On a short display only the reading area should scroll. Autofocusing
  // Done used to leave the guide scrolled past the first paragraph.
  await cdp("Emulation.setDeviceMetricsOverride", { width: 568, height: 320, deviceScaleFactor: 1, mobile: false });
  await settle();
  await evaluate('document.getElementById("guide").click()');
  await settle();
  const readable = await evaluate(`(() => {
    const copy = document.querySelector(".guide-copy");
    const title = document.getElementById("about").getBoundingClientRect();
    const done = document.getElementById("done").getBoundingClientRect();
    const text = copy.getBoundingClientRect();
    return title.top >= 0 && title.bottom <= text.top && text.bottom <= done.top &&
      done.bottom <= innerHeight && text.height > 64 &&
      copy.scrollHeight > copy.clientHeight && copy.scrollTop === 0;
  })()`);
  if (!readable) problems.push("the short-screen Guide hid its title, opening lines or Done control");
  await evaluate('document.getElementById("download-example").click()');
  const fromGuide = join(downloads, "Urbach.opju");
  await waitFor(() => existsSync(fromGuide), "offline download from Guide");
  if (!readFileSync(fromGuide).equals(readFileSync(join(dist, "example.opju"))))
    problems.push("the offline guide download differs from the original project");
  await evaluate('document.getElementById("done").click()');
  await cdp("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
  await settle();
  await evaluate(`document.getElementById("try").click()`);
  await waitFor(() => evaluate(`document.body.classList.contains("open")`), "the example to open offline", 60000);
  await sleep(1500);
  const offlineColors = await inkOnCanvas();
  await shot("web-offline.png");
  if (!(offlineColors > emptyColors && offlineColors > 8)) problems.push(`offline: the canvas looks empty after the example (${offlineColors} colours)`);

  const selection = () => evaluate('document.getElementById("selection").textContent');
  if (!(await selection()).includes("Graph15")) problems.push("missing the opening graph description");
  await key("F6", "F6", 117, 0);
  await settle();
  if (!(await selection()).includes("project sidebar")) problems.push("F6 missed the first toolbar control");
  await key("Escape", "Escape", 27, 0);
  await settle();
  // Use real touch events on the offline example. The comparison and Source
  // are read-only. Only a completed width drag should change the document.
  const portrait = { width: 390, height: 844, mobile: true, deviceScaleFactor: 1 };
  await cdp("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await cdp("Emulation.setDeviceMetricsOverride", portrait);
  await cdp("Emulation.setEmulatedMedia", { features: [
    { name: "prefers-color-scheme", value: "light" },
    { name: "prefers-reduced-motion", value: "reduce" },
  ] });
  await settle();
  const touch = (type, x, y) => cdp("Input.dispatchTouchEvent", {
    type, touchPoints: x == null ? [] : [{ x, y, id: 1 }],
  });
  const tap = async (x, y) => {
    await touch("touchStart", x, y);
    await touch("touchEnd");
    await sleep(220);
  };
  const drag = async (x, y, toX, toY, abort = false) => {
    await touch("touchStart", x, y);
    for (let k = 1; k <= 4; k++)
      await touch("touchMove", x + (toX - x) * k / 4, y + (toY - y) * k / 4);
    await touch(abort ? "touchCancel" : "touchEnd");
    await settle();
  };
  // Compare pixels within one run. This does not depend on host typefaces.
  const region = (x, y, w, h) => evaluate(`(() => {
    const d = document.getElementById("screen").getContext("2d").getImageData(${x}, ${y}, ${w}, ${h}).data;
    let mark = 0;
    for (let i = 0; i < d.length; i += 4) mark = (mark * 23 + d[i] + d[i + 1] * 3 + d[i + 2] * 7) % 1000000007;
    return mark;
  })()`);
  const isDirty = () => evaluate('document.title.startsWith("•")');
  // The compact menu overlaps Search. Go back one level and reopen
  // File, then make sure Export opens without activating the field.
  await tap(26, 32);
  await tap(238, 49);
  await tap(187, 97);
  if (!(await selection()).includes("Menu. File")) problems.push("touch could not open the File menu");
  await tap(137, 101);
  await tap(187, 97);
  await shot("web-menu-compact.png");
  await tap(162, 400);
  if (!(await selection()).includes("Export Graph15")) problems.push("the compact File menu missed Export");
  await key("Escape", "Escape", 27, 0);
  await settle();
  if ((await selection()).includes("Search")) problems.push("the File menu activated Search behind it");
  await tap(274, 49); // Close the project drawer.
  await tap(196, 33);
  await shot("web-source.png");
  // The graph is the author's artwork. A change to the operating system
  // contrast level applies to the toolbar, leaving pixels on paper alone.
  const toolbar = await region(0, 0, 390, 64);
  const paper = await region(80, 148, 224, 200);
  const contrast = async value => {
    await cdp("Emulation.setEmulatedMedia", { features: [
      { name: "prefers-color-scheme", value: "light" },
      { name: "prefers-reduced-motion", value: "reduce" },
      { name: "prefers-contrast", value },
    ] });
    await settle();
  };
  await contrast("more");
  await shot("web-contrast.png");
  if (toolbar === await region(0, 0, 390, 64)) problems.push("higher contrast missed the toolbar");
  if (paper !== await region(80, 148, 224, 200)) problems.push("higher contrast altered the figure");
  await contrast("no-preference");
  if (toolbar !== await region(0, 0, 390, 64)) problems.push("normal contrast failed to return");
  const spoken = await selection();
  if (!["120 K", "Row 770", "AB, X 1.5597740", "AC, Y 0.6554340", "+3.0740"].every(s => spoken.includes(s)))
    problems.push("incomplete Source selection description: " + spoken);
  const ax = await cdp("Accessibility.getFullAXTree");
  if (!ax.nodes.some(n => n.role?.value === "status") ||
      !ax.nodes.some(n => n.role?.value === "StaticText" && n.name?.value.includes("Row 770")))
    problems.push("Source description is missing from the accessibility tree");
  const table = () => region(23, 621, 330, 170);
  const source = await table();
  await drag(128, 743, 128, 638);
  if (source === await table()) problems.push("source rows did not scroll");
  await tap(239, 33);
  await tap(255, 806);
  const divider = () => region(20, 292, 320, 278);
  const before = await divider();
  await drag(195, 435, 81, 435);
  if (before === await divider()) problems.push("touch comparison divider did not move");
  await shot("web-compare.png");
  await tap(151, 33);
  await tap(365, 33);
  const width = () => region(156, 530, 205, 34);
  const narrow = await width();
  await drag(185, 547, 248, 547, true);
  if (narrow !== await width() || await isDirty()) problems.push("interrupted swipe changed the project");
  await drag(185, 547, 248, 547);
  if (narrow === await width() || !(await isDirty())) problems.push("width drag did not edit the project");
  await key("z", "KeyZ", 90, 2);
  await settle();
  if (narrow !== await width() || await isDirty()) problems.push("one undo did not recover the initial width");

  // A started download cannot mark a changed project saved by itself.
  await evaluate(`(() => {
    window.showSaveFilePicker = undefined;
    window.__copies = [];
    const make = URL.createObjectURL.bind(URL);
    URL.createObjectURL = (b) => { window.__copies.push(b); return make(b); };
  })()`);
  await drag(185, 547, 245, 547);
  await tap(22, 355);
  await tap(274, 33);
  await shot("web-save-copy.png");
  await key("Enter", "Enter", 13, 0);
  await waitFor(() => evaluate("window.__copies.length === 1"), "download of edited example");
  await settle();
  await shot("web-download-confirmation.png");
  if (!(await isDirty())) problems.push("download cleared the dirty mark before confirmation");
  await key("Escape", "Escape", 27, 0);
  if (!(await isDirty())) problems.push("Keep Editing lost the dirty mark");
  await key("z", "KeyZ", 90, 2);
  if (await isDirty()) problems.push("undo failed after Keep Editing");
  await settle();

  // Verify a real export in both appearances while the service worker is
  // offline. The figure is the same at print resolution in either theme.
  for (const [i, tone] of ["light", "dark"].entries()) {
    if (i) await key("d", "KeyD", 68, 0);
    await settle();
    if (await evaluate("document.documentElement.dataset.theme") !== tone)
      problems.push("appearance did not reach the page: " + tone);
    await tap(317, 33);
    await shot("web-export-" + tone + ".png");
    await key("Enter", "Enter", 13, 0);
    await waitFor(() => evaluate(`window.__copies.length === ${i+2}`), "PNG " + tone);
  }
  const exportResult = await evaluate(`(async () => {
    const [a,b] = await Promise.all(window.__copies.slice(1).map(async (blob) => new Uint8Array(await blob.arrayBuffer())));
    const header = new DataView(a.buffer);
    return [header.getUint32(16),header.getUint32(20),a.length === b.length && a.every((v,i)=>v===b[i])];
  })()`);
  if (exportResult.join() !== "2693,2154,true") problems.push("PNG size or theme difference: " + exportResult.join());
  if ((await evaluate("window.__violations")).length) problems.push("offline project triggered a policy violation");
  console.log("Touch: Source, comparison, drag cancellation, width undo, download protection and 600 dpi PNGs checked");
  await cdp("Emulation.setTouchEmulationEnabled", { enabled: false });
  await cdp("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
  await cdp("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "light" }] });
  serving = true;
  if (offlineMisses.length) problems.push("uncached resources on the offline server: " + offlineMisses.join());
  await cdp("Network.emulateNetworkConditions", { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
  await navigate();
  await waitFor(async () => !(await evaluate(`document.body.classList.contains("open")`)) && (await frames()) >= 1, "the page back online");
  console.log(`offline: the page booted from the worker, the example drew (${offlineColors} colours)`);

  // 1b. the example button opens the example in one click; then the page starts over
  await evaluate(`document.getElementById("try").click()`);
  await waitFor(() => evaluate(`document.body.classList.contains("open")`), "the example button to open the project", 60000);
  const tried = await evaluate("document.title");
  if (!tried.includes("Urbach.opju")) problems.push("the example button did not open the example: " + tried);
  await navigate();
  await waitFor(async () => !(await evaluate(`document.body.classList.contains("open")`)) && (await frames()) >= 1, "the page to start over");
  await settle();

  // 2. the example, delivered as a drop
  const example = readFileSync(join(dist, "example.opju"));
  const b64 = example.toString("base64");
  await evaluate(`(() => {
    const bin = atob(${JSON.stringify(b64)});
    const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
    const dt = new DataTransfer();
    dt.items.add(new File([bytes], "example.opju", { type: "application/octet-stream" }));
    window.__bytes = bytes;
    window.dispatchEvent(new DragEvent("drop", { dataTransfer: dt, bubbles: true, cancelable: true }));
  })()`);
  await waitFor(() => evaluate(`document.body.classList.contains("open")`), "the project to open (" + (await evaluate(`document.getElementById("note").textContent`)) + ")", 60000);
  await sleep(1500);
  const openColors = await inkOnCanvas();
  const title = await evaluate("document.title");
  await shot("web-example.png");
  if (!(openColors > emptyColors && openColors > 8)) problems.push(`the canvas looks empty after the drop (${emptyColors} then ${openColors} colours)`);
  if (!title.includes("example.opju")) problems.push("the title does not name the file: " + title);

  // 3. the menu button opens the app's own menu
  await cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: 222, y: 47 });
  const tipVisible = () => evaluate('!document.getElementById("tip").hidden');
  await waitFor(tipVisible, "the menu button tooltip");
  await cdp("Input.dispatchMouseEvent", { type: "mousePressed", x: 222, y: 47, button: "left", clickCount: 1 });
  await cdp("Input.dispatchMouseEvent", { type: "mouseReleased", x: 222, y: 47, button: "left", clickCount: 1 });
  await settle();
  if (await tipVisible()) problems.push("the menu tooltip covers the File command");
  await cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: 224, y: 47 });
  await settle();
  if (await tipVisible()) problems.push("a tooltip appeared behind the open menu");
  const menuColors = await inkOnCanvas();
  await shot("web-menu.png");
  await key("Escape", "Escape", 27, 0);
  await settle();

  // 4. Save As without a file API: a download of the same bytes
  const saveAs = () => key("S", "KeyS", 83, 2 | 8);
  await evaluate(`(() => {
    window.showSaveFilePicker = undefined;
    window.__blobs = [];
    const make = URL.createObjectURL.bind(URL);
    URL.createObjectURL = (b) => { window.__blobs.push(b); return make(b); };
  })()`);
  await saveAs();
  await waitFor(() => evaluate(`window.__blobs.length > 0`), "the download");
  const same = await evaluate(`(async () => {
    const got = new Uint8Array(await window.__blobs[0].arrayBuffer());
    return got.length === window.__bytes.length && got.every((v, i) => v === window.__bytes[i]);
  })()`);
  if (!same) problems.push("the downloaded copy differs from the file that was opened");
  await settle();

  // 5. Save As where the browser can write files: a stub of showSaveFilePicker whose handle
  // records what is written (headless Chrome has the API, but no one to answer its dialog).
  await evaluate(`(() => {
    window.__written = [];
    window.__closed = 0;
    window.showSaveFilePicker = async (o) => ({
      kind: "file",
      name: o.suggestedName,
      queryPermission: async () => "granted",
      requestPermission: async () => "granted",
      createWritable: async () => ({
        write: async (b) => { window.__written.push(b); },
        close: async () => { window.__closed++; },
        abort: async () => {},
      }),
    });
    window.__blobs.length = 0;
  })()`);
  await saveAs();
  await waitFor(() => evaluate(`window.__closed > 0`), "the in-place write");
  const inPlace = await evaluate(`(() => {
    const got = window.__written[0];
    return got.length === window.__bytes.length && got.every((v, i) => v === window.__bytes[i]) && window.__blobs.length === 0;
  })()`);
  if (!inPlace) problems.push("the in-place write differs from the file, or a download happened as well");
  await settle();
  await shot("web-saved.png");

  // 6. a launch from the file manager: the launch queue hands over a handle, Save writes through it
  await navigate();
  await waitFor(() => evaluate(`!!window.__consumer`), "the launch consumer");
  await evaluate(`(() => {
    const bin = atob(${JSON.stringify(b64)});
    const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
    window.__lwritten = [];
    window.__lclosed = 0;
    window.__consumer({ files: [{
      kind: "file",
      name: "launched.opju",
      getFile: async () => new File([bytes], "launched.opju"),
      queryPermission: async () => "granted",
      requestPermission: async () => "granted",
      createWritable: async () => ({
        write: async (b) => { window.__lwritten.push(b); },
        close: async () => {
            if (window.__hold) await new Promise(resolve => {
              window.__finish = () => { window.__hold = false; resolve(); };
            });
            window.__lclosed++;
          },
        abort: async () => {},
      }),
    }] });
  })()`);
  await waitFor(() => evaluate(`document.body.classList.contains("open")`), "the launched project to open", 60000);
  const launchTitle = await evaluate("document.title");
  if (!launchTitle.includes("launched.opju")) problems.push("the launched project's title does not name it: " + launchTitle);
  await sleep(1000);
  // an edit: the app's own undoable change, then Save (Ctrl+S) must write through the handle
  await shot("web-launched.png");
  // edit a cell of Book2 (double-click, type, Enter): the project is then edited and Save writes it
  const click = async (x, y, n) => {
    await cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    for (let i = 1; i <= n; i++) {
      await cdp("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: i });
      await cdp("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: i });
    }
  };
  // A project opens on its desktop, where Book2 lies under other windows. V shows the grid, and a
  // double click on its title there fills the area with it. The same cell stays in place
  // throughout a pending save.
  const openBook2 = async () => {
    await key("v", "KeyV", 86, 0);
    await sleep(400);
    await click(1110, 500, 2);
    await sleep(400);
  };
  await openBook2();
  await settle();
  const firstCell = () => click(384, 142, 2);
  await firstCell();
  await settle();
  await cdp("Input.insertText", { text: "81" });
  await key("Enter", "Enter", 13, 0);
  await settle();
  await shot("web-edited.png");
  const guard = async (label, dirty, expectGuard = dirty) => {
    const seen = await evaluate(`(() => {
      const e = new Event("beforeunload", { cancelable: true });
      window.dispatchEvent(e);
      return [document.title, e.defaultPrevented];
    })()`);
    if (seen[0].startsWith("•") !== dirty || seen[1] !== expectGuard || !seen[0].includes("launched.opju"))
      problems.push(label + " · unexpected document state " + JSON.stringify(seen));
  };
  const cancel = () => key("Escape", "Escape", 27, 0);
  await guard("edited", true);
  // A picker can return a different handle for the open file. "Save a Copy"
  // must refuse that alias before opening a stream and keep the original handle.
  await evaluate(`(() => {
    window.__alias = null;
    window.__aliasWrites = 0;
    window.showSaveFilePicker = async () => ({
      name: "launched.opju",
      isSameEntry: async original => {
        window.__alias = original.name;
        return true;
      },
      createWritable: async () => { window.__aliasWrites++; throw new Error("opened an alias"); },
    });
  })()`);
  await click(1340, 38, 1);
  await settle();
  await key("Tab", "Tab", 9, 0);
  await settle();
  if (!(await selection()).startsWith("Save a Copy")) problems.push("missing copy action in the Save sheet");
  await key("Enter", "Enter", 13, 0);
  await settle();
  if (!(await selection()).includes("different file") ||
      !(await evaluate('window.__alias === "launched.opju" && window.__aliasWrites === 0')))
    problems.push("the Save a Copy path did not reject an alias of the original file: " + await selection());
  await guard("same entry refused", true);
  await cancel();
  await evaluate(`window.showSaveFilePicker = () => new Promise((resolve, reject) => {
    window.__cancel = () => reject(new DOMException("cancelled", "AbortError"));
  })`);
  await saveAs();
  await waitFor(() => evaluate("!!window.__cancel"), "Save As picker");
  await guard("picker pending", true);
  await evaluate("window.__cancel()");
  await settle();
  await guard("picker cancelled", true);
  // A denied picker, a rejected write and a stream which fails to close must
  // preserve the old handle as well as the old saved revision.
  for (const fail of ["permission", "write", "close"]) {
    await evaluate(`(() => {
      const stage = ${JSON.stringify(fail)};
      window.__failed = false;
      const reject = () => {
        window.__failed = true;
        throw new DOMException("refused " + stage, "NotAllowedError");
      };
      window.showSaveFilePicker = async () => {
        if (stage === "permission") reject();
        return {
          name: "unwritten.opju",
          createWritable: async () => ({
            write: async () => { if (stage === "write") reject(); },
            close: async () => reject(),
            abort: async () => {},
          }),
        };
      };
    })()`);
    await saveAs();
    await waitFor(() => evaluate("window.__failed"), "failing " + fail);
    await settle();
    await guard("failed " + fail, true);
    await cancel();
  }
  if (await evaluate("window.__lwritten.length !== 0")) problems.push("Save As used the open file before confirmation");
  // Exercise an actual pending close. An edit made after the write is still dirty.
  await evaluate("window.__hold = true");
  await key("s", "KeyS", 83, 2);
  await waitFor(() => evaluate("!!window.__finish"), "pending file stream");
  await guard("stream not closed", true);
  await firstCell();
  await cdp("Input.insertText", { text: "82" });
  await key("Enter", "Enter", 13, 0);
  await settle();
  await evaluate("window.__finish()");
  await waitFor(() => evaluate("window.__lclosed === 1"), "confirmed file close");
  await guard("edited during save", true);
  await key("z", "KeyZ", 90, 2);
  await guard("undo to delivered revision", false);
  await key("Z", "KeyZ", 90, 2 | 8);
  await guard("redo later edit", true);
  console.log("Save safety: cancellation, permission, write, close, pending edits and undo checked");
  await key("s", "KeyS", 83, 2);
  await waitFor(() => evaluate(`window.__lclosed === 2`), "the launched file's in-place write");
  await guard("retry confirmed", false);
  // the edit must be in the written bytes: they differ from the file that was launched
  const launchSaved = await evaluate(`(() => {
    const got = window.__lwritten[0];
    window.__bytes = Uint8Array.from(atob(${JSON.stringify(b64)}), (c) => c.charCodeAt(0));
    return !!got && got.length > 0 && (got.length !== window.__bytes.length || got.some((v, i) => v !== window.__bytes[i]));
  })()`);
  if (!launchSaved) problems.push("Save did not write the edited project through the launched handle");
  console.log(`launch: opened "${launchTitle}", Save wrote ${launchSaved ? "through its handle" : "NOTHING"}`);

  // A new graph is a session change on the web. It needs close protection
  // even when the underlying Origin file has no unsaved worksheet edits.
  await click(470, 122, 1); // Book2, the header of column B
  await waitFor(async () => /column B\b/i.test(await selection()), "column B to be selected");
  await key("p", "KeyP", 80, 2);
  await settle();
  await key("Enter", "Enter", 13, 0);
  await settle();
  await guard("graph in this tab", false, true);
  await shot("web-new-graph.png");
  await key("z", "KeyZ", 90, 2);
  await guard("undid new graph", false);
  // 7. Real file streams in Chrome's temporary, origin-private filesystem. Supply
  // only the two file choices. Save As must adopt the new handle for the next Save.
  await evaluate(`(async () => {
    const dir = await navigator.storage.getDirectory();
    window.__source = await dir.getFileHandle("Readout.opju", { create: true });
    window.__copy = await dir.getFileHandle("Saved.opju", { create: true });
    const stream = await window.__source.createWritable();
    await stream.write(window.__bytes);
    await stream.close();
    window.showSaveFilePicker = async () => window.__copy;
    window.__consumer({ files: [window.__source] });
  })()`);
  const selectBookCell = async (value) => {
    await waitFor(async () => (await selection()).includes("Folder1"), "the reopened overview");
    await openBook2();
    await settle();
    await click(384, 142, 1);
    await waitFor(async () => (await selection()).includes("Book2. Column A, row 1. " + value), "Book2 A1 = " + value);
  };
  await waitFor(() => evaluate('document.title.startsWith("Readout.opju")'), "the private project");
  await selectBookCell("80");
  for (const [value, copy] of [["218.125", true], ["193.5", false]]) {
    await key("Enter", "Enter", 13, 0);
    await cdp("Input.insertText", { text: value });
    await key("Enter", "Enter", 13, 0);
    await waitFor(isDirty, "the cell edit");
    if (copy) await saveAs();
    else await key("s", "KeyS", 83, 2);
    await waitFor(() => evaluate('document.title.startsWith("Saved.opju")'), "the saved file to close");
    const untouched = await evaluate(`(async () => {
      const file = await window.__source.getFile();
      const bytes = new Uint8Array(await file.arrayBuffer());
      return bytes.length === window.__bytes.length && bytes.every((v, i) => v === window.__bytes[i]);
    })()`);
    if (!untouched) problems.push("saving the copy changed the original file");
    await evaluate("window.__consumer({ files: [window.__copy] })");
    await selectBookCell(value);
  }
  console.log("File readback: Save As and Save preserved the original and reopened the edited copy");

  const violations = await evaluate("window.__violations");
  for (const v of violations) problems.push("content security policy violation: " + v);

  // No server and no prior cache. Both illustrations have to decode, even
  // when the larger one is too large to put directly in a CSS variable.
  if (!process.env.EXODUS_WEB_URL) {
    const file = join(profile, "Exodus.html");
    writeFileSync(file, standalone(dist));
    await cdp("Network.emulateNetworkConditions", { offline: true, latency: 0, downloadThroughput: 0, uploadThroughput: 0 });
    await navigate(pathToFileURL(file).href);
    await waitFor(() => evaluate('!!document.querySelector("#try:enabled")'), "the portable file to boot");
    const art = () => evaluate(`(async () => {
      const css = getComputedStyle(document.querySelector(".art")).backgroundImage;
      if (!css.startsWith('url("')) return null;
      const image = new Image();
      image.src = css.slice(5, -2);
      await image.decode();
      return image.naturalWidth ? image.src : null;
    })()`);
    const day = await art();
    await evaluate('document.getElementById("appearance").click()');
    const night = await art();
    if (!day || !night || day === night) problems.push("missing an offline opening illustration");
    await evaluate('document.getElementById("try").click()');
    await waitFor(async () => (await selection()).includes("Graph15"), "the embedded project");
    await key("s", "KeyS", 83, 0);
    await waitFor(async () => (await selection()).includes("AC, Y 0.6554340"), "the portable file's Source view");
    await settle();
    if (await inkOnCanvas() <= 8) problems.push("the portable workspace looks empty");
    for (const v of await evaluate("window.__violations")) problems.push("portable file policy violation: " + v);
    await shot("web-portable.png");
    console.log("Portable HTML: offline start, both appearances, example and Source checked");
  }

  console.log(`colours on the canvas: empty ${emptyColors}, project ${openColors}, with menu ${menuColors}`);
  console.log(`download path: ${same ? "same bytes" : "DIFFERENT"}; in-place path (stubbed showSaveFilePicker): ${inPlace ? "same bytes, closed once" : "FAILED"}`);
  ws.close();
  return { problems, log };
}

let result;
try {
  result = await main();
} catch (e) {
  console.error("web-check: " + (e.stack || e));
  for (const p of problems) console.error("  " + p);
  console.error("page log:\n  " + log.join("\n  "));
  cleanup();
  process.exit(1);
}
cleanup();
if (result.problems.length) {
  console.error("web-check FAILED:");
  for (const p of result.problems) console.error("  " + p);
  console.error("page log:\n  " + result.log.join("\n  "));
  process.exit(1);
}
console.log("web-check ok");
