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

// The index of the selected Sample in the current Library query (or -1).
let selected = -1;
let libraryRoot = null;

function showSettings(settings) {
  rootEl.textContent = settings.library_root ?? "not set";
  rescanBtn.disabled = settings.library_root == null;
  cacheLimitEl.value = Math.round(settings.audio_cache_limit / MB);
  markPackBtn.disabled = settings.library_root == null;
  libraryRoot = settings.library_root;
  showPackFolders(settings.pack_folders);
  volumeEl.value = settings.preview_volume;
  player.volume = settings.preview_volume;
}

// --- Library list ------------------------------------------------------------
//
// The list shows one Library query (search and filters) and fetches it a page
// at a time; only the rows in view are in the document, so 150k Samples scroll
// as smoothly as 100.

const scroller = document.querySelector("main");
const tableHead = document.querySelector(".library thead");
const searchEl = document.getElementById("search");
const soundTypeEl = document.getElementById("sound-type-filter");
const packEl = document.getElementById("pack-filter");
const tagInputEl = document.getElementById("tag-input");
const countEl = document.getElementById("count");
const COLUMNS = 5;
const ROW_HEIGHT = 24; // matches `.library td` in styles.css
const PAGE_SIZE = 200;
const OVERSCAN = 20;

// What the list shows, as sent to `query_library`.
const filters = { search: "", tags: [], pack: null, sound_type: null };
// How many Samples match, and the pages fetched so far (page index -> rows,
// or a promise while it loads). `generation` changes with every new query so
// late answers to an old one are dropped.
let total = 0;
let pages = new Map();
let generation = 0;
let knownTags = [];

/** The Sample at `index` in the list, if its page has arrived. */
function rowAt(index) {
  const page = pages.get(Math.floor(index / PAGE_SIZE));
  return Array.isArray(page) ? page[index % PAGE_SIZE] : undefined;
}

function loadPage(pageIndex) {
  const existing = pages.get(pageIndex);
  if (existing) return Promise.resolve(existing);
  const asked = generation;
  const query = { ...filters, offset: pageIndex * PAGE_SIZE, limit: PAGE_SIZE };
  const loading = invoke("query_library", { query })
    .then((page) => {
      if (asked !== generation) return null;
      pages.set(pageIndex, page.rows);
      total = page.total;
      renderRows();
      return page.rows;
    })
    .catch((err) => {
      if (asked === generation) pages.delete(pageIndex);
      statusEl.textContent = String(err);
      return null;
    });
  pages.set(pageIndex, loading);
  return loading;
}

async function ensureRow(index) {
  await loadPage(Math.floor(index / PAGE_SIZE));
  return rowAt(index);
}

/** Run the Library query again from the top, e.g. after a filter changed. */
async function refreshList() {
  generation += 1;
  pages = new Map();
  selected = -1;
  stop();
  showDetail(null);
  scroller.scrollTop = 0;
  await loadPage(0);
  renderRows();
}

/** Put the rows in view (plus a margin) into the document, with spacers for the rest. */
function renderRows() {
  const top = scroller.scrollTop;
  const first = Math.max(0, Math.floor(top / ROW_HEIGHT) - OVERSCAN);
  const last = Math.min(total, Math.ceil((top + scroller.clientHeight) / ROW_HEIGHT) + OVERSCAN);
  for (let p = Math.floor(first / PAGE_SIZE); p * PAGE_SIZE < last; p++) loadPage(p);
  const fragment = document.createDocumentFragment();
  fragment.append(spacer(first * ROW_HEIGHT));
  for (let index = first; index < last; index++) fragment.append(rowElement(index, rowAt(index)));
  fragment.append(spacer((total - last) * ROW_HEIGHT));
  samplesEl.replaceChildren(fragment);
  emptyEl.hidden = total > 0;
  emptyEl.textContent = filtering()
    ? "No Samples match the search and filters."
    : "No Samples yet. Choose a Library Root, then press Rescan.";
  countEl.textContent = `${total.toLocaleString()} Samples`;
}

function spacer(height) {
  const tr = document.createElement("tr");
  tr.className = "spacer";
  const td = document.createElement("td");
  td.colSpan = COLUMNS;
  td.style.height = `${height}px`;
  tr.append(td);
  return tr;
}

function rowElement(index, row) {
  const tr = document.createElement("tr");
  tr.dataset.index = index;
  if (index % 2 === 1) tr.classList.add("odd");
  if (index === selected) tr.classList.add("selected");
  const cells = Array.from({ length: COLUMNS }, () => document.createElement("td"));
  tr.append(...cells);
  if (!row) {
    tr.classList.add("loading");
    cells[0].textContent = "…";
    return tr;
  }
  const [name, soundType, pack, tags, path] = cells;
  name.textContent = row.name;
  name.title = row.name;
  if (row.version_count > 1) {
    const badge = document.createElement("span");
    badge.className = "badge";
    badge.textContent = `${row.version_count} Versions`;
    name.append(badge);
  }
  soundType.textContent = row.sound_type;
  pack.textContent = row.pack;
  pack.title = row.pack;
  for (const tag of row.tags) {
    const span = document.createElement("span");
    span.className = `tag ${tag.source}`;
    span.textContent = tag.name;
    span.title = tag.source === "user" ? "User Tag" : "Auto Tag";
    tags.append(span);
  }
  tags.title = row.tags.map((t) => t.name).join(", ");
  path.textContent = row.path;
  path.title = row.path;
  return tr;
}

/** Scroll just enough to show the row at `index` below the sticky header. */
function scrollToRow(index) {
  const top = index * ROW_HEIGHT;
  const visible = scroller.clientHeight - tableHead.offsetHeight;
  if (top < scroller.scrollTop) scroller.scrollTop = top;
  else if (top + ROW_HEIGHT > scroller.scrollTop + visible) scroller.scrollTop = top + ROW_HEIGHT - visible;
}

let renderQueued = false;
scroller.addEventListener("scroll", () => {
  if (renderQueued) return;
  renderQueued = true;
  requestAnimationFrame(() => {
    renderQueued = false;
    renderRows();
  });
});
window.addEventListener("resize", () => renderRows());

function filtering() {
  return filters.search !== "" || filters.tags.length > 0 || filters.pack != null || filters.sound_type != null;
}

// --- Search and filters ----------------------------------------------------

/** Fill the filter controls with what the Library holds, keeping current choices. */
async function showFilters(available) {
  const options = (select, values, allLabel) => {
    const current = select.value;
    select.replaceChildren(new Option(allLabel, ""), ...values.map((v) => new Option(v, v)));
    select.value = values.includes(current) ? current : "";
  };
  options(soundTypeEl, available.sound_types, "All Sound Types");
  options(packEl, available.packs, "All Packs");
  filters.sound_type = soundTypeEl.value || null;
  filters.pack = packEl.value || null;
  knownTags = available.tags;
  document.getElementById("tag-options").replaceChildren(...knownTags.map((t) => new Option(t)));
  filters.tags = filters.tags.filter((t) => knownTags.includes(t));
  showTagFilters();
}

function showTagFilters() {
  document.getElementById("tag-filters").replaceChildren(
    ...filters.tags.map((tag) => {
      const li = document.createElement("li");
      const remove = document.createElement("button");
      remove.type = "button";
      remove.title = "Remove this Tag filter";
      remove.textContent = "×";
      remove.addEventListener("click", () => {
        filters.tags = filters.tags.filter((t) => t !== tag);
        showTagFilters();
        refreshList();
      });
      li.append(tag, remove);
      return li;
    }),
  );
}

let searchTimer;
searchEl.addEventListener("input", () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    filters.search = searchEl.value.trim();
    refreshList();
  }, 150);
});
soundTypeEl.addEventListener("change", () => {
  filters.sound_type = soundTypeEl.value || null;
  soundTypeEl.blur(); // so the arrow keys go back to moving through the list
  refreshList();
});
packEl.addEventListener("change", () => {
  filters.pack = packEl.value || null;
  packEl.blur();
  refreshList();
});
tagInputEl.addEventListener("change", () => {
  const typed = tagInputEl.value.trim();
  const tag = knownTags.find((t) => t === typed) ?? knownTags.find((t) => t.toLowerCase() === typed.toLowerCase());
  if (!tag) return;
  tagInputEl.value = "";
  if (!filters.tags.includes(tag)) {
    filters.tags.push(tag);
    showTagFilters();
    refreshList();
  }
});

// --- Preview -------------------------------------------------------------

/** Select the Sample at `index` in the list, show its detail and play it. */
async function select(index) {
  if (!(index >= 0 && index < total)) return;
  selected = index;
  scrollToRow(index);
  renderRows();
  const row = await ensureRow(index);
  if (!row || selected !== index) return; // the selection moved on meanwhile
  play(row.id);
  drawWaveform([]);
  loadDetail(row.id);
}

/** Detail and waveform of a Sample's chosen Version. */
function loadDetail(id) {
  invoke("get_sample_detail", { id })
    .then((detail) => rowAt(selected)?.id === id && showDetail(detail))
    .catch((err) => (statusEl.textContent = String(err)));
  invoke("get_waveform", { id })
    .then((waveform) => rowAt(selected)?.id === id && drawWaveform(waveform.peaks))
    .catch((err) => (statusEl.textContent = String(err)));
}

/** Play a Sample from the start, cutting off whatever was playing. */
async function play(id) {
  stop();
  try {
    const file = await invoke("preview_file", { id });
    if (rowAt(selected)?.id !== id) return; // the selection moved on meanwhile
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
  const tr = event.target.closest("tr[data-index]");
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
    const next = selected < 0 ? 0 : Math.min(Math.max(selected + step, 0), total - 1);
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
    for (const page of pages.values()) {
      const row = Array.isArray(page) && page.find((r) => r.id === id);
      if (row) row.path = path;
    }
    renderRows();
    if (rowAt(selected)?.id === id) {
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
  try {
    const summary = await invoke("rescan");
    await showFilters(await invoke("library_filters"));
    refreshList();
    statusEl.textContent = `${summary.samples_found.toLocaleString()} Samples found`;
  } catch (err) {
    statusEl.textContent = `Rescan failed: ${err}`;
  } finally {
    rescanBtn.disabled = chooseBtn.disabled = false;
  }
}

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
  await showFilters(await invoke("library_filters"));
  refreshList();
})().catch((err) => (statusEl.textContent = String(err)));
