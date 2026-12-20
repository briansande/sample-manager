// The UI holds no domain logic: it calls core commands over IPC and renders the results.
const { invoke, convertFileSrc } = window.__TAURI__.core;
const { open } = window.__TAURI__.dialog;

const rootEl = document.getElementById("library-root");
const chooseBtn = document.getElementById("choose-root");
const rescanBtn = document.getElementById("rescan");
const statusEl = document.getElementById("status");
const samplesEl = document.getElementById("samples");
const emptyEl = document.getElementById("empty");
const volumeEl = document.getElementById("volume");
const cacheLimitEl = document.getElementById("cache-limit");
const waveformEl = document.getElementById("waveform");
const markPackBtn = document.getElementById("mark-pack");
const player = document.getElementById("player");

const MB = 1024 * 1024;

// The Samples currently listed, and the index of the selected one (or -1).
let rows = [];
let selected = -1;
let libraryRoot = null;

function showSettings(settings) {
  rootEl.textContent = settings.library_root ?? "not set";
  rescanBtn.disabled = settings.library_root == null;
  cacheLimitEl.value = Math.round(settings.audio_cache_limit / MB);
  markPackBtn.disabled = settings.library_root == null;
  libraryRoot = settings.library_root;
  showPackFolders(settings.pack_folders);
  showSkipList(settings.skip_list);
  volumeEl.value = settings.preview_volume;
  player.volume = settings.preview_volume;
}

function showSamples(newRows) {
  rows = newRows;
  selected = -1;
  stop();
  showDetail(null);
  const fragment = document.createDocumentFragment();
  rows.forEach((row, index) => {
    const tr = document.createElement("tr");
    tr.dataset.index = index;
    const name = document.createElement("td");
    const pack = document.createElement("td");
    const path = document.createElement("td");
    name.textContent = row.name;
    if (row.version_count > 1) {
      const badge = document.createElement("span");
      badge.className = "badge";
      badge.textContent = `${row.version_count} Versions`;
      name.append(badge);
    }
    pack.textContent = row.pack;
    path.textContent = row.path;
    tr.append(name, pack, path);
    fragment.append(tr);
  });
  samplesEl.replaceChildren(fragment);
  emptyEl.hidden = rows.length > 0;
}

// --- Preview -------------------------------------------------------------

/** Select the Sample at `index`, show its detail and play it. */
function select(index) {
  if (index < 0 || index >= rows.length) return;
  samplesEl.children[selected]?.classList.remove("selected");
  selected = index;
  const tr = samplesEl.children[index];
  tr.classList.add("selected");
  tr.scrollIntoView({ block: "nearest" });
  const { id } = rows[index];
  play(id);
  drawWaveform([]);
  loadDetail(id);
}

/** Detail and waveform of a Sample's chosen Version. */
function loadDetail(id) {
  invoke("get_sample_detail", { id })
    .then((detail) => rows[selected]?.id === id && showDetail(detail))
    .catch((err) => (statusEl.textContent = String(err)));
  invoke("get_waveform", { id })
    .then((waveform) => rows[selected]?.id === id && drawWaveform(waveform.peaks))
    .catch((err) => (statusEl.textContent = String(err)));
}

/** Play a Sample from the start, cutting off whatever was playing. */
async function play(id) {
  stop();
  try {
    const file = await invoke("preview_file", { id });
    if (rows[selected]?.id !== id) return; // the selection moved on meanwhile
    player.src = convertFileSrc(file);
    await player.play();
  } catch (err) {
    if (err?.name !== "AbortError") statusEl.textContent = `Can't play: ${err}`;
  }
}

function stop() {
  player.pause();
  if (player.src) player.currentTime = 0;
}

/** Space: stop the current Sample if it is playing, otherwise play it again. */
function replayOrStop() {
  if (selected < 0) return;
  if (!player.paused) {
    stop();
  } else {
    player.currentTime = 0;
    player.play().catch(() => {});
  }
}

samplesEl.addEventListener("click", (event) => {
  const tr = event.target.closest("tr");
  if (tr) select(Number(tr.dataset.index));
});

document.addEventListener("keydown", (event) => {
  const target = event.target;
  const typing = target.matches?.("input:not([type=range]), textarea, select");
  if (typing) return;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    if (target === volumeEl) return; // arrows adjust the focused volume slider
    event.preventDefault();
    const step = event.key === "ArrowDown" ? 1 : -1;
    const next = selected < 0 ? 0 : Math.min(Math.max(selected + step, 0), rows.length - 1);
    if (next !== selected) select(next); // at either end of the list, stay quiet
  } else if (event.key === " ") {
    event.preventDefault(); // don't scroll, and don't press a focused button
    replayOrStop();
  }
});

volumeEl.addEventListener("input", () => (player.volume = Number(volumeEl.value)));
volumeEl.addEventListener("change", () =>
  invoke("set_preview_volume", { volume: Number(volumeEl.value) }).catch((err) => (statusEl.textContent = String(err))),
);

cacheLimitEl.addEventListener("change", async () => {
  const mb = Math.max(0, Math.round(Number(cacheLimitEl.value) || 0));
  try {
    await invoke("set_audio_cache_limit", { bytes: mb * MB });
    showSettings(await invoke("get_settings"));
  } catch (err) {
    statusEl.textContent = String(err);
  }
});

// --- Detail panel ----------------------------------------------------------

function showDetail(detail) {
  document.getElementById("detail-none").hidden = detail != null;
  document.getElementById("detail").hidden = detail == null;
  if (detail == null) return;
  const audio = detail.audio;
  const unknown = "unknown";
  const set = (id, text) => (document.getElementById(id).textContent = text);
  set("detail-name", detail.name);
  set("detail-pack", detail.pack);
  set("detail-length", audio ? formatLength(audio.length_seconds) : unknown);
  set("detail-channels", audio ? formatChannels(audio.channels) : unknown);
  set("detail-bits", audio ? `${audio.bits_per_sample}-bit` : unknown);
  set("detail-rate", audio ? `${(audio.sample_rate / 1000).toLocaleString()} kHz` : unknown);
  set("detail-size", formatSize(detail.file_size));
  set("detail-path", detail.original_path);
  drawWaveform(shownPeaks); // the canvas had no size while the panel was hidden
  showVersions(detail);
}

// The peaks drawn last, redrawn when the detail panel appears.
let shownPeaks = [];

/** Draw a waveform's peaks across the canvas; no peaks leaves it blank. */
function drawWaveform(peaks) {
  shownPeaks = peaks;
  const scale = window.devicePixelRatio || 1;
  const width = Math.round(waveformEl.clientWidth * scale);
  const height = Math.round(waveformEl.clientHeight * scale);
  waveformEl.width = width;
  waveformEl.height = height;
  const ctx = waveformEl.getContext("2d");
  ctx.clearRect(0, 0, width, height);
  if (peaks.length === 0 || width === 0) return;
  ctx.fillStyle = getComputedStyle(waveformEl).color;
  const mid = height / 2;
  const step = width / peaks.length;
  peaks.forEach(({ min, max }, i) => {
    const top = mid - max * mid;
    const bar = Math.max((max - min) * mid, scale); // silence still shows a line
    ctx.fillRect(i * step, top, Math.max(step, scale), bar);
  });
}

/** The Version picker: shown only when a Sample has more than one Version. */
function showVersions(detail) {
  const fieldset = document.getElementById("versions");
  fieldset.hidden = detail.versions.length < 2;
  const list = document.getElementById("version-list");
  list.replaceChildren(
    ...detail.versions.map((version) => {
      const label = document.createElement("label");
      const radio = document.createElement("input");
      radio.type = "radio";
      radio.name = "version";
      radio.checked = version.chosen;
      radio.addEventListener("change", () => {
        radio.blur(); // so the arrow keys go back to moving through the list
        chooseVersion(detail.id, version.path);
      });
      const audio = version.audio;
      const facts = audio ? `${audio.bits_per_sample}-bit, ${(audio.sample_rate / 1000).toLocaleString()} kHz` : "unknown format";
      const path = document.createElement("span");
      path.className = "path";
      path.textContent = version.path;
      label.append(radio, ` ${version.pack}: ${facts}, ${formatSize(version.file_size)}`, path);
      return label;
    }),
  );
}

async function chooseVersion(id, path) {
  try {
    await invoke("choose_version", { id, path });
    const row = rows.find((r) => r.id === id);
    if (row) {
      row.path = path;
      samplesEl.children[rows.indexOf(row)].lastElementChild.textContent = path;
    }
    if (rows[selected]?.id === id) {
      loadDetail(id);
      play(id);
    }
  } catch (err) {
    statusEl.textContent = String(err);
  }
}

function formatLength(seconds) {
  if (seconds < 60) return `${seconds.toFixed(2)} s`;
  const m = Math.floor(seconds / 60);
  return `${m}:${(seconds - m * 60).toFixed(1).padStart(4, "0")}`;
}

function formatChannels(channels) {
  return channels === 1 ? "Mono" : channels === 2 ? "Stereo" : `${channels} channels`;
}

function formatSize(bytes) {
  if (bytes < 1024) return `${bytes} bytes`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

// --- Library Root and Rescan -------------------------------------------------

async function chooseRoot() {
  const path = await open({ directory: true, title: "Choose the Library Root" });
  if (typeof path !== "string") return;
  await invoke("set_library_root", { path });
  showSettings(await invoke("get_settings"));
}

async function rescan() {
  rescanBtn.disabled = chooseBtn.disabled = true;
  statusEl.textContent = "Scanning…";
  scanProgressEl.textContent = "";
  try {
    const summary = await invoke("rescan");
    showSamples(await invoke("list_samples"));
    statusEl.textContent = `${summary.samples_found.toLocaleString()} Samples found`;
  } catch (err) {
    statusEl.textContent = `Rescan failed: ${err}`;
  } finally {
    scanProgressEl.textContent = "";
    rescanBtn.disabled = chooseBtn.disabled = false;
  }
}

// --- Rescan progress -----------------------------------------------------------
// The scan runs in the background: the list stays browsable meanwhile.

const scanProgressEl = document.getElementById("scan-progress");

function describeScanProgress(p) {
  const n = (x) => x.toLocaleString();
  switch (p.stage) {
    case "finding":
      return `${n(p.wavs_found)} WAVs found in ${n(p.folders_searched)} folders`;
    case "reading":
      return `Reading WAV headers: ${n(p.headers_read)} of ${n(p.headers_to_read)}`;
    case "saving":
      return `Saving ${n(p.samples_found)} Samples`;
    default:
      return "";
  }
}

window.__TAURI__.event.listen("scan-progress", (event) => {
  if (rescanBtn.disabled) scanProgressEl.textContent = describeScanProgress(event.payload);
});

// --- Skip list -------------------------------------------------------------------

const skipListEl = document.getElementById("skip-list");

function showSkipList(entries) {
  skipListEl.value = entries.join("\n");
}

async function saveSkipList() {
  await invoke("set_skip_list", { entries: skipListEl.value.split("\n") });
  showSettings(await invoke("get_settings"));
  statusEl.textContent = "Skipped folders saved. Rescan to apply.";
}

document
  .getElementById("save-skip-list")
  .addEventListener("click", () => saveSkipList().catch((err) => (statusEl.textContent = String(err))));

// --- Folders marked as Packs ---------------------------------------------------

function showPackFolders(folders) {
  document.getElementById("pack-folders-section").hidden = folders.length === 0;
  document.getElementById("pack-folders").replaceChildren(
    ...folders.map((folder) => {
      const li = document.createElement("li");
      const unmark = document.createElement("button");
      unmark.type = "button";
      unmark.title = "Unmark as Pack";
      unmark.textContent = "×";
      unmark.addEventListener("click", () => unmarkPack(folder).catch((err) => (statusEl.textContent = String(err))));
      li.append(folder, unmark);
      return li;
    }),
  );
}

async function markPack() {
  const path = await open({ directory: true, title: "Choose a folder to mark as a Pack", defaultPath: libraryRoot });
  if (typeof path !== "string") return;
  await invoke("mark_pack", { path });
  showSettings(await invoke("get_settings"));
  statusEl.textContent = "Marked as a Pack. Rescan to apply.";
}

async function unmarkPack(folder) {
  await invoke("unmark_pack", { path: folder });
  showSettings(await invoke("get_settings"));
  statusEl.textContent = "Unmarked. Rescan to apply.";
}

markPackBtn.addEventListener("click", () => markPack().catch((err) => (statusEl.textContent = String(err))));
chooseBtn.addEventListener("click", () => chooseRoot().catch((err) => (statusEl.textContent = String(err))));
rescanBtn.addEventListener("click", rescan);

(async () => {
  showSettings(await invoke("get_settings"));
  showSamples(await invoke("list_samples"));
})().catch((err) => (statusEl.textContent = String(err)));
