// bun tools/web-single.mjs    after tools/build-web.sh
// One portable HTML document, built outside the hosted site. A file: URL
// cannot rely on importing adjacent modules or installing a service worker.
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

function replace(text, from, to) {
  const pos = text.indexOf(from);
  if (pos < 0 || text.lastIndexOf(from) !== pos) throw new Error("Expected one " + from);
  return text.slice(0, pos) + to + text.slice(pos + from.length);
}

function digest(text) {
  return "'sha256-" + createHash("sha256").update(text).digest("base64") + "'";
}

export function standalone(dist) {
  // The parser normalizes line endings before checking the policy hashes.
  const source = (name) => readFileSync(join(dist, name), "utf8").replace(/\r\n?/g, "\n");
  const png = (name) => "data:image/png;base64," + readFileSync(join(dist, name), "base64");
  const payload = (name) => {
    const data = source(name).match(/^export default "([A-Za-z0-9+/]+=*)";\s*$/);
    if (!data) throw new Error("Missing packaged bytes in " + name);
    return data[1];
  };

  let html = source("index.html");
  html = replace(html, '<link rel="manifest" href="manifest.webmanifest">\n', "");
  html = replace(html, '<link rel="apple-touch-icon" href="apple-touch-icon.png">\n', "");
  html = replace(html, "Once Exodus finishes caching, you can open local projects and try the example offline.",
    "This file includes Exodus and the example. Both work offline.");
  for (const size of [192, 512]) {
    const name = "icon-" + size + ".png";
    html = replace(html, '"' + name + '"', '"' + png(name) + '"');
  }

  // The guide link and Try Example share a single copy of the project.
  const data = "data:application/octet-stream;base64," + payload("example-data.js");
  html = replace(html, 'href="example.opju"', 'href="' + data + '"');
  let js = replace(source("exodus.js"), 'import wasmBase64 from "./exodus-wasm.js";',
    'const wasmBase64 = "' + payload("exodus-wasm.js") + '";');
  js = replace(js, 'const { default: b64 } = await import("./example-data.js");',
    'const b64 = document.getElementById("download-example").getAttribute("href").split(",")[1];');
  let css = source("exodus.css");
  // Multi-megabyte data URLs can exceed a browser's limit for CSS
  // variables. Keep the same theme rules with short, local object URLs.
  const art = ["light", "dark"].map((theme) => {
    const name = theme + ".png";
    css = css.replaceAll(`url("${name}")`, `var(--image-${theme})`);
    return `["${theme}", "${readFileSync(join(dist, name), "base64")}"]`;
  });
  js = `for (const [theme, data] of [${art.join(",")}]) {
  const bytes = Uint8Array.fromBase64
    ? Uint8Array.fromBase64(data)
    : Uint8Array.from(atob(data), c => c.charCodeAt(0));
  const image = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
  document.documentElement.style.setProperty("--image-" + theme, "url(" + image + ")");
}
` + js;

  if (/<\/script/i.test(js) || /<\/style/i.test(css)) throw new Error("Unexpected HTML end tag");
  // Allow exactly the generated code and stylesheet. No network connections,
  // remote modules, inline event handlers, remote fonts or extra styles.
  const policy = `default-src 'none'; script-src ${digest(js)} 'wasm-unsafe-eval'; style-src ${digest(css)}; img-src blob: data:; connect-src 'none'; base-uri 'none'; form-action 'none'`;
  html = replace(html, '<meta charset="utf-8">', `<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="${policy}">
<meta name="referrer" content="no-referrer">`);
  html = replace(html, '<link rel="stylesheet" href="exodus.css">', `<style>${css}</style>`);
  return replace(html, '<script type="module" src="exodus.js"></script>', `<script type="module">${js}</script>`);
}

if (import.meta.main) {
  const root = resolve(import.meta.dir, "..");
  const body = standalone(join(root, "web", "dist"));
  mkdirSync(join(root, "target"), { recursive: true });
  const path = join(root, "target", "Exodus.html");
  writeFileSync(path, body);
  console.log(`${path} (${Buffer.byteLength(body)} bytes)`);
}
