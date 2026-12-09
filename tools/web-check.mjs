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
const types = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8", ".opju": "application/octet-stream", ".wasm": "application/wasm" };
const server = Bun.serve({
  port: 0,
  hostname: "127.0.0.1",
  fetch(req) {
    let path = new URL(req.url).pathname;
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
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && pending.has(msg.id)) {
      const { res, rej } = pending.get(msg.id);
      pending.delete(msg.id);
      msg.error ? rej(new Error(msg.error.message)) : res(msg.result);
      return;
    }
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
      pending.set(i, { res, rej });
      ws.send(JSON.stringify({ id: i, method, params, sessionId }));
    });

  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const cdp = (method, params) => send(method, params, sessionId);
  // Events of the page arrive with its sessionId; handled above without looking at it.
  await cdp("Runtime.enable");
  await cdp("Log.enable");
  await cdp("Page.enable");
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
  await cdp("Page.navigate", { url });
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
  await cdp("Page.navigate", { url });
  await waitFor(async () => (await evaluate(`!!navigator.serviceWorker.controller`)) && (await frames()) >= 1, "the page under the worker");
  await cdp("Network.enable");
  await cdp("Network.emulateNetworkConditions", { offline: true, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
  await cdp("Page.navigate", { url });
  await waitFor(async () => (await frames()) >= 1, "the first frame offline");
  await settle();
  await evaluate(`document.getElementById("try").click()`);
  await waitFor(() => evaluate(`document.body.classList.contains("open")`), "the example to open offline", 60000);
  await sleep(1500);
  const offlineColors = await inkOnCanvas();
  await shot("web-offline.png");
  if (!(offlineColors > emptyColors && offlineColors > 8)) problems.push(`offline: the canvas looks empty after the example (${offlineColors} colours)`);
  await cdp("Network.emulateNetworkConditions", { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
  await cdp("Page.navigate", { url });
  await waitFor(async () => !(await evaluate(`document.body.classList.contains("open")`)) && (await frames()) >= 1, "the page back online");
  console.log(`offline: the page booted from the worker, the example drew (${offlineColors} colours)`);

  // 1b. the example button opens the example in one click; then the page starts over
  await evaluate(`document.getElementById("try").click()`);
  await waitFor(() => evaluate(`document.body.classList.contains("open")`), "the example button to open the project", 60000);
  const tried = await evaluate("document.title");
  if (!tried.includes("example.opju")) problems.push("the example button did not open the example: " + tried);
  await cdp("Page.navigate", { url });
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
  await cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: 22, y: 17 });
  await cdp("Input.dispatchMouseEvent", { type: "mousePressed", x: 22, y: 17, button: "left", clickCount: 1 });
  await cdp("Input.dispatchMouseEvent", { type: "mouseReleased", x: 22, y: 17, button: "left", clickCount: 1 });
  await settle();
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
  await cdp("Page.navigate", { url });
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
        close: async () => { window.__lclosed++; },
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
  await click(851, 624, 2);
  await settle();
  await cdp("Input.insertText", { text: "81" });
  await key("Enter", "Enter", 13, 0);
  await settle();
  await shot("web-edited.png");
  await key("s", "KeyS", 83, 2);
  await waitFor(() => evaluate(`window.__lclosed > 0`), "the launched file's in-place write");
  // the edit must be in the written bytes: they differ from the file that was launched
  const launchSaved = await evaluate(`(() => {
    const got = window.__lwritten[0];
    window.__bytes = Uint8Array.from(atob(${JSON.stringify(b64)}), (c) => c.charCodeAt(0));
    return !!got && got.length > 0 && (got.length !== window.__bytes.length || got.some((v, i) => v !== window.__bytes[i]));
  })()`);
  if (!launchSaved) problems.push("Save did not write the edited project through the launched handle");
  console.log(`launch: opened "${launchTitle}", Save wrote ${launchSaved ? "through its handle" : "NOTHING"}`);

  const violations = await evaluate("window.__violations");
  for (const v of violations) problems.push("content security policy violation: " + v);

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
