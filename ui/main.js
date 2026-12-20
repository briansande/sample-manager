// The UI holds no domain logic: it calls core commands over IPC and renders the results.
const { invoke } = window.__TAURI__.core;
const { open } = window.__TAURI__.dialog;

const rootEl = document.getElementById("library-root");
const chooseBtn = document.getElementById("choose-root");
const rescanBtn = document.getElementById("rescan");
const statusEl = document.getElementById("status");
const samplesEl = document.getElementById("samples");
const emptyEl = document.getElementById("empty");

function showSettings(settings) {
  rootEl.textContent = settings.library_root ?? "not set";
  rescanBtn.disabled = settings.library_root == null;
}

function showSamples(rows) {
  const fragment = document.createDocumentFragment();
  for (const row of rows) {
    const tr = document.createElement("tr");
    const name = document.createElement("td");
    const path = document.createElement("td");
    name.textContent = row.name;
    path.textContent = row.path;
    tr.append(name, path);
    fragment.append(tr);
  }
  samplesEl.replaceChildren(fragment);
  emptyEl.hidden = rows.length > 0;
}

async function chooseRoot() {
  const path = await open({ directory: true, title: "Choose the Library Root" });
  if (typeof path !== "string") return;
  await invoke("set_library_root", { path });
  showSettings(await invoke("get_settings"));
}

async function rescan() {
  rescanBtn.disabled = chooseBtn.disabled = true;
  statusEl.textContent = "Scanning…";
  try {
    const summary = await invoke("rescan");
    showSamples(await invoke("list_samples"));
    statusEl.textContent = `${summary.samples_found.toLocaleString()} Samples found`;
  } catch (err) {
    statusEl.textContent = `Rescan failed: ${err}`;
  } finally {
    rescanBtn.disabled = chooseBtn.disabled = false;
  }
}

chooseBtn.addEventListener("click", () => chooseRoot().catch((err) => (statusEl.textContent = String(err))));
rescanBtn.addEventListener("click", rescan);

(async () => {
  showSettings(await invoke("get_settings"));
  showSamples(await invoke("list_samples"));
})().catch((err) => (statusEl.textContent = String(err)));
