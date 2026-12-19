// Render local documents through Chrome's private DevTools pipe. No npm dependencies.
import { spawn } from "node:child_process";
import { once } from "node:events";
import { writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const work = process.argv[2];
const chrome = spawn(process.env.CHROME_BIN || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", [
  "--headless", "--remote-debugging-pipe", "--no-proxy-server", "--disable-sync",
  "--disable-background-networking", "--no-first-run", "--no-default-browser-check",
  "--host-resolver-rules=MAP * ~NOTFOUND", "--hide-scrollbars",
  "--user-data-dir=" + join(work, "profile"), "about:blank",
], { stdio: ["ignore", "ignore", "inherit", "pipe", "pipe"] });

let sequence = 0;
let buffer = "";
const pending = new Map();
const closed = once(chrome, "close");
chrome.stdio[4].setEncoding("utf8").on("data", chunk => {
  buffer += chunk;
  let end;
  while ((end = buffer.indexOf("\0")) >= 0) {
    const msg = JSON.parse(buffer.slice(0, end));
    buffer = buffer.slice(end + 1);
    if (pending.has(msg.id)) {
      const { resolve, reject } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) reject(Error(msg.error.message));
      else resolve(msg.result);
    }
  }
});
chrome.once("exit", () => {
  for (const { reject } of pending.values()) reject(Error("Chrome exited during rendering"));
});
function call(method, params = {}, sessionId) {
  const id = ++sequence;
  return new Promise((resolve, reject) => {
    pending.set(id, { resolve, reject });
    chrome.stdio[3].write(JSON.stringify({ id, method, params, sessionId }) + "\0");
  });
}

const timeout = setTimeout(() => chrome.kill("SIGKILL"), 90000);
try {
  for (const [page, width, height, output, source] of [
    ["icon-render", 512, 512, "icon-1024"], ["arch-render", 1200, 540, "architecture"],
    ["banner", 1280, 380], ["banner-dark", 1280, 380], ["banner-zh", 1280, 380],
    ["social-preview", 1280, 640], ["dmg-background", 660, 400],
    ...["claude", "codex", "agy", "pi", "omp", "opencode", "cursor", "other"].map(id => [
      id, 32, 32, "agent-" + id, resolve("mac/agent-icons", id + ".svg"),
    ]),
  ]) {
    const { targetId } = await call("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await call("Target.attachToTarget", { targetId, flatten: true });
    const send = (method, params) => call(method, params, sessionId);
    await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
    await send("Emulation.setDefaultBackgroundColorOverride", { color: { r: 0, g: 0, b: 0, a: 0 } });
    let url = pathToFileURL(resolve("docs/assets/src", page + ".html")).href;
    if (source) {
      const document = join(work, "agent-" + page + ".html");
      await writeFile(document, '<!doctype html><body style="margin:0"><img width="32" height="32" src="' + pathToFileURL(source).href + '">');
      url = pathToFileURL(document).href;
    }
    await send("Page.navigate", { url });
    // Wait for the new document, its fonts and every referenced SVG before sampling.
    while (true) {
      const { result } = await send("Runtime.evaluate", { expression: "document.readyState === 'complete' && location.href === " + JSON.stringify(url) });
      if (result.value) break;
      await new Promise(resolve => setTimeout(resolve, 25));
    }
    const ready = await send("Runtime.evaluate", {
      expression: "Promise.all([document.fonts.ready, ...Array.from(document.images, img => img.decode())]).then(() => true)",
      awaitPromise: true,
    });
    if (ready.result.value !== true) throw Error("Artwork did not load for " + page);
    const { data } = await send("Page.captureScreenshot", { format: "png", fromSurface: true });
    const bytes = Buffer.from(data, "base64");
    if (bytes.readUInt32BE(16) !== width * 2 || bytes.readUInt32BE(20) !== height * 2)
      throw Error("Unexpected screenshot dimensions for " + page);
    await writeFile(join(work, (output || page) + ".png"), bytes);
    await call("Target.closeTarget", { targetId });
  }
} finally {
  chrome.kill();
  await closed;
  clearTimeout(timeout);
}
