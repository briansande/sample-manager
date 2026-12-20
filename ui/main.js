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
// The table row of each listed Sample, by index in `rows`.
let rowEls = [];
// The Multisamples, from `list_multisamples`, and which of them are expanded.
let multisamples = [];
const expanded = new Set();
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
  rowEls = rows.map((row, index) => sampleRow(row, index));
  samplesEl.replaceChildren(libraryFragment());
  emptyEl.hidden = rows.length > 0;
}

/** The table row of one Sample. */
function sampleRow(row, index) {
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
  tr.append(checkCell(row.id), name, pack, path);
  return tr;
}

/**
 * Every listed Sample's row, in list order, except that a Multisample's notes
 * are replaced by one row for the Multisample at the place of its first note,
 * followed by its notes in pitch order, hidden until it is expanded.
 */
function libraryFragment() {
  const indexById = new Map(rows.map((row, index) => [row.id, index]));
  const multisampleOf = new Map();
  for (const multisample of multisamples) {
    for (const note of multisample.notes) multisampleOf.set(note.sample_id, multisample);
  }
  const fragment = document.createDocumentFragment();
  const shown = new Set();
  rows.forEach((row, index) => {
    const multisample = multisampleOf.get(row.id);
    if (!multisample) {
      fragment.append(rowEls[index]);
      return;
    }
    if (shown.has(multisample.id)) return;
    shown.add(multisample.id);
    const notes = multisample.notes.filter((note) => indexById.has(note.sample_id));
    fragment.append(multisampleRow(multisample, notes, indexById));
    for (const note of notes) {
      const tr = rowEls[indexById.get(note.sample_id)];
      tr.classList.add("note");
      tr.dataset.multisample = multisample.id;
      tr.hidden = !expanded.has(multisample.id);
      const noteName = document.createElement("span");
      noteName.className = "note-name";
      noteName.textContent = note.note;
      tr.firstElementChild.prepend(noteName);
      fragment.append(tr);
    }
  });
  return fragment;
}

/** The collapsible row standing for a Multisample. */
function multisampleRow(multisample, notes, indexById) {
  const tr = document.createElement("tr");
  tr.className = "multisample";
  tr.dataset.multisample = multisample.id;
  tr.setAttribute("aria-expanded", expanded.has(multisample.id));
  // Selecting the row auditions the note nearest the middle of the keyboard.
  const middle = notes.reduce((best, note) =>
    Math.abs(note.pitch - 60) < Math.abs(best.pitch - 60) ? note : best,
  );
  tr.dataset.index = indexById.get(middle.sample_id);
  const name = document.createElement("td");
  const pack = document.createElement("td");
  const path = document.createElement("td");
  const toggle = document.createElement("span");
  toggle.className = "toggle";
  const badge = document.createElement("span");
  badge.className = "badge";
  badge.textContent = `Multisample, ${notes.length} notes`;
  name.append(toggle, multisample.name, badge);
  pack.textContent = multisample.pack;
  path.textContent = multisample.id.slice(0, multisample.id.lastIndexOf("/") + 1);
  const check = document.createElement("td"); // notes are checked one by one
  check.className = "check";
  tr.append(check, name, pack, path);
  return tr;
}

/** Show or hide a Multisample's notes. */
function setExpanded(multisampleTr, open) {
  const id = multisampleTr.dataset.multisample;
  if (open) expanded.add(id);
  else expanded.delete(id);
  multisampleTr.setAttribute("aria-expanded", open);
  for (let tr = multisampleTr.nextElementSibling; tr?.classList.contains("note") && tr.dataset.multisample === id; tr = tr.nextElementSibling) {
    tr.hidden = !open;
  }
}

/** The rows the arrow keys move through: every row not hidden in a collapsed Multisample. */
function visibleRows() {
  return [...samplesEl.children].filter((tr) => !tr.hidden);
}

// --- Preview -------------------------------------------------------------

/**
 * Select a row: show the detail of its Sample and play it. A Multisample's row
 * plays one of its notes.
 */
function selectRow(tr) {
  const index = Number(tr.dataset.index);
  if (index < 0 || index >= rows.length) return;
  samplesEl.querySelector("tr.selected")?.classList.remove("selected");
  selected = index;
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
  if (event.target.matches("input[type=checkbox]")) return; // checking doesn't select
  const tr = event.target.closest("tr");
  if (!tr) return;
  if (tr.classList.contains("multisample") && (event.target.closest(".toggle") || tr.classList.contains("selected"))) {
    setExpanded(tr, tr.getAttribute("aria-expanded") !== "true");
  }
  selectRow(tr);
});

document.addEventListener("keydown", (event) => {
  const target = event.target;
  const typing = target.matches?.("input:not([type=range]), textarea, select");
  if (typing) return;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    if (target === volumeEl) return; // arrows adjust the focused volume slider
    event.preventDefault();
    const visible = visibleRows();
    const current = visible.indexOf(samplesEl.querySelector("tr.selected"));
    const step = event.key === "ArrowDown" ? 1 : -1;
    const next = current < 0 ? 0 : Math.min(Math.max(current + step, 0), visible.length - 1);
    if (visible[next] && next !== current) selectRow(visible[next]); // at either end of the list, stay quiet
  } else if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
    // Right expands the selected Multisample; left collapses it, or from one of
    // its notes goes back to it.
    const tr = samplesEl.querySelector("tr.selected");
    if (!tr?.dataset.multisample) return;
    event.preventDefault();
    const open = event.key === "ArrowRight";
    const header = tr.classList.contains("multisample")
      ? tr
      : samplesEl.querySelector(`tr.multisample[data-multisample="${CSS.escape(tr.dataset.multisample)}"]`);
    if (header !== tr && !open) selectRow(header);
    setExpanded(header, open);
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
      rowEls[rows.indexOf(row)].lastElementChild.textContent = path;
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
    multisamples = await invoke("list_multisamples");
    showSamples(await invoke("list_samples"));
    await afterRescan();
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

// --- Checking ------------------------------------------------------------------
// The core holds the checks; the UI mirrors their identities to draw the boxes.

const checkSummaryEl = document.getElementById("check-summary");
const clearChecksBtn = document.getElementById("clear-checks");
let checked = new Set();

/** The checkbox cell at the start of a Sample row. */
function checkCell(id) {
  const td = document.createElement("td");
  td.className = "check";
  const box = document.createElement("input");
  box.type = "checkbox";
  box.dataset.id = id;
  box.checked = checked.has(id);
  box.setAttribute("aria-label", "Check");
  box.addEventListener("change", () => {
    box.blur(); // so the arrow keys go back to moving through the list
    setChecked([id], box.checked).catch(showError);
  });
  td.append(box);
  return td;
}

async function setChecked(ids, on) {
  await invoke(on ? "check_samples" : "uncheck_samples", { ids });
  await refreshChecks();
}

/** Reload the checks from the core and redraw the boxes and the summary. */
async function refreshChecks() {
  checked = new Set(await invoke("checked_samples"));
  for (const box of samplesEl.querySelectorAll("input[type=checkbox]")) {
    box.checked = checked.has(box.dataset.id);
  }
  const summary = await invoke("check_summary");
  checkSummaryEl.textContent =
    summary.count === 0
      ? "Nothing checked"
      : `${summary.count.toLocaleString()} checked, ${formatSize(summary.total_size)}`;
  clearChecksBtn.disabled = summary.count === 0;
  addToCrateBtn.disabled = summary.count === 0 || crates.length === 0;
  removeFromCrateBtn.disabled = summary.count === 0;
}

clearChecksBtn.addEventListener("click", () =>
  invoke("clear_checks").then(refreshChecks).catch(showError),
);

// --- Crates --------------------------------------------------------------------

const crateListEl = document.getElementById("crate-list");
const crateViewEl = document.getElementById("crate-view");
const showLibraryBtn = document.getElementById("show-library");
const addToCrateTarget = document.getElementById("add-to-crate-target");
const addToCrateBtn = document.getElementById("add-to-crate");
const removeFromCrateBtn = document.getElementById("remove-from-crate");
const deleteCrateBtn = document.getElementById("delete-crate");
const libraryEmptyText = emptyEl.textContent;

let crates = [];
// The id of the Crate being viewed, or null for the Library view.
let currentCrate = null;

function showError(err) {
  statusEl.textContent = String(err);
}

async function loadChecksAndCrates() {
  await refreshCrates();
  await refreshChecks();
}

/** After a Rescan the Library view is shown; checks and Crates may have changed. */
async function afterRescan() {
  currentCrate = null;
  crateViewEl.hidden = true;
  emptyEl.textContent = libraryEmptyText;
  emptyEl.hidden = rows.length > 0;
  await loadChecksAndCrates();
}

/** Reload the Crate list in the side panel and the "Add checked to" picker. */
async function refreshCrates() {
  crates = await invoke("list_crates");
  showLibraryBtn.classList.toggle("current", currentCrate == null);
  crateListEl.replaceChildren(
    ...crates.map((c) => {
      const li = document.createElement("li");
      const button = document.createElement("button");
      button.type = "button";
      button.className = "crate-link";
      button.classList.toggle("current", c.id === currentCrate);
      button.dataset.crateId = c.id;
      button.textContent = c.name;
      const count = document.createElement("span");
      count.className = "count";
      count.textContent = c.sample_count;
      button.append(count);
      button.addEventListener("click", () => showCrate(c.id).catch(showError));
      li.append(button);
      return li;
    }),
  );
  const keep = addToCrateTarget.value;
  addToCrateTarget.replaceChildren(
    ...crates.map((c) => {
      const option = document.createElement("option");
      option.value = c.id;
      option.textContent = c.name;
      return option;
    }),
  );
  if (crates.some((c) => String(c.id) === keep)) addToCrateTarget.value = keep;
  if (currentCrate != null) addToCrateTarget.value = String(currentCrate);
  addToCrateTarget.disabled = crates.length === 0;
  addToCrateBtn.disabled = checked.size === 0 || crates.length === 0;
}

/** The Library view: every Sample. */
async function showLibrary() {
  currentCrate = null;
  crateViewEl.hidden = true;
  showSamples(await invoke("list_samples"));
  emptyEl.textContent = libraryEmptyText;
  emptyEl.hidden = rows.length > 0;
  await refreshCrates();
}

/**
 * The Crate view: the Crate's Samples in the same list as the Library, so they
 * are auditioned the same way; members missing from the Library are listed apart.
 */
async function showCrate(id) {
  const members = await invoke("crate_samples", { crateId: id });
  const crate = crates.find((c) => c.id === id);
  currentCrate = id;
  crateViewEl.hidden = false;
  document.getElementById("crate-name").textContent = crate?.name ?? "";
  document.getElementById("rename-crate-name").value = crate?.name ?? "";
  resetDeleteButton();
  showSamples(members.filter((m) => m.sample).map((m) => m.sample));
  emptyEl.textContent = "This Crate is empty. Check Samples in the Library, then add them here.";
  emptyEl.hidden = members.length > 0;
  const missing = members.filter((m) => !m.sample);
  document.getElementById("crate-missing").hidden = missing.length === 0;
  document.getElementById("crate-missing-list").replaceChildren(
    ...missing.map((m) => {
      const li = document.createElement("li");
      const remove = document.createElement("button");
      remove.type = "button";
      remove.textContent = "Remove";
      remove.addEventListener("click", () =>
        invoke("remove_from_crate", { crateId: id, ids: [m.id] })
          .then(() => showCrate(id))
          .catch(showError),
      );
      li.append(m.id, " ", remove);
      return li;
    }),
  );
  await refreshCrates();
}

document.getElementById("new-crate").addEventListener("submit", async (event) => {
  event.preventDefault();
  const input = document.getElementById("new-crate-name");
  try {
    const crate = await invoke("create_crate", { name: input.value });
    input.value = "";
    input.blur();
    await refreshCrates();
    addToCrateTarget.value = String(crate.id);
  } catch (err) {
    showError(err);
  }
});

document.getElementById("rename-crate").addEventListener("submit", async (event) => {
  event.preventDefault();
  const input = document.getElementById("rename-crate-name");
  try {
    await invoke("rename_crate", { crateId: currentCrate, name: input.value });
    input.blur();
    await refreshCrates();
    await showCrate(currentCrate);
  } catch (err) {
    showError(err);
  }
});

// Deleting asks for a second click, so one slip can't lose a Crate.
function resetDeleteButton() {
  deleteCrateBtn.textContent = "Delete Crate";
  delete deleteCrateBtn.dataset.armed;
}

deleteCrateBtn.addEventListener("click", async () => {
  if (!deleteCrateBtn.dataset.armed) {
    deleteCrateBtn.textContent = "Click again to delete this Crate";
    deleteCrateBtn.dataset.armed = "true";
    return;
  }
  try {
    await invoke("delete_crate", { crateId: currentCrate });
    await showLibrary();
    await refreshChecks();
  } catch (err) {
    showError(err);
  }
});

addToCrateBtn.addEventListener("click", async () => {
  const crateId = Number(addToCrateTarget.value);
  try {
    await invoke("add_checked_to_crate", { crateId });
    if (currentCrate === crateId) await showCrate(crateId);
    else await refreshCrates();
    statusEl.textContent = `Added to ${crates.find((c) => c.id === crateId)?.name}`;
  } catch (err) {
    showError(err);
  }
});

removeFromCrateBtn.addEventListener("click", async () => {
  try {
    await invoke("remove_from_crate", { crateId: currentCrate, ids: [...checked] });
    await showCrate(currentCrate);
  } catch (err) {
    showError(err);
  }
});

showLibraryBtn.addEventListener("click", () => showLibrary().then(refreshChecks).catch(showError));

markPackBtn.addEventListener("click", () => markPack().catch((err) => (statusEl.textContent = String(err))));
chooseBtn.addEventListener("click", () => chooseRoot().catch((err) => (statusEl.textContent = String(err))));
rescanBtn.addEventListener("click", rescan);

(async () => {
  showSettings(await invoke("get_settings"));
  multisamples = await invoke("list_multisamples");
  showSamples(await invoke("list_samples"));
  await loadChecksAndCrates();
})().catch((err) => (statusEl.textContent = String(err)));
