// Launch the built desktop app and run JavaScript expressions inside its page,
// printing each result. See docs/agents/running-the-app.md.
//
//   node scripts/drive-app.mjs [--real-data] [--keep-open]
//     [--fake-library | --library <folder>] [--fake-card] [--data <folder>] "<expr>" ["<expr>" ...]
//
// Each expression runs in the app's page (promises are awaited) and its result
// is printed as JSON. Expressions run in order in the same page, so later ones
// see what earlier ones did.
//
// --library sets the Library Root to <folder> and waits for a Rescan before
// the first expression; --fake-library does the same with a fresh fake
// Library from scripts/make-library.mjs, deleted afterwards. --fake-card adds a
// fresh fake M8 Card (a folder) to the drives the app lists, as volume
// "FAKE-CARD"; its path is printed, and it is deleted afterwards. --data keeps
// the throwaway Catalog and its Documents folder in <folder>, to open the app
// on them again in a later run.

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { makeCard, makeLibrary } from "./make-library.mjs";

// A free port for WebView2's debugger, so several copies can be driven at once.
const PORT = await new Promise((resolve, reject) => {
  const server = createServer();
  server.on("error", reject);
  server.listen(0, "127.0.0.1", () => {
    const { port } = server.address();
    server.close(() => resolve(port));
  });
});
const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const exe = join(repo, "target", "debug", "sample_library_app.exe");

const args = process.argv.slice(2);
const realData = args.includes("--real-data");
const keepOpen = args.includes("--keep-open");
const fakeLibrary = args.includes("--fake-library");
const fakeCard = args.includes("--fake-card");
const libraryAt = args.indexOf("--library");
let library = libraryAt >= 0 ? args[libraryAt + 1] : null;
const dataAt = args.indexOf("--data");
const keptData = dataAt >= 0 ? args[dataAt + 1] : null;
const expressions = args.filter(
  (a, i) => !a.startsWith("--") && !(libraryAt >= 0 && i === libraryAt + 1) && !(dataAt >= 0 && i === dataAt + 1),
);

if (dataAt >= 0 && (!keptData || realData)) {
  console.error("--data needs a folder of your own, and no --real-data.");
  process.exit(1);
}
if ((library || fakeLibrary) && realData) {
  console.error("--library and --fake-library would change the user's own Library Root; drop --real-data.");
  process.exit(1);
}
if (libraryAt >= 0 && !library) {
  console.error("--library needs a folder.");
  process.exit(1);
}
const fakeDir = fakeLibrary ? mkdtempSync(join(tmpdir(), "sample-library-fake-")) : null;
if (fakeDir) {
  makeLibrary(fakeDir);
  library = fakeDir;
}

if (!existsSync(exe)) {
  console.error(`App not built: ${exe}\nRun: cargo build -p sample_library_app`);
  process.exit(1);
}

const dataDir = realData ? null : (keptData ?? mkdtempSync(join(tmpdir(), "sample-library-data-")));
const env = { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` };
if (dataDir) env.SAMPLE_LIBRARY_DATA_DIR = dataDir;
const cardDir = fakeCard ? mkdtempSync(join(tmpdir(), "sample-library-card-")) : null;
if (cardDir) {
  makeCard(cardDir);
  env.SAMPLE_LIBRARY_FAKE_CARD = cardDir;
  console.log(`> (fake Card at ${cardDir})`);
}
const app = spawn(exe, [], { env, stdio: "ignore" });

async function pageSocketUrl() {
  for (let attempt = 0; attempt < 60; attempt++) {
    try {
      const pages = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
      const page = pages.find((p) => p.type === "page");
      if (page) return page.webSocketDebuggerUrl;
    } catch {
      // not listening yet
    }
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error(`app page did not appear on port ${PORT} within 30 s`);
}

async function waitForUi(evaluate) {
  for (let attempt = 0; attempt < 60; attempt++) {
    if (await evaluate(`document.readyState === "complete" && !!window.__TAURI__`)) return;
    await new Promise((r) => setTimeout(r, 250));
  }
  throw new Error("app page never finished loading");
}

function connect(url) {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(url);
    const pending = new Map();
    let nextId = 0;
    socket.onmessage = (m) => {
      const msg = JSON.parse(m.data);
      pending.get(msg.id)?.(msg);
      pending.delete(msg.id);
    };
    socket.onerror = reject;
    socket.onopen = () =>
      resolve({
        socket,
        evaluate: (expression) =>
          new Promise((done) => {
            const id = ++nextId;
            pending.set(id, (msg) => {
              const r = msg.result;
              if (r?.exceptionDetails) done({ error: r.exceptionDetails.exception?.description ?? r.exceptionDetails.text });
              else done(r?.result?.value);
            });
            socket.send(
              JSON.stringify({ id, method: "Runtime.evaluate", params: { expression, awaitPromise: true, returnByValue: true } }),
            );
          }),
      });
  });
}

let exitCode = 0;
try {
  const { socket, evaluate } = await connect(await pageSocketUrl());
  await waitForUi(evaluate);
  if (library) {
    // Set the root as the folder picker would, then Rescan and wait for it.
    const status = await evaluate(`(async () => {
      await window.__TAURI__.core.invoke("set_library_root", { path: ${JSON.stringify(library)} });
      showSettings(await window.__TAURI__.core.invoke("get_settings"));
      document.getElementById("rescan").click();
      await new Promise((r) => { const t = setInterval(() => { if (!rescanBtn.disabled) { clearInterval(t); r(); } }, 200); });
      return document.getElementById("status").textContent;
    })()`);
    console.log(`> (Library Root ${library}, Rescan)\n${JSON.stringify(status)}`);
  }
  for (const expression of expressions) {
    const result = await evaluate(expression);
    console.log(`> ${expression}\n${JSON.stringify(result, null, 2)}`);
  }
  socket.close();
} catch (err) {
  console.error(err);
  exitCode = 1;
} finally {
  if (keepOpen) {
    console.log(`App left running (pid ${app.pid}).`);
    app.unref();
  } else {
    app.kill();
    if (dataDir && !keptData) setTimeout(() => rmSync(dataDir, { recursive: true, force: true }), 1000);
    if (fakeDir) setTimeout(() => rmSync(fakeDir, { recursive: true, force: true }), 1000);
    if (cardDir) setTimeout(() => rmSync(cardDir, { recursive: true, force: true }), 1000);
  }
}
process.exitCode = exitCode;
