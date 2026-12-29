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

// The row shown in the detail panel and played (see "Positions" below), or null.
let selected = null;
let libraryRoot = null;
// The chosen M8 Card from the settings (`{ volume_id, label }`), or null.
let cardChoice = null;
let backupFolder = null;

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
  cardChoice = settings.card;
  backupFolder = settings.backup_folder;
  document.getElementById("backup-folder").textContent = backupFolder ?? "not set";
}

// --- Library list ------------------------------------------------------------
//
// The list shows one Library query (search, filters and, in the Crate view,
// the Crate) and fetches it a page at a time; only the rows in view are in the
// document, so 150k Samples scroll as smoothly as 100. The core lists each
// Multisample and each Series as one row, called a group below; expanding it
// fetches its members (notes or hits), which are shown as extra rows beneath it.
//
// Positions: a row is `{ top, member }`: `top` is its index in the query's
// rows, and `member` the index of a member under an expanded group (-1 for
// the query row itself). The list's rows are numbered 0.. in display order
// ("virtual index"), which every expansion above a row shifts.

const scroller = document.querySelector("main");
const tableHead = document.querySelector(".library thead");
const searchEl = document.getElementById("search");
const soundTypeEl = document.getElementById("sound-type-filter");
const packEl = document.getElementById("pack-filter");
const tagInputEl = document.getElementById("tag-input");
const countEl = document.getElementById("count");
const COLUMNS = 8; // the last is the empty rest of the row
// The height of one list row, in pixels: the `--row-height` design value in styles.css.
const ROW_HEIGHT = parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--row-height"));
const PAGE_SIZE = 200;
const OVERSCAN = 20;

// What the list shows, as sent to `query_library`. `crate_id` is set in the
// Crate view, `pack_group` in an opened Pack.
const filters = { search: "", tags: [], pack: null, pack_group: null, sound_type: null, crate_id: null };
// The order of the rows, as `{ column, descending }`, or null for folder order.
let sort = null;
// How many rows match, and the pages fetched so far (page index -> rows, or a
// promise while it loads). `generation` changes with every new query so late
// answers to an old one are dropped.
let total = 0;
let pages = new Map();
let generation = 0;
let knownTags = [];
// The expanded groups, by query row: `{ top, id, kind, members }`, sorted by `top`.
let expansions = [];

/** The Multisample or Series a row stands for, or null if it is a single Sample. */
function groupOf(row) {
  if (row?.multisample) return { ...row.multisample, kind: "Multisample", memberWord: "note", count: row.multisample.note_count };
  if (row?.series) return { ...row.series, kind: "Series", memberWord: "hit", count: row.series.hit_count };
  return null;
}

/** How many members a group shows, e.g. "12 hits". */
function countMembers({ count, memberWord }) {
  return plural(count, memberWord);
}

/** The rows a group shows when expanded. */
function fetchMembers({ kind, id }, query) {
  return kind === "Series" ? invoke("series_hits", { seriesId: id, query }) : invoke("multisample_notes", { multisampleId: id, query });
}

/** The query row at `index`, if its page has arrived. */
function rowAt(index) {
  const page = pages.get(Math.floor(index / PAGE_SIZE));
  return Array.isArray(page) ? page[index % PAGE_SIZE] : undefined;
}

/** The row at a position, if loaded. */
function rowOf(pos) {
  if (pos == null) return undefined;
  if (pos.member < 0) return rowAt(pos.top);
  return expansions.find((e) => e.top === pos.top)?.members[pos.member];
}

function selectedRow() {
  return rowOf(selected);
}

/** How many rows the list shows, counting the members of expanded groups. */
function listLength() {
  return expansions.reduce((n, e) => n + e.members.length, total);
}

/** The position of the row shown at virtual index `v`. */
function positionAt(v) {
  let shift = 0;
  for (const e of expansions) {
    const headerV = e.top + shift;
    if (v <= headerV) break;
    if (v <= headerV + e.members.length) return { top: e.top, member: v - headerV - 1 };
    shift += e.members.length;
  }
  return { top: v - shift, member: -1 };
}

/** The virtual index of a position. */
function virtualIndex(pos) {
  let shift = 0;
  for (const e of expansions) {
    if (e.top >= pos.top) break;
    shift += e.members.length;
  }
  return pos.top + shift + (pos.member < 0 ? 0 : pos.member + 1);
}

function samePosition(a, b) {
  return a != null && b != null && a.top === b.top && a.member === b.member;
}

// --- Selection -------------------------------------------------------------------
// Rows highlighted together to act on from the right-click menu. Not saved, and
// not a Check: any change to the list clears it.

let selection = new Map();
// Where Shift-click and Shift+Arrow ranges start, and where Shift+Arrow last moved to.
let anchor = null;
let rangeEnd = null;

function positionKey(pos) {
  return `${pos.top}:${pos.member}`;
}

function inSelection(pos) {
  return selection.has(positionKey(pos));
}

function selectOnly(pos) {
  selection = new Map(pos ? [[positionKey(pos), pos]] : []);
  anchor = rangeEnd = pos;
  showSoundTypeSoon();
}

function clearSelection() {
  selectOnly(null);
  renderRows();
}

/** Select every shown row from the anchor to `pos`, keeping the anchor. */
function selectRange(pos) {
  stop();
  anchor ??= selected ?? pos;
  const [from, to] = [virtualIndex(anchor), virtualIndex(pos)].sort((a, b) => a - b);
  selection = new Map();
  for (let v = from; v <= to; v++) {
    const p = positionAt(v);
    selection.set(positionKey(p), p);
  }
  rangeEnd = pos;
  showSoundTypeSoon();
  renderRows();
}

/** Ctrl+A: every shown row, loaded or not, keeping the anchor. */
function selectAll() {
  const length = listLength();
  if (length === 0) return;
  stop();
  selection = new Map();
  for (let v = 0; v < length; v++) {
    const p = positionAt(v);
    selection.set(positionKey(p), p);
  }
  anchor = rangeEnd = anchor ?? selected ?? positionAt(0);
  showSoundTypeSoon();
  renderRows();
}

function toggleInSelection(pos) {
  stop();
  const key = positionKey(pos);
  if (selection.has(key)) {
    selection.delete(key);
    // A group's header stands for all its members, so dropping one drops it.
    if (pos.member >= 0) selection.delete(positionKey({ top: pos.top, member: -1 }));
  } else {
    selection.set(key, pos);
  }
  anchor = rangeEnd = pos;
  showSoundTypeSoon();
  renderRows();
}

/**
 * Positions as the core's `RowSelection`: runs of query rows, and members
 * of expanded groups by id. Those all highlighted along with their
 * group's row are left to that row, so they don't count as picked by hand.
 */
function rowSelection(positions) {
  const inBlock = new Map(expansions.map((e) => [e.top, 0]));
  for (const { top } of positions) if (inBlock.has(top)) inBlock.set(top, inBlock.get(top) + 1);
  const wholeTops = new Set(expansions.filter((e) => inBlock.get(e.top) === e.members.length + 1).map((e) => e.top));
  const tops = positions.filter((p) => p.member < 0).map((p) => p.top).sort((a, b) => a - b);
  const rows = [];
  for (const top of tops) {
    const last = rows[rows.length - 1];
    if (last && last.end === top) last.end += 1;
    else rows.push({ start: top, end: top + 1 });
  }
  const samples = positions
    .filter((p) => p.member >= 0 && !wholeTops.has(p.top))
    .map((p) => rowOf(p)?.id)
    .filter((id) => id != null);
  return { query: currentQuery(), rows, samples };
}

/** The row at `pos` alone as a `RowSelection`. */
function onlyRow(pos, row) {
  return groupOf(row) ? rowSelection([pos]) : { samples: [row.id] };
}

function currentQuery() {
  return { ...filters, sort };
}

function loadPage(pageIndex) {
  const existing = pages.get(pageIndex);
  if (existing) return Promise.resolve(existing);
  const asked = generation;
  const query = { ...currentQuery(), offset: pageIndex * PAGE_SIZE, limit: PAGE_SIZE };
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

async function ensureRow(pos) {
  if (pos.member < 0) await loadPage(Math.floor(pos.top / PAGE_SIZE));
  return rowOf(pos);
}

/**
 * Fetch the rows again where they are, keeping the scroll, the selection and
 * the expanded groups, e.g. after a Tag changed. With a filter on, the
 * change may move rows in or out of the list, so it starts again from the top.
 */
async function reloadRows() {
  if (filtering()) return refreshList();
  await reloadInPlace();
}

async function reloadInPlace() {
  generation += 1;
  pages = new Map();
  const asked = generation;
  const query = currentQuery();
  const fresh = await Promise.all(
    expansions.map(async (e) => ({ ...e, members: await fetchMembers(e, query) })),
  );
  if (asked !== generation) return;
  expansions = fresh;
  renderRows();
  if (selected) await ensureRow(selected);
}

function resetList({ keepPlaying = false } = {}) {
  generation += 1;
  pages = new Map();
  expansions = [];
  selected = null;
  selectOnly(null);
  if (!keepPlaying) stop();
  showDetail(null);
}

/** Run the Library query again from the top, e.g. after a filter changed. */
async function refreshList(options) {
  resetList(options);
  scroller.scrollTop = 0;
  await loadPage(0);
  renderRows();
}

/** Put the rows in view (plus a margin) into the document, with spacers for the rest. */
function renderRows() {
  if (packView) return; // the list is hidden behind the Pack view's cards
  const length = listLength();
  const top = scroller.scrollTop;
  const first = Math.max(0, Math.floor(top / ROW_HEIGHT) - OVERSCAN);
  const last = Math.min(length, Math.ceil((top + scroller.clientHeight) / ROW_HEIGHT) + OVERSCAN);
  const fragment = document.createDocumentFragment();
  fragment.append(spacer(first * ROW_HEIGHT));
  for (let v = first; v < last; v++) {
    const pos = positionAt(v);
    if (pos.member < 0) loadPage(Math.floor(pos.top / PAGE_SIZE));
    fragment.append(rowElement(v, pos, rowOf(pos)));
  }
  fragment.append(spacer((length - last) * ROW_HEIGHT));
  samplesEl.replaceChildren(fragment);
  emptyEl.hidden = total > 0;
  emptyEl.textContent = emptyText();
  countEl.textContent = `${total.toLocaleString()} ${total === 1 ? "row" : "rows"}`;
  checkShownBtn.disabled = total === 0;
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

/** The table row at virtual index `v`, for the row at `pos` (undefined while loading). */
function rowElement(v, pos, row) {
  const tr = document.createElement("tr");
  tr.dataset.v = v;
  if (v % 2 === 1) tr.classList.add("odd");
  if (inSelection(pos)) tr.classList.add("selected");
  if (samePosition(pos, selected)) tr.classList.add("current");
  if (!row) {
    tr.classList.add("loading");
    const cells = Array.from({ length: COLUMNS }, () => document.createElement("td"));
    cells[1].textContent = "…";
    tr.append(...cells);
    return tr;
  }
  const name = document.createElement("td");
  const group = groupOf(row);
  if (group) {
    tr.classList.add("group");
    tr.setAttribute("aria-expanded", expansions.some((e) => e.top === pos.top));
    const toggle = document.createElement("span");
    toggle.className = "toggle";
    const badge = document.createElement("span");
    badge.className = "badge";
    badge.textContent = `${group.kind}, ${countMembers(group)}`;
    name.append(toggle, group.name, badge, ...onCardMarker(group.taken));
    name.title = group.name;
    tr.append(checkCell(pos, row), name);
  } else {
    if (pos.member >= 0) {
      tr.classList.add("member");
      if (row.note != null) {
        const noteName = document.createElement("span");
        noteName.className = "note-name";
        noteName.textContent = row.note;
        name.append(noteName);
      }
    }
    name.append(row.name);
    name.title = row.name;
    if (row.version_count > 1) {
      const badge = document.createElement("span");
      badge.className = "badge";
      badge.textContent = `${row.version_count} Versions`;
      name.append(badge);
    }
    name.append(...onCardMarker(takenBy(row)));
    tr.append(checkCell(pos, row), name);
  }
  const soundType = document.createElement("td");
  const pack = document.createElement("td");
  const size = document.createElement("td");
  const tags = document.createElement("td");
  const path = document.createElement("td");
  soundType.textContent = row.sound_type;
  pack.textContent = row.pack;
  pack.title = row.pack;
  size.textContent = formatSize(row.size);
  for (const tag of row.tags) {
    const span = document.createElement("span");
    span.className = `tag ${tag.source}`;
    span.textContent = tag.name;
    span.title = tag.source === "user" ? "User Tag" : "Auto Tag";
    tags.append(span);
  }
  tags.title = row.tags.map((t) => t.name).join(", ");
  // A group's row shows its folder; a Sample's row its file.
  const shownPath = group ? group.id.slice(0, group.id.lastIndexOf("/") + 1) : row.path;
  path.textContent = shownPath;
  path.title = shownPath;
  const rest = document.createElement("td");
  rest.className = "rest";
  tr.append(soundType, pack, size, tags, path, rest);
  return tr;
}

/** Scroll just enough to show the row at virtual index `v` below the sticky header. */
function scrollToRow(v) {
  // Where the rows start in the scrolled content: below the bars above the list.
  const rowsTop = samplesEl.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop;
  const top = rowsTop + v * ROW_HEIGHT;
  const viewTop = scroller.scrollTop + tableHead.offsetHeight;
  if (top < viewTop) scroller.scrollTop = v === 0 ? 0 : top - tableHead.offsetHeight; // the first row brings the bars back too
  else if (top + ROW_HEIGHT > scroller.scrollTop + scroller.clientHeight) scroller.scrollTop = top + ROW_HEIGHT - scroller.clientHeight;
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

// --- Column widths -------------------------------------------------------------
// A width is a CSS variable on the table, so dragging never touches the rows.
// The defaults and limits are in styles.css.

const listTable = document.querySelector(".library");
// The widths the user set, in pixels by column; the others have their default.
const columnWidths = {};
// Pixels the pointer moves before a press is a drag, so a shaky double-click still counts.
const EDGE_DRAG_THRESHOLD = 3;

/** Give a column a width, or its default if `width` is undefined. */
function setColumnWidth(column, width) {
  if (width === undefined) listTable.style.removeProperty(`--${column}-width`);
  else listTable.style.setProperty(`--${column}-width`, `${width}px`);
  if (column === "path") listTable.classList.toggle("path-sized", width !== undefined);
}

function keepColumnWidth(column, width) {
  setColumnWidth(column, width);
  columnWidths[column] = width;
  invoke("set_column_widths", { widths: columnWidths }).catch(showError);
}

function addColumnEdge(th) {
  const column = th.dataset.column;
  const edge = document.createElement("div");
  edge.className = "column-edge";
  let drag = null;
  let moved = false;
  let previousMoved = false;
  edge.addEventListener("pointerdown", (event) => {
    if (event.button !== 0) return;
    previousMoved = moved;
    moved = false;
    edge.setPointerCapture(event.pointerId);
    drag = { x: event.clientX, width: th.getBoundingClientRect().width };
    // Narrowing a column must not pull the list sideways under the pointer.
    listTable.style.setProperty("--held-width", `${scroller.scrollLeft + scroller.clientWidth}px`);
  });
  edge.addEventListener("pointermove", (event) => {
    if (!drag) return;
    if (!(event.buttons & 1)) return edge.releasePointerCapture(event.pointerId); // released unseen
    if (Math.abs(event.clientX - drag.x) >= EDGE_DRAG_THRESHOLD) moved = true;
    if (moved) setColumnWidth(column, drag.width + event.clientX - drag.x);
  });
  // However a drag ends, it ends here.
  edge.addEventListener("lostpointercapture", () => {
    // The width shown, which styles.css kept within its limits: none if the
    // list was hidden during the drag.
    const width = Math.round(th.getBoundingClientRect().width);
    if (drag && moved) {
      if (width > 0) keepColumnWidth(column, width);
      else setColumnWidth(column, columnWidths[column]);
    }
    drag = null;
    listTable.style.removeProperty("--held-width");
  });
  edge.addEventListener("dblclick", () => {
    if (!moved && !previousMoved) keepColumnWidth(column, undefined);
  });
  edge.addEventListener("mousedown", (event) => event.preventDefault()); // don't select text
  // Using an edge is not a click on the header.
  for (const type of ["click", "dblclick"]) edge.addEventListener(type, (event) => event.stopPropagation());
  th.append(edge);
}

const columnHeads = [...tableHead.querySelectorAll("th[data-column]")];
columnHeads.forEach(addColumnEdge);

function showColumnWidths(widths) {
  for (const { dataset } of columnHeads) {
    columnWidths[dataset.column] = widths[dataset.column];
    setColumnWidth(dataset.column, widths[dataset.column]);
  }
}

// --- Sorting -------------------------------------------------------------------

/** Ascending, then descending, then back to folder order. */
function sortBy(column) {
  if (sort?.column !== column) sort = { column, descending: false };
  else sort = sort.descending ? null : { column, descending: true };
  for (const th of columnHeads) {
    if (th.dataset.column === sort?.column) th.setAttribute("aria-sort", sort.descending ? "descending" : "ascending");
    else th.removeAttribute("aria-sort");
  }
  return refreshList({ keepPlaying: true });
}

for (const th of columnHeads.filter((h) => "sortable" in h.dataset)) {
  const button = document.createElement("button");
  button.type = "button";
  button.append(th.firstChild);
  button.addEventListener("click", () => sortBy(th.dataset.column).catch(showError));
  th.prepend(button);
}

/** Move the current row and the expanded groups to where a change to the Catalog put them. */
async function followMovedRows() {
  const asked = generation;
  const query = currentQuery();
  const topOf = (id) => invoke("library_position", { query, id });
  let from, open, currentTop, tops;
  do {
    from = selected;
    open = expansions;
    const current = selectedRow();
    [currentTop, ...tops] = await Promise.all([
      current ? topOf(current.id) : null,
      ...open.map((e) => topOf(e.members[0].id)),
    ]);
    if (asked !== generation) return;
  } while (from !== selected || open !== expansions); // the user moved on meanwhile
  selected = currentTop == null ? null : { top: currentTop, member: selected.member };
  expansions = open.map((e, i) => ({ ...e, top: tops[i] })).sort((a, b) => a.top - b.top);
  selectOnly(selected);
}

function filtering() {
  return filters.search !== "" || filters.tags.length > 0 || filters.pack != null || filters.sound_type != null;
}

function emptyText() {
  if (filtering()) return "No Samples match the search and filters.";
  if (filters.crate_id != null && crateHasMissing) return "None of this Crate's Samples are in the Library now.";
  if (filters.crate_id != null) return "This Crate is empty. Drag Samples from the Library onto its name, or Check them and add them here.";
  return "No Samples yet. Choose a Library Root, then press Rescan.";
}

// --- Multisamples and Series ------------------------------------------------------------

/** Show or hide the members of the group at query row `top`. */
async function setExpanded(top, open) {
  const isOpen = expansions.some((e) => e.top === top);
  if (open === isOpen) return;
  if (!open) {
    const toHeader = (pos) => (pos?.top === top && pos.member >= 0 ? { top, member: -1 } : pos);
    selected = toHeader(selected);
    anchor = toHeader(anchor);
    rangeEnd = toHeader(rangeEnd);
    // The header stands for all of them, so it joins only if they all were selected.
    const members = [...selection].filter(([, pos]) => pos.top === top && pos.member >= 0);
    for (const [key] of members) selection.delete(key);
    const header = { top, member: -1 };
    if (members.length > 0 && members.length === expansions.find((e) => e.top === top).members.length) {
      selection.set(positionKey(header), header);
    }
    expansions = expansions.filter((e) => e.top !== top);
    showSoundTypeSoon();
    renderRows();
    return;
  }
  const group = groupOf(rowAt(top));
  if (!group) return;
  const asked = generation;
  const members = await fetchMembers(group, currentQuery());
  if (asked !== generation || expansions.some((e) => e.top === top)) return;
  expansions = [...expansions, { top, id: group.id, kind: group.kind, members }].sort((a, b) => a.top - b.top);
  // A group picked along with other rows stands for its members, so they show as
  // selected too. One that was only clicked leaves each member to be used alone.
  if (selection.size > 1 && inSelection({ top, member: -1 })) {
    members.forEach((_, member) => selection.set(positionKey({ top, member }), { top, member }));
    showSoundTypeSoon();
  }
  renderRows();
}

function isExpanded(top) {
  return expansions.some((e) => e.top === top);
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

/** Put `chosen` (search, tags, pack and sound_type) in the filters and their controls. */
function setFilters(chosen) {
  clearTimeout(searchTimer);
  searchEl.value = filters.search = chosen.search;
  soundTypeEl.value = chosen.sound_type ?? "";
  packEl.value = chosen.pack ?? "";
  filters.sound_type = soundTypeEl.value || null;
  filters.pack = packEl.value || null;
  // A choice a Rescan dropped leaves its control blank: go back to "All".
  soundTypeEl.value = filters.sound_type ?? "";
  packEl.value = filters.pack ?? "";
  filters.tags = chosen.tags.filter((t) => knownTags.includes(t));
  showTagFilters();
}

let searchTimer;
searchEl.addEventListener("input", () => {
  clearTimeout(searchTimer);
  if (packView) {
    drawPacks();
    scroller.scrollTop = 0;
    return;
  }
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

/**
 * Select the row at `pos`, show its Sample's detail and play it. A
 * Multisample's row plays its note nearest C3, a Series' its lowest hit.
 */
async function select(pos) {
  const v = virtualIndex(pos);
  if (!(v >= 0 && v < listLength())) return;
  selected = pos;
  const asked = ++playAsked;
  scrollToRow(v);
  renderRows();
  const row = await ensureRow(pos);
  if (!row || !samePosition(selected, pos)) return; // the selection moved on meanwhile
  if (asked === playAsked) play(row.id);
  drawWaveform([]);
  loadDetail(row.id);
}

/** Detail and waveform of a Sample's chosen Version. */
function loadDetail(id) {
  invoke("get_sample_detail", { id })
    .then((detail) => selectedRow()?.id === id && showDetail(detail))
    .catch((err) => (statusEl.textContent = String(err)));
  invoke("get_waveform", { id })
    .then((waveform) => selectedRow()?.id === id && drawWaveform(waveform.peaks))
    .catch((err) => (statusEl.textContent = String(err)));
}

// Counts what was asked of the player, so a file that arrives late isn't played.
let playAsked = 0;
// The Sample whose chosen Version the player holds, if any.
let loadedSample = null;

/** Play a Sample from the start, cutting off whatever was playing. */
async function play(id) {
  stop();
  const asked = playAsked;
  try {
    const file = await invoke("preview_file", { id });
    if (asked !== playAsked) return;
    player.src = convertFileSrc(file);
    loadedSample = id;
    await player.play();
  } catch (err) {
    if (err?.name !== "AbortError") statusEl.textContent = `Can't play: ${err}`;
  }
}

function stop() {
  playAsked += 1;
  player.pause();
  if (player.src) player.currentTime = 0;
}

/** Space: stop whatever is playing, otherwise play the current Sample from the start. */
function replayOrStop() {
  if (!player.paused) {
    stop();
  } else if (!cardView && selected && selectedRow()?.id !== loadedSample) {
    select(selected); // it was stopped before it loaded, so the player still holds an earlier one
  } else if (player.src) {
    player.currentTime = 0;
    player.play().catch(() => {});
  }
}

/** A plain click or arrow key: a Selection of just this row, which plays. */
function pick(pos) {
  selectOnly(pos);
  select(pos);
}

samplesEl.addEventListener("mousedown", (event) => {
  // Shift and Ctrl build a Selection rather than selecting the page's text.
  if ((event.shiftKey || event.ctrlKey || event.metaKey) && !event.target.matches("input")) event.preventDefault();
});

samplesEl.addEventListener("click", (event) => {
  if (event.target.matches("input[type=checkbox]")) return; // checking doesn't select
  const tr = event.target.closest("tr[data-v]");
  if (!tr) return;
  const pos = positionAt(Number(tr.dataset.v));
  if (event.shiftKey) return selectRange(pos);
  if (event.ctrlKey || event.metaKey) return toggleInSelection(pos);
  // The toggle, or a click on the already selected group, expands or collapses it.
  if (tr.classList.contains("group") && (event.target.closest(".toggle") || samePosition(pos, selected))) {
    setExpanded(pos.top, !isExpanded(pos.top)).catch(showError);
  }
  pick(pos);
});

document.addEventListener("keydown", (event) => {
  const target = event.target;
  const typing = target.matches?.("input:not([type=range]):not([type=checkbox]), textarea, select");
  if (typing || document.querySelector("dialog[open]")) return;
  if (event.key === "Escape") {
    if (rowMenuEl.hidden) clearSelection(); // else Escape closes that first
    return;
  }
  if (packView) {
    if (event.key === "Enter" && !target.matches?.("button, summary")) openHighlightedPack();
    return;
  }
  if (cardView && event.key !== " ") return; // the arrows move through the Library list, hidden here
  if (event.key.toLowerCase() === "a" && (event.ctrlKey || event.metaKey)) {
    event.preventDefault();
    selectAll();
    return;
  }
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    if (target === volumeEl) return; // arrows adjust the focused volume slider
    event.preventDefault();
    const step = event.key === "ArrowDown" ? 1 : -1;
    const from = event.shiftKey ? (rangeEnd ?? selected) : selected;
    const current = from == null ? -1 : virtualIndex(from);
    const next = current < 0 ? 0 : Math.min(Math.max(current + step, 0), listLength() - 1);
    if (next === current) return; // at either end of the list, stay quiet
    if (event.shiftKey) {
      selectRange(positionAt(next));
      scrollToRow(next);
    } else {
      pick(positionAt(next));
    }
  } else if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
    // Right expands the selected group; left collapses it, or from one of its
    // members goes back to it.
    if (target === volumeEl || selected == null) return;
    const open = event.key === "ArrowRight";
    if (selected.member >= 0) {
      if (open) return;
      event.preventDefault();
      const header = { top: selected.top, member: -1 };
      setExpanded(selected.top, false);
      pick(header);
      return;
    }
    if (!groupOf(rowAt(selected.top))) return;
    event.preventDefault();
    setExpanded(selected.top, open).catch(showError);
  } else if (event.key === " ") {
    event.preventDefault(); // don't scroll, and don't press a focused button
    replayOrStop();
  } else if (event.key.toLowerCase() === "c" && !event.ctrlKey && !event.metaKey && !event.altKey) {
    if (!event.repeat) toggleCurrentCheck();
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

let detailShown = false;

/** Show the Sample's detail if there is one, and the Sound Type picker for a Selection even without. */
function showDetailParts() {
  document.getElementById("detail-none").hidden = detailShown;
  const detailEl = document.getElementById("detail");
  detailEl.hidden = !detailShown && selection.size < 2;
  detailEl.classList.toggle("sound-type-only", !detailShown);
}

function showDetail(detail) {
  detailShown = detail != null;
  showDetailParts();
  showSoundTypeSoon();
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
  showDetailTagging(detail);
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
  const picker = document.getElementById("versions");
  const asked = playAsked;
  picker.disabled = true;
  holdRows("version", true);
  try {
    await invoke("choose_version", { id, path });
    loadedSample = null;
    const moves = sort?.column === "size";
    if (moves) await followMovedRows();
    await reloadInPlace();
    if (moves && selected) scrollToRow(virtualIndex(selected));
    if (selectedRow()?.id === id) {
      loadDetail(id);
      if (asked === playAsked) play(id);
    }
  } catch (err) {
    statusEl.textContent = String(err);
  } finally {
    holdRows("version", false);
    picker.disabled = false;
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
  if (bytes < 1024 * MB) return `${(bytes / MB).toFixed(1)} MB`;
  return `${(bytes / (1024 * MB)).toFixed(1)} GB`;
}

// --- User Tags and Sound Type ---------------------------------------------------
// User Tags are applied to the selected Sample from the detail panel, or in
// bulk from the bar above the list; the core keeps them apart from Auto Tags.

const detailSoundTypeEl = document.getElementById("detail-sound-type");
const MIXED = "mixed";
const bulkTagNameEl = document.getElementById("bulk-tag-name");
const bulkTagTargetEl = document.getElementById("bulk-tag-target");

/** The Tags of the Sample in the detail panel. */
function showDetailTagging(detail) {
  document.getElementById("detail-tags").replaceChildren(
    ...detail.tags.map((tag) => {
      const li = document.createElement("li");
      li.className = `tag ${tag.source}`;
      li.textContent = tag.name;
      li.title = tag.source === "user" ? "User Tag" : "Auto Tag";
      if (tag.source === "user") {
        const remove = document.createElement("button");
        remove.type = "button";
        remove.title = `Remove the User Tag ${tag.name}`;
        remove.textContent = "×";
        remove.addEventListener("click", () =>
          tagFromDetail("remove_user_tag", tag.name).catch(showError),
        );
        li.append(remove);
      }
      return li;
    }),
  );
}

/** What the detail panel edits, as a `RowSelection`: a Series' row, or else the one Sample shown. */
function detailScope() {
  const row = selectedRow();
  if (!row) return null;
  return row.series ? onlyRow(selected, row) : { samples: [row.id] };
}

/** What the Sound Type picker changes, as a `RowSelection`: a Selection of two or more rows, else the current row's. */
function soundTypeScope() {
  if (selection.size > 1) return rowSelection([...selection.values()]);
  return detailScope();
}

// Why no Sound Type may be picked, a Series tagged from the detail panel, nor
// Samples dropped on a Crate. All send row positions, so none may happen while the
// rows they stand for are being replaced.
const rowHolds = new Set();

function holdRows(reason, on) {
  if (on) rowHolds.add(reason);
  else rowHolds.delete(reason);
  detailSoundTypeEl.disabled = rowHolds.size > 0;
}

let soundTypeTimer;
let soundTypeAsked = 0;

/** Bring the Sound Type picker up to date once the Selection or current row stops changing. */
function showSoundTypeSoon() {
  soundTypeAsked += 1; // drops an answer still on its way
  clearTimeout(soundTypeTimer);
  soundTypeTimer = setTimeout(() => showSoundType().catch(showError), 50);
}

async function showSoundType() {
  const asked = soundTypeAsked;
  const scope = soundTypeScope();
  if (scope) {
    const selecting = selection.size > 1;
    const choice = await invoke("sound_type_summary", { selection: scope });
    if (asked !== soundTypeAsked) return;
    const covers = selecting ? plural(choice.samples, "selected Sample") : plural(choice.samples, groupOf(selectedRow())?.memberWord ?? "note");
    document.getElementById("detail-sound-type-label").textContent =
      selecting || choice.samples > 1 ? `Sound Type (${covers})` : "Sound Type";
    detailSoundTypeEl.options[0].textContent = choice.inferred_sound_type ? `Auto (${choice.inferred_sound_type})` : "Auto";
    detailSoundTypeEl.value = choice.sound_type == null ? MIXED : choice.is_auto ? "" : choice.sound_type;
  }
  showDetailParts();
}

/** Fill the Sound Type picker: "Auto" (no override), then the fixed list. "Mixed" is only ever shown, never picked. */
async function loadSoundTypes() {
  const types = await invoke("sound_types");
  const mixed = new Option("Mixed", MIXED);
  mixed.hidden = mixed.disabled = true;
  detailSoundTypeEl.replaceChildren(new Option("Auto", ""), ...types.map((t) => new Option(t, t)), mixed);
}

/** Show what changed after a Tag or Sound Type edit: the rows, the filters and the detail. */
async function afterTagging() {
  const wasFiltering = filtering();
  await showFilters(await invoke("library_filters"));
  // A filter on a Sound Type or Tag nothing has any more was just dropped, so the rows are others now.
  if (wasFiltering) await refreshList();
  else await reloadRows();
  showSoundTypeSoon();
  const row = selectedRow(); // gone if a filter dropped it from the list
  if (row) loadDetail(row.id);
}

/** Add or remove a User Tag (`command`) on `target`; answers how many Samples changed. */
async function changeUserTag(command, tag, target) {
  const changed = await invoke(command, { tag, target });
  await afterTagging();
  return changed;
}

/** Add or remove a User Tag on what the detail panel edits; answers whether it did. */
async function tagFromDetail(command, tag) {
  const scope = detailScope();
  if (!scope) return false;
  if (scope.rows && rowHolds.size > 0) {
    statusEl.textContent = "The list was changing, so no Tag was changed. Try again.";
    return false;
  }
  holdRows("tag", true);
  try {
    await changeUserTag(command, tag, { kind: "selection", selection: scope });
    return true;
  } finally {
    holdRows("tag", false);
  }
}

detailSoundTypeEl.addEventListener("change", async () => {
  detailSoundTypeEl.blur(); // so the arrow keys go back to moving through the list
  const scope = soundTypeScope();
  if (!scope) return;
  const soundType = detailSoundTypeEl.value || null;
  holdRows("change", true);
  try {
    const moves =
      sort?.column === "name" && (await invoke("sound_type_summary", { selection: scope })).may_rename;
    const changed = await invoke("set_sound_type", { selection: scope, soundType });
    if (moves && !filtering()) await followMovedRows();
    await afterTagging();
    if (moves && selected) scrollToRow(virtualIndex(selected));
    statusEl.textContent = `Set ${plural(changed, "Sample")} to ${soundType ?? "Auto"}`;
  } catch (err) {
    showSoundTypeSoon(); // back to what they still have
    showError(err);
  } finally {
    holdRows("change", false);
  }
});

document.getElementById("add-tag").addEventListener("submit", async (event) => {
  event.preventDefault();
  const input = document.getElementById("add-tag-name");
  if (input.value.trim() === "") return;
  try {
    if (await tagFromDetail("add_user_tag", input.value)) input.value = "";
  } catch (err) {
    showError(err);
  }
});

/** The bulk bar's target, or null if it needs a selection there is none of (or the folder pick was cancelled). */
async function bulkTarget() {
  const row = selectedRow();
  switch (bulkTagTargetEl.value) {
    case "checked":
      return { target: { kind: "checked" }, where: "checked" };
    case "folder": {
      if (!row) return null;
      const folder = row.path.slice(0, row.path.lastIndexOf("/"));
      return { target: { kind: "folder", path: folder }, where: folder };
    }
    case "pack":
      return row ? { target: { kind: "pack", name: row.pack }, where: row.pack } : null;
    case "pick-folder": {
      const path = await open({ directory: true, title: "Choose a folder to tag", defaultPath: libraryRoot });
      return typeof path === "string" ? { target: { kind: "folder", path }, where: path } : null;
    }
  }
  return null;
}

async function bulkTag(add) {
  const tag = bulkTagNameEl.value.trim();
  if (tag === "") return showError("Type a User Tag first.");
  const chosen = await bulkTarget();
  if (!chosen) {
    if (bulkTagTargetEl.value !== "pick-folder") showError("Select a Sample first.");
    return;
  }
  const changed = await changeUserTag(add ? "add_user_tag" : "remove_user_tag", tag, chosen.target);
  const samples = `${changed.toLocaleString()} ${changed === 1 ? "Sample" : "Samples"}`;
  statusEl.textContent = `${add ? "Added" : "Removed"} ${tag} ${add ? "to" : "from"} ${samples} (${chosen.where})`;
}

document.getElementById("bulk-tag").addEventListener("submit", (event) => {
  event.preventDefault();
  bulkTag(true).catch(showError);
});
document.getElementById("bulk-tag-remove").addEventListener("click", () => bulkTag(false).catch(showError));

// --- Library Root and Rescan -------------------------------------------------

// --- Confirming a change that hides user choices ----------------------------

const confirmDialogEl = document.getElementById("confirm-dialog");

// Resolves true if the user chose `action`, false on Cancel or Escape.
function confirmChange(title, lines, action) {
  document.getElementById("confirm-title").textContent = title;
  document.getElementById("confirm-lines").replaceChildren(
    ...lines.map((line) => {
      const li = document.createElement("li");
      li.textContent = line;
      return li;
    }),
  );
  document.getElementById("confirm-ok").textContent = action;
  confirmDialogEl.returnValue = "";
  confirmDialogEl.showModal();
  return new Promise((resolve) =>
    confirmDialogEl.addEventListener("close", () => resolve(confirmDialogEl.returnValue === "ok"), { once: true }),
  );
}

// True if the Pack change may go ahead: nothing would be hidden, or the user confirmed.
async function confirmPackChange(impact, action, undo) {
  const onCard = impact.samples_on_card ?? 0;
  if (impact.samples_with_choices === 0 && onCard === 0) return true;
  const lines = [];
  if (impact.samples_with_choices > 0) {
    lines.push(
      `${plural(impact.samples_with_choices, "Sample")} with your Tags, Crates, Checks, Chosen Versions or Sound Type choices would be split, joined or left out: the files that move would no longer show those choices.`,
    );
  }
  if (onCard > 0) {
    lines.push(
      `${plural(onCard, "Sample")} on the Card would no longer show as Uploaded: Upload would copy ${onCard === 1 ? "it" : "them"} again.`,
    );
  }
  lines.push(`Nothing is deleted: ${undo} brings them back.`);
  return confirmChange("After the next Rescan, some of your choices would stop showing.", lines, action);
}

async function chooseRoot() {
  const path = await open({ directory: true, title: "Choose the Library Root" });
  if (typeof path !== "string") return;
  if (
    (await invoke("library_root_change_hides_choices", { path })) &&
    !(await confirmChange(
      "Your choices stay with the old Library Root.",
      [
        "Tags, Crates, Checks, Chosen Versions and Sound Type choices won't appear under the new Library Root, and Samples on the Card won't show as Uploaded.",
        "Nothing is deleted: choosing the old Library Root again brings them back.",
      ],
      "Change Library Root",
    ))
  ) {
    return;
  }
  await invoke("set_library_root", { path });
  showSettings(await invoke("get_settings"));
}

async function rescan() {
  rescanBtn.disabled = chooseBtn.disabled = restoreBtn.disabled = true;
  statusEl.textContent = "Scanning…";
  scanProgressEl.textContent = "";
  try {
    const summary = await invoke("rescan");
    await showFilters(await invoke("library_filters"));
    await afterRescan();
    statusEl.textContent = `${summary.samples_found.toLocaleString()} Samples found`;
  } catch (err) {
    statusEl.textContent = `Rescan failed: ${err}`;
  } finally {
    scanProgressEl.textContent = "";
    rescanBtn.disabled = chooseBtn.disabled = restoreBtn.disabled = false;
    holdRows("rescan", false);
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
  if (!rescanBtn.disabled) return;
  scanProgressEl.textContent = describeScanProgress(event.payload);
  if (event.payload.stage === "saving") holdRows("rescan", true);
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
  const impact = await invoke("mark_pack_impact", { path });
  if (!(await confirmPackChange(impact, "Mark as Pack", "unmarking the folder"))) return;
  await invoke("mark_pack", { path });
  showSettings(await invoke("get_settings"));
  statusEl.textContent = "Marked as a Pack. Rescan to apply.";
}

async function unmarkPack(folder) {
  const impact = await invoke("unmark_pack_impact", { path: folder });
  if (!(await confirmPackChange(impact, "Unmark", "marking the folder again"))) return;
  await invoke("unmark_pack", { path: folder });
  showSettings(await invoke("get_settings"));
  statusEl.textContent = "Unmarked. Rescan to apply.";
}

// --- Agent import ------------------------------------------------------------------

const importReportEl = document.getElementById("import-report");

function plural(n, word) {
  return `${n.toLocaleString()} ${n === 1 ? word : `${word}s`}`;
}

function describeUnmatched(u) {
  const where = u.pack == null ? u.path : `${u.pack}: ${u.path}`;
  const why = u.matches === 0 ? "no Sample" : `${u.matches} Samples`;
  return `${where} (matches ${why}${u.crate_name == null ? "" : `, for Crate ${u.crate_name}`})`;
}

async function importFile() {
  const path = await open({ title: "Choose an Import file", filters: [{ name: "Import file", extensions: ["json"] }] });
  if (typeof path !== "string") return;
  const summary = await invoke("import_file", { path });
  await refreshCrates();
  await afterTagging();
  showImportSummary(summary);
}

function showImportSummary(summary) {
  const parts = [`${plural(summary.tags_added, "Auto Tag")} added`, `${plural(summary.crate_samples_added, "Sample")} added to Crates`];
  if (summary.crates_created.length > 0) parts.push(`${plural(summary.crates_created.length, "Crate")} created`);
  statusEl.textContent = `Import done: ${parts.join(", ")}.`;
  importReportEl.hidden = summary.unmatched.length === 0;
  importReportEl.open = true;
  document.getElementById("import-report-summary").textContent = `Left out of the import (${summary.unmatched.length.toLocaleString()}): entries that match no Sample, or several`;
  document.getElementById("import-unmatched").replaceChildren(
    ...summary.unmatched.map((u) => {
      const li = document.createElement("li");
      li.textContent = describeUnmatched(u);
      return li;
    }),
  );
}

document.getElementById("import").addEventListener("click", () => importFile().catch(showError));

// --- Backups -------------------------------------------------------------------

const backUpBtn = document.getElementById("back-up-now");
const restoreBtn = document.getElementById("restore");

async function setBackupFolder(path) {
  await invoke("set_backup_folder", { path });
  showSettings(await invoke("get_settings"));
  statusEl.textContent = "Backup folder changed. Earlier Backups stay in the old one.";
}

async function chooseBackupFolder() {
  const path = await open({ directory: true, title: "Choose the Backup folder" });
  if (typeof path === "string") await setBackupFolder(path);
}

async function backUpNow() {
  backUpBtn.disabled = true;
  try {
    statusEl.textContent = `Backed up to ${await invoke("back_up_now")}`;
  } finally {
    backUpBtn.disabled = false;
  }
}

async function chooseBackup() {
  const path = await open({
    title: "Choose a Backup to restore",
    defaultPath: backupFolder ?? undefined,
    filters: [{ name: "Backup", extensions: ["json"] }],
  });
  if (typeof path === "string") await restoreFrom(path);
}

/** Restore the Backup at `path` once the user has confirmed it. */
async function restoreFrom(path) {
  const backup = await invoke("describe_backup", { path });
  const holds = [
    `${plural(backup.tagged_samples, "Sample")} with User Tags`,
    plural(backup.crates, "Crate"),
    plural(backup.checks, "Check"),
    plural(backup.chosen_versions, "Chosen Version"),
    plural(backup.sound_types, "Sound Type choice"),
    plural(backup.pack_folders, "folder") + " marked as Packs",
  ];
  const confirmed = await confirmChange(
    `Restore the Backup from ${backup.created}?`,
    [
      `It holds ${holds.join(", ")}, and your settings.`,
      `Its Library Root is ${backup.library_root ?? "not set"}.`,
      "It replaces all your current choices and settings. Any that are not in the Backup will be gone from the app.",
      "Your current choices are backed up first, so you can restore those too.",
    ],
    "Restore",
  );
  if (!confirmed) return;
  restoreBtn.disabled = true;
  holdRows("restore", true);
  try {
    const summary = await invoke("restore", { path });
    const rescan = summary.rescan_needed ? " Rescan to apply its Library Root, Pack marks and skipped folders." : "";
    const done = `Restored the Backup from ${backup.created}.${rescan} Your previous choices were backed up first.`;
    statusEl.textContent = "";
    try {
      await afterRestore();
    } catch (err) {
      showError(err);
    }
    // The list reports its own failures on the status line, so look there for either kind.
    const problem = statusEl.textContent;
    statusEl.textContent = problem ? `${done} But the page could not show all of it: ${problem}` : done;
  } finally {
    restoreBtn.disabled = false;
    holdRows("restore", false);
  }
}

/** Any choice or setting may have changed, so read all of them again. */
async function afterRestore() {
  showSettings(await invoke("get_settings"));
  addToCrateTarget.value = ""; // a Crate's id may now be another Crate's
  await showFilters(await invoke("library_filters"));
  await afterRescan();
  pastPlaces = []; // its Crates may be gone, or their ids now other Crates'
  await refreshCard();
  await refreshOnCard();
}

document.getElementById("choose-backup-folder").addEventListener("click", () => chooseBackupFolder().catch(showError));
backUpBtn.addEventListener("click", () => backUpNow().catch(showError));
restoreBtn.addEventListener("click", () => chooseBackup().catch(showError));

// --- Checking ------------------------------------------------------------------
// The core holds the checks; the UI mirrors their identities to draw the boxes.

const checkSummaryEl = document.getElementById("check-summary");
const clearChecksBtn = document.getElementById("clear-checks");
const checkShownBtn = document.getElementById("check-shown");
let checked = new Set();

/** The Samples a row takes when Checked. */
function takenBy(row) {
  return groupOf(row)?.taken ?? [row.stand_in ?? row.id];
}

/** The marker of a row that takes the Samples `ids`, as a list: empty if none of them is on the Card. */
function onCardMarker(ids) {
  const there = onCardIn === currentCrate ? ids.filter((id) => onCard.has(id)).length : 0;
  if (there === 0) return [];
  const marker = document.createElement("span");
  marker.className = "badge on-card";
  marker.textContent = there === ids.length ? "on Card" : `${there} of ${ids.length} on Card`;
  if (currentCrate != null) marker.title = "In this Crate's folder on the Card";
  return [marker];
}

/** The checkbox cell at the start of the row at `pos`. */
function checkCell(pos, row) {
  const td = document.createElement("td");
  td.className = "check";
  const box = document.createElement("input");
  box.type = "checkbox";
  box.taken = takenBy(row);
  showCheck(box);
  box.setAttribute("aria-label", "Check");
  box.addEventListener("change", () => {
    box.blur(); // so the arrow keys go back to moving through the list
    setChecked(onlyRow(pos, row), box.checked).catch(showError);
  });
  td.append(box);
  return td;
}

function showCheck(box) {
  box.checked = box.taken.every((id) => checked.has(id));
  box.indeterminate = !box.checked && box.taken.some((id) => checked.has(id));
}

/** Check what a `RowSelection` takes, or Uncheck all it reaches; answers what to say about it. */
async function setChecked(picked, on) {
  const count = on ? await invoke("count_taken", { selection: picked }) : null;
  const changed = await invoke(on ? "check_selected" : "uncheck_selected", { selection: picked });
  await refreshChecks();
  return `${on ? "Checked" : "Unchecked"} ${plural(count ?? changed, "Sample")}`;
}

/** The playing row and the Samples it takes, or null if the list changed while it was loading. */
async function currentRowToCheck() {
  const pos = selected;
  if (pos == null) return null;
  const asked = generation;
  const row = await ensureRow(pos);
  return row && asked === generation ? { picked: onlyRow(pos, row), taken: takenBy(row) } : null;
}

// One toggle at a time, so a quick second press sees what the first one did.
let toggling = Promise.resolve();

/** C: Check the playing row, or Uncheck it if all the Samples it takes are checked. */
function toggleCurrentCheck() {
  const pressedOn = currentRowToCheck();
  toggling = Promise.all([pressedOn, toggling])
    .then(async ([row]) => {
      if (!row) return;
      const on = !row.taken.every((id) => checked.has(id));
      statusEl.textContent = await setChecked(row.picked, on);
    })
    .catch(showError);
}

/** Reload the checks from the core and redraw the boxes and the summary. */
async function refreshChecks() {
  checked = new Set(await invoke("checked_samples"));
  samplesEl.querySelectorAll("input[type=checkbox]").forEach(showCheck);
  const summary = await invoke("check_summary");
  checkSummaryEl.textContent =
    summary.count === 0
      ? "Nothing checked"
      : `${summary.count.toLocaleString()} checked, ${formatSize(summary.total_size)}`;
  clearChecksBtn.disabled = summary.count === 0;
  addToCrateBtn.disabled = summary.count === 0 || crates.length === 0;
  removeFromCrateBtn.disabled = summary.count === 0;
  if (packView) await refreshPackChecks();
}

clearChecksBtn.addEventListener("click", () =>
  invoke("clear_checks").then(refreshChecks).catch(showError),
);

checkShownBtn.addEventListener("click", async () => {
  try {
    const added = await invoke("check_matching", { query: currentQuery() });
    await refreshChecks();
    statusEl.textContent = `Checked ${plural(added, "more Sample")}`;
  } catch (err) {
    showError(err);
  }
});

// --- Row menu ------------------------------------------------------------------
// Right-click on a row in a Selection of two or more acts on the Selection; on
// a checked row, on every checked Sample; on another row, on that row alone (a
// Multisample's row on its notes, a Series' on its hits).

const rowMenuEl = document.getElementById("row-menu");
const rowMenuTitleEl = document.getElementById("row-menu-title");
const rowMenuTagsEl = document.getElementById("row-menu-tags");
const rowMenuCheckBtn = document.getElementById("row-menu-check");
const rowMenuUncheckBtn = document.getElementById("row-menu-uncheck");
const rowMenuTagEl = document.getElementById("row-menu-tag");
const rowMenuSuggestionsEl = document.getElementById("row-menu-suggestions");
// What the open menu acts on: `{ title, target, selection }`, without
// `selection` for the checked Samples.
let rowMenuFor = null;
// Adding a User Tag: the box suggests existing User Tags as you type.
let rowMenuTagNames = [];
let rowMenuSuggestions = [];
let rowMenuSuggestionAt = -1; // the suggestion picked with the arrow keys, or -1 for the typed name

/** What a right-click on the row at `pos` acts on. */
async function rowMenuSubject(pos, row) {
  const onSelection = (title, picked) => ({ title, target: { kind: "selection", selection: picked }, selection: picked });
  if (selection.size > 1 && inSelection(pos)) {
    const picked = rowSelection([...selection.values()]);
    return onSelection(plural(await invoke("count_selected", { selection: picked }), "selected Sample"), picked);
  }
  const group = groupOf(row);
  if (!group && takenBy(row).every((id) => checked.has(id))) {
    return { title: plural(checked.size, "checked Sample"), target: { kind: "checked" } };
  }
  const title = group ? `${group.name}, ${countMembers(group)}` : row.name;
  return onSelection(title, onlyRow(pos, row));
}

samplesEl.addEventListener("contextmenu", async (event) => {
  const tr = event.target.closest("tr[data-v]");
  if (!tr) return;
  event.preventDefault();
  hideRowMenu();
  const pos = positionAt(Number(tr.dataset.v));
  const row = rowOf(pos);
  if (!row) return;
  try {
    const subject = await rowMenuSubject(pos, row);
    const [tags, names] = await Promise.all([invoke("user_tags_on", { target: subject.target }), invoke("user_tag_names")]);
    showRowMenu(event.clientX, event.clientY, subject, tags, names);
  } catch (err) {
    showError(err);
  }
});

function showRowMenu(x, y, subject, tags, userTagNames) {
  rowMenuFor = subject;
  rowMenuTagNames = userTagNames;
  rowMenuTagEl.value = "";
  showSuggestions();
  const { target } = subject;
  rowMenuTitleEl.textContent = subject.title;
  rowMenuTitleEl.title = subject.title;
  rowMenuCheckBtn.hidden = rowMenuUncheckBtn.hidden = subject.selection == null;
  rowMenuTagsEl.replaceChildren(
    ...(tags.length === 0
      ? [Object.assign(document.createElement("li"), { className: "none", textContent: "No User Tags" })]
      : tags.map((tag) => {
          const li = document.createElement("li");
          const button = document.createElement("button");
          button.type = "button";
          button.role = "menuitem";
          button.textContent = tag.name;
          button.addEventListener("click", () => removeTagFromMenu(tag, target).catch(showError));
          li.append(button);
          return li;
        })),
  );
  rowMenuEl.hidden = false;
  const { width } = rowMenuEl.getBoundingClientRect();
  rowMenuEl.style.left = `${Math.min(x, innerWidth - width)}px`;
  rowMenuEl.style.top = `${y}px`;
  keepRowMenuOnScreen();
  rowMenuEl.classList.toggle("flip", x + width * 2 > innerWidth);
  rowMenuTagEl.focus();
}

function keepRowMenuOnScreen() {
  const { top, height } = rowMenuEl.getBoundingClientRect();
  rowMenuEl.style.top = `${Math.max(0, Math.min(top, innerHeight - height))}px`;
}

function hideRowMenu() {
  if (rowMenuEl.contains(document.activeElement)) document.activeElement.blur();
  rowMenuEl.hidden = true;
}

async function checkFromMenu(on) {
  hideRowMenu();
  statusEl.textContent = await setChecked(rowMenuFor.selection, on);
}

rowMenuCheckBtn.addEventListener("click", () => checkFromMenu(true).catch(showError));
rowMenuUncheckBtn.addEventListener("click", () => checkFromMenu(false).catch(showError));

/** The User Tags containing the typed text ignoring case, those starting with it first. */
function showSuggestions() {
  const typed = rowMenuTagEl.value.trim().toLowerCase();
  const matching = typed === "" ? [] : rowMenuTagNames.filter((name) => name.toLowerCase().includes(typed));
  const starts = (name) => name.toLowerCase().startsWith(typed);
  rowMenuSuggestions = [...matching.filter(starts), ...matching.filter((name) => !starts(name))].slice(0, 8);
  rowMenuSuggestionAt = -1;
  rowMenuSuggestionsEl.replaceChildren(
    ...rowMenuSuggestions.map((name, i) => {
      const li = document.createElement("li");
      li.id = `row-menu-suggestion-${i}`;
      li.role = "option";
      li.textContent = name;
      li.addEventListener("mousedown", (event) => event.preventDefault()); // keep the box focused
      li.addEventListener("click", () => addTagFromMenu(name).catch(showError));
      return li;
    }),
  );
  rowMenuTagEl.setAttribute("aria-expanded", String(rowMenuSuggestions.length > 0));
  highlightSuggestion();
  if (!rowMenuEl.hidden) keepRowMenuOnScreen();
}

function highlightSuggestion() {
  [...rowMenuSuggestionsEl.children].forEach((li, i) => li.setAttribute("aria-selected", String(i === rowMenuSuggestionAt)));
  if (rowMenuSuggestionAt < 0) rowMenuTagEl.removeAttribute("aria-activedescendant");
  else rowMenuTagEl.setAttribute("aria-activedescendant", `row-menu-suggestion-${rowMenuSuggestionAt}`);
}

rowMenuTagEl.addEventListener("input", showSuggestions);
rowMenuTagEl.addEventListener("keydown", (event) => {
  if (rowMenuSuggestions.length === 0 || (event.key !== "ArrowDown" && event.key !== "ArrowUp")) return;
  event.preventDefault();
  const step = event.key === "ArrowDown" ? 1 : -1;
  // Cycles through the suggestions and back to the typed name.
  rowMenuSuggestionAt = ((rowMenuSuggestionAt + 1 + step + rowMenuSuggestions.length + 1) % (rowMenuSuggestions.length + 1)) - 1;
  highlightSuggestion();
});
document.getElementById("row-menu-add").addEventListener("submit", (event) => {
  event.preventDefault();
  addTagFromMenu(rowMenuSuggestions[rowMenuSuggestionAt] ?? rowMenuTagEl.value).catch(showError);
});

async function addTagFromMenu(name) {
  const typed = name.trim();
  if (typed === "") return;
  hideRowMenu();
  // The core keeps an existing User Tag's spelling, so say that one.
  const tag = rowMenuTagNames.find((t) => t.toLowerCase() === typed.toLowerCase()) ?? typed;
  const changed = await changeUserTag("add_user_tag", typed, rowMenuFor.target);
  statusEl.textContent = `Added ${tag} to ${plural(changed, "Sample")}`;
}

async function removeTagFromMenu(tag, target) {
  hideRowMenu();
  if (tag.samples > 1 && !(await confirmChange(`Remove ${tag.name} from ${plural(tag.samples, "Sample")}?`, [], "Remove"))) {
    return;
  }
  const changed = await changeUserTag("remove_user_tag", tag.name, target);
  statusEl.textContent = `Removed ${tag.name} from ${plural(changed, "Sample")}`;
}

document.addEventListener("mousedown", (event) => {
  if (!rowMenuEl.contains(event.target)) hideRowMenu();
});
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape") hideRowMenu();
});
scroller.addEventListener("scroll", hideRowMenu);
window.addEventListener("blur", hideRowMenu);

// --- Crates --------------------------------------------------------------------

const crateListEl = document.getElementById("crate-list");
const crateViewEl = document.getElementById("crate-view");
const showLibraryBtn = document.getElementById("show-library");
const addToCrateTarget = document.getElementById("add-to-crate-target");
const addToCrateBtn = document.getElementById("add-to-crate");
const removeFromCrateBtn = document.getElementById("remove-from-crate");
const deleteCrateBtn = document.getElementById("delete-crate");

let crates = [];
// The id of the Crate being viewed, or null for the Library view; the list's
// query carries it as `filters.crate_id`.
let currentCrate = null;
// Whether the viewed Crate has members missing from the Library.
let crateHasMissing = false;

function showError(err) {
  statusEl.textContent = String(err);
}

async function loadChecksAndCrates() {
  await refreshCrates();
  await refreshChecks();
}

/** After a Rescan the Library view is shown; checks and Crates may have changed. */
async function afterRescan() {
  await showLibrary();
  await refreshChecks();
}

/** Say which folder on the Card a Crate uses, when that isn't its name. */
function showFolder(el, name, folder) {
  el.hidden = folder == null || folder === name;
  el.textContent = el.hidden ? "" : `Folder on the Card: /LIB/${folder}`;
}

function showCrateFolder() {
  const crate = crates.find((c) => c.id === currentCrate);
  showFolder(document.getElementById("crate-folder"), crate?.name, crate?.folder);
}

/** Reload the Crate list in the side panel and the "Add checked to" picker. */
async function refreshCrates() {
  crates = await invoke("list_crates");
  showCrateFolder();
  showLibraryBtn.classList.toggle("current", currentCrate == null && !cardView && !packView && !openedPack);
  showPacksBtn.classList.toggle("current", packView || openedPack != null);
  showCardBtn.classList.toggle("current", cardView);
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
  uploadAllBtn.disabled = uploading || crates.length === 0;
  if (onCardIn !== currentCrate) refreshOnCard().catch(showError); // after the list, which shows sooner
}

/** The Library view: every Sample matching the search and filters. */
async function showLibrary(returningTo) {
  if (!returningTo) rememberPlace("library");
  leavePacks();
  if (returningTo) setFilters(returningTo.filters);
  setView("list");
  currentCrate = null;
  filters.crate_id = null;
  crateViewEl.hidden = true;
  await refreshList();
  await refreshCrates();
}

/**
 * The Crate view: the Crate's Samples in the same list as the Library (its
 * query narrowed to the Crate), so they are auditioned, checked and filtered
 * the same way; members missing from the Library are listed apart.
 */
async function showCrate(id, returningTo) {
  const members = await invoke("crate_samples", { crateId: id });
  const crate = crates.find((c) => c.id === id);
  if (!returningTo) rememberPlace("crate", id);
  leavePacks();
  if (returningTo) setFilters(returningTo.filters);
  setView("list");
  currentCrate = id;
  crateViewEl.hidden = false;
  document.getElementById("crate-name").textContent = crate?.name ?? "";
  showCrateFolder();
  document.getElementById("rename-crate-name").value = crate?.name ?? "";
  resetDeleteButton();
  const missing = members.filter((m) => !m.sample);
  crateHasMissing = missing.length > 0;
  filters.crate_id = id;
  await refreshList();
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
    await refreshOnCard();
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
    const deleted = currentCrate;
    await invoke("delete_crate", { crateId: deleted });
    await showLibrary();
    // A new Crate may get the deleted one's id.
    pastPlaces = pastPlaces.filter((p) => !(p.view === "crate" && p.id === deleted));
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

// --- Going back --------------------------------------------------------------------
// The mouse's back button returns to the view shown before; a list comes back with
// the search, filters, expanded groups and scroll it was left with.

const MOUSE_BACK = 3;
let pastPlaces = []; // the latest last

function shownFilters() {
  return { ...filters, tags: [...filters.tags], search: searchEl.value.trim() };
}

function currentPlace() {
  const place = { id: null, filters: shownFilters(), scroll: scroller.scrollTop, sort, expansions };
  if (cardView) return { ...place, view: "card", cardExpanded };
  if (packView) return { ...place, view: "packs" };
  if (openedPack) return { ...place, view: "pack", id: openedPack.path };
  if (currentCrate != null) return { ...place, view: "crate", id: currentCrate };
  return { ...place, view: "library" };
}

function samePlace(a, b) {
  return a.view === b.view && a.id === b.id;
}

/** Keep the place being left for `view`, unless that is the one already shown. */
function rememberPlace(view, id = null) {
  const here = currentPlace();
  if (!samePlace(here, { view, id })) pastPlaces.push(here);
}

async function goBack() {
  const here = currentPlace();
  let place;
  do {
    place = pastPlaces.pop();
    if (!place) return;
  } while (samePlace(place, here));
  if (place.view === "card") await showCardView(place);
  else if (place.view === "packs") return showPacks(place); // keeps its own search and scroll
  else if (place.view === "crate") await showCrate(place.id, place);
  else if (place.view === "library") await showLibrary(place);
  else {
    const pack = (await invoke("pack_groups")).find((p) => p.path === place.id);
    if (!pack) return goBack(); // gone since a Rescan
    await openPack(pack, place);
  }
  if (place.view !== "card") {
    if (sort !== place.sort) return; // the rows it was scrolled to are elsewhere now
    await reopenGroups(place);
  }
  if (samePlace(currentPlace(), place)) scroller.scrollTop = place.scroll;
}

async function reopenGroups(place) {
  const asked = generation;
  for (const { top, id } of place.expansions) {
    const row = await ensureRow({ top, member: -1 });
    if (asked !== generation || !samePlace(currentPlace(), place)) return;
    if (groupOf(row)?.id === id) await setExpanded(top, true);
  }
}

// Presses run one after another, so each goes back from where the last one ended.
let goingBack = Promise.resolve();
window.addEventListener("mouseup", (event) => {
  if (event.button !== MOUSE_BACK) return;
  event.preventDefault();
  if (rowDrag || document.querySelector("dialog[open]")) return;
  goingBack = goingBack.then(goBack).catch(showError);
});

// --- Dragging to a Crate ----------------------------------------------------------
// A drag from a row in a Selection of two or more carries the Selection; from
// another row, that row alone. The pointer is captured by the list's body, as
// the rows themselves are redrawn whenever the list scrolls.

const cratePanelEl = document.querySelector(".crates");
const dragLabelEl = document.getElementById("drag-label");
// Further than for a column edge: a click plays, and a shaky one still should.
const ROW_DRAG_THRESHOLD = 8;
const PANEL_SCROLL_EDGE = 24; // pixels from the panel's top or bottom that scroll it
const PANEL_SCROLL_STEP = 8; // pixels per frame
// The press being followed until its button is up. Its `state` is "pressed", then
// "dragging", or "cancelled" once it can no longer be dropped.
let rowDrag = null;
let escapeCancelledDrag = false; // so the key's repeats don't go on to clear the Selection

samplesEl.addEventListener("pointerdown", (event) => {
  if (event.button !== 0 || event.target.matches("input")) return;
  const tr = event.target.closest("tr[data-v]");
  if (!tr) return;
  const { pointerId, clientX: x, clientY: y } = event;
  rowDrag = { pointerId, startX: x, startY: y, x, y, pos: positionAt(Number(tr.dataset.v)), generation, state: "pressed" };
});

document.addEventListener("pointermove", (event) => {
  if (rowDrag?.pointerId !== event.pointerId) return;
  if (!(event.buttons & 1)) return endRowDrag(); // released unseen
  rowDrag.x = event.clientX;
  rowDrag.y = event.clientY;
  const far = Math.hypot(rowDrag.x - rowDrag.startX, rowDrag.y - rowDrag.startY) >= ROW_DRAG_THRESHOLD;
  if (rowDrag.state === "pressed" && far) startRowDrag();
});

document.addEventListener("pointerup", (event) => {
  if (rowDrag?.pointerId !== event.pointerId) return;
  const drag = rowDrag;
  const crateId = drag.state === "dragging" ? crateAt(event.clientX, event.clientY)?.dataset.crateId : undefined;
  endRowDrag();
  if (drag.state === "pressed") return;
  // The click that follows the release is part of the drag.
  const swallow = (click) => click.stopPropagation();
  window.addEventListener("click", swallow, { capture: true });
  setTimeout(() => window.removeEventListener("click", swallow, { capture: true }));
  if (crateId !== undefined) dropOnCrate(Number(crateId), drag).catch(showError);
});

document.addEventListener("pointercancel", (event) => {
  if (rowDrag?.pointerId === event.pointerId) endRowDrag();
});

// Ahead of the page's own Escape, which would clear the Selection.
window.addEventListener(
  "keydown",
  (event) => {
    if (event.key !== "Escape") return;
    const dragged = rowDrag != null && rowDrag.state !== "pressed";
    escapeCancelledDrag = dragged || (escapeCancelledDrag && event.repeat);
    if (!escapeCancelledDrag) return;
    event.preventDefault();
    event.stopPropagation();
    if (dragged) rowDrag.state = "cancelled";
    hideRowDrag();
  },
  { capture: true },
);

function startRowDrag() {
  const drag = rowDrag;
  const row = rowOf(drag.pos);
  if (!row || drag.generation !== generation) {
    drag.state = "cancelled"; // still loading, or no longer the row pressed
    return;
  }
  const whole = selection.size > 1 && inSelection(drag.pos);
  drag.state = "dragging";
  drag.selection = rowSelection(whole ? [...selection.values()] : [drag.pos]);
  samplesEl.setPointerCapture(drag.pointerId);
  document.body.classList.add("dragging-samples");
  dragLabelEl.textContent = whole ? "Selection" : (groupOf(row)?.name ?? row.name);
  dragLabelEl.hidden = false;
  if (whole || groupOf(row)) {
    invoke("count_taken", { selection: drag.selection })
      .then((count) => rowDrag === drag && (dragLabelEl.textContent = plural(count, "Sample")))
      .catch(showError);
  }
  followRowDrag();
}

/** Each frame of a drag: the label, the Crate under the pointer, and the panel's scrolling. */
function followRowDrag() {
  if (rowDrag?.state !== "dragging") return;
  const { x, y } = rowDrag;
  dragLabelEl.style.left = `${Math.min(x + 12, innerWidth - dragLabelEl.offsetWidth)}px`;
  dragLabelEl.style.top = `${Math.min(y + 12, innerHeight - dragLabelEl.offsetHeight)}px`;
  const panel = cratePanelEl.getBoundingClientRect();
  if (x >= panel.left && x < panel.right) {
    if (y < panel.top + PANEL_SCROLL_EDGE) cratePanelEl.scrollTop -= PANEL_SCROLL_STEP;
    else if (y > panel.bottom - PANEL_SCROLL_EDGE) cratePanelEl.scrollTop += PANEL_SCROLL_STEP;
  }
  showDropTarget(crateAt(x, y));
  requestAnimationFrame(followRowDrag);
}

function crateAt(x, y) {
  return document.elementFromPoint(x, y)?.closest("[data-crate-id]");
}

function showDropTarget(target) {
  for (const button of crateListEl.querySelectorAll("[data-crate-id]")) button.classList.toggle("drop-target", button === target);
}

function hideRowDrag() {
  document.body.classList.remove("dragging-samples");
  dragLabelEl.hidden = true;
  showDropTarget(null);
}

function endRowDrag() {
  rowDrag = null;
  hideRowDrag();
}

async function dropOnCrate(crateId, drag) {
  if (drag.generation !== generation || rowHolds.size > 0) {
    statusEl.textContent = "The list was changing during the drag, so nothing was added. Drag again.";
    return;
  }
  const name = crates.find((c) => c.id === crateId)?.name;
  const addition = await invoke("add_selected_to_crate", { crateId, selection: drag.selection });
  await refreshCrates();
  statusEl.textContent = describeAddition(addition, name);
}

function describeAddition({ added, already_in: already }, name) {
  if (added > 0) return `Added ${plural(added, "Sample")} to ${name}${already > 0 ? ` (${already.toLocaleString()} already in it)` : ""}`;
  return already === 1 ? `That Sample is already in ${name}` : `All ${plural(already, "Sample")} are already in ${name}`;
}

// --- Pack view -------------------------------------------------------------------
// Every Pack-group as a card. Opening one shows its Samples in the Library list,
// narrowed by `filters.pack_group`. The cards and an opened Pack have a search
// and filters of their own; the Library's are put back on leaving.

const showPacksBtn = document.getElementById("show-packs");
const packViewEl = document.getElementById("pack-view");
const packCardsEl = document.getElementById("pack-cards");
const packKindEl = document.getElementById("pack-kind-filter");
const noPacksEl = document.getElementById("no-packs");
const openedPackEl = document.getElementById("opened-pack");
const NO_FILTERS = { search: "", tags: [], pack: null, sound_type: null };
let packView = false;
// The Pack-group whose Samples the list shows, or null.
let openedPack = null;
let packGroups = [];
let highlightedPack = null; // by path
let packsOnCard = {}; // how many Samples of each Pack-group, by path
// Kept while a Pack is open, so going back finds the cards as they were.
let packSearch = "";
let packKind = "";
let packScroll = 0;
// The Library's filters while the cards or an opened Pack are shown, else null.
let savedLibraryFilters = null;

async function showPacks(returningTo) {
  if (packView) return;
  if (!returningTo) rememberPlace("packs");
  savedLibraryFilters ??= shownFilters();
  openedPack = null;
  currentCrate = null;
  filters.pack_group = null;
  filters.crate_id = null;
  setView("packs");
  resetList();
  setFilters(NO_FILTERS);
  searchEl.value = packSearch;
  drawPacks();
  if (packGroups.length === 0) noPacksEl.hidden = true; // not known until the core answers
  refreshPacksOnCard().catch(showError);
  scroller.scrollTop = packScroll;
  const found = await invoke("pack_groups");
  if (packView) {
    packGroups = found;
    showPackKinds();
    drawPacks();
  }
  await refreshCrates();
}

async function openPack(pack, returningTo) {
  if (!returningTo) rememberPlace("pack", pack.path);
  savedLibraryFilters ??= shownFilters();
  openedPack = pack;
  currentCrate = null;
  filters.pack_group = pack.path;
  filters.crate_id = null;
  setView("list");
  crateViewEl.hidden = true;
  setFilters(returningTo ? returningTo.filters : NO_FILTERS);
  document.getElementById("opened-pack-name").textContent = pack.name;
  document.getElementById("opened-pack-folder").textContent = packFolder(pack);
  await refreshList();
  await refreshCrates();
}

function openHighlightedPack() {
  const pack = shownPacks().find((p) => p.path === highlightedPack);
  if (pack) openPack(pack).catch(showError);
}

/** Put the Library's own filters back, if the Pack view had replaced them. */
function leavePacks() {
  if (!savedLibraryFilters) return;
  openedPack = null;
  filters.pack_group = null;
  setFilters(savedLibraryFilters);
  savedLibraryFilters = null;
}

// Kinds of Pack, each with the Sound Types that make a Pack one.
const PACK_KINDS = {
  Drums: ["KICK", "SNARE", "CLAP", "HAT", "CYMBAL", "TOM", "PERC"],
  Synths: ["BASS", "SYNTH", "PAD", "KEYS"],
  Loops: ["LOOP"],
  FX: ["FX"],
  Vocals: ["VOX"],
  Other: ["OTHER"],
};
const PACK_KIND_SHARE = 0.25;

/** The kinds making up at least a quarter of a Pack, largest first. */
function packKinds(pack) {
  const total = pack.sound_types.reduce((sum, [, n]) => sum + n, 0);
  return Object.entries(PACK_KINDS)
    .map(([kind, types]) => [kind, pack.sound_types.reduce((sum, [t, n]) => sum + (types.includes(t) ? n : 0), 0)])
    .filter(([, n]) => n >= total * PACK_KIND_SHARE)
    .sort((a, b) => b[1] - a[1])
    .map(([kind]) => kind);
}

function packMix(pack, most = Infinity) {
  const total = pack.sound_types.reduce((sum, [, n]) => sum + n, 0);
  return pack.sound_types
    .slice(0, most)
    .map(([type, n]) => `${type} ${n * 100 < total ? "<1" : Math.round((n / total) * 100)}%`)
    .join(" · ");
}

function shownPacks() {
  const words = packSearch.toLowerCase().split(/\s+/);
  return packGroups.filter(
    (p) => words.every((w) => p.path.toLowerCase().includes(w)) && (packKind === "" || packKinds(p).includes(packKind)),
  );
}

function showPackKinds() {
  const present = new Set(packGroups.flatMap(packKinds));
  if (packGroups.length > 0 && !present.has(packKind)) packKind = "";
  const kinds = Object.keys(PACK_KINDS).filter((kind) => present.has(kind));
  packKindEl.replaceChildren(new Option("All kinds", ""), ...kinds.map((kind) => new Option(kind)));
  packKindEl.value = packKind;
}

/** Who made a Pack: the Library Root's folder it is in, or "". */
function packMaker(pack) {
  return pack.path.includes("/") ? pack.path.split("/")[0] : "";
}

/** What tells a Pack from another of the same name, or "". */
function packFolder(pack) {
  return pack.shared_name_folder === "" ? "Library Root" : (pack.shared_name_folder ?? "");
}

function drawPacks() {
  packSearch = searchEl.value.trim();
  const shown = shownPacks();
  packCardsEl.replaceChildren(...shown.map(packCard));
  noPacksEl.hidden = shown.length > 0;
  noPacksEl.textContent =
    packGroups.length > 0 ? "No Packs match." : "No Packs yet. Choose a Library Root, then press Rescan.";
  countEl.textContent = plural(shown.length, "Pack");
}

function packCard(pack) {
  const li = document.createElement("li");
  li.className = "pack-card";
  li.tabIndex = 0;
  li.dataset.path = pack.path;
  li.classList.toggle("selected", pack.path === highlightedPack);
  const name = document.createElement("h3");
  name.textContent = pack.name;
  const folder = document.createElement("span");
  folder.className = "folder hint";
  folder.textContent = packFolder(pack) || packMaker(pack);
  const kinds = document.createElement("div");
  kinds.className = "kinds";
  kinds.textContent = packKinds(pack).join(" + ") || "Mixed";
  const mix = document.createElement("div");
  mix.className = "counts";
  mix.textContent = packMix(pack, 3);
  mix.title = packMix(pack);
  const onCardEl = document.createElement("span");
  onCardEl.className = "on-card";
  showPackOnCard(onCardEl, pack);
  const foot = document.createElement("div");
  foot.className = "foot";
  const counts = document.createElement("div");
  counts.className = "counts";
  counts.textContent = `${plural(pack.sample_count, "Sample")} · ${plural(pack.row_count, "row")}`;
  const box = document.createElement("input");
  box.type = "checkbox";
  box.setAttribute("aria-label", `Check ${pack.name}`);
  showPackCheck(box, pack);
  box.addEventListener("change", () => checkPack(pack.path, box.checked).catch(showError));
  const addBtn = document.createElement("button");
  addBtn.type = "button";
  addBtn.textContent = "Add to Crate…";
  addBtn.addEventListener("click", () => showPackToCrate(pack));
  foot.append(addBtn, box);
  li.append(name, folder, kinds, mix, counts, onCardEl, foot);
  return li;
}

function showPackCheck(box, pack) {
  box.checked = pack.fully_checked;
  box.indeterminate = pack.checked_count > 0 && !box.checked;
}

function showPackOnCard(el, pack) {
  const n = packsOnCard[pack.path] ?? 0;
  if (n === 0) el.textContent = "";
  else if (n === pack.sample_count) el.textContent = "all on Card";
  else el.textContent = `${n.toLocaleString()} of ${pack.sample_count.toLocaleString()} on Card`;
}

/** Read what is on the Card again and show it on the cards, leaving them in place. */
async function refreshPacksOnCard() {
  try {
    packsOnCard = await invoke("packs_on_card");
  } catch (err) {
    packsOnCard = {};
    throw err;
  } finally {
    const byPath = new Map(packGroups.map((p) => [p.path, p]));
    for (const card of packCardsEl.children) {
      const pack = byPath.get(card.dataset.path);
      if (pack) showPackOnCard(card.querySelector(".on-card"), pack);
    }
  }
}

async function checkPack(path, on) {
  try {
    await invoke(on ? "check_matching" : "uncheck_matching", { query: { pack_group: path } });
  } finally {
    await refreshChecks();
  }
}

/** Read the checked counts again, leaving the cards in place so focus stays put. */
async function refreshPackChecks() {
  packGroups = await invoke("pack_groups");
  const byPath = new Map(packGroups.map((p) => [p.path, p]));
  for (const card of packCardsEl.children) {
    const pack = byPath.get(card.dataset.path);
    if (pack) showPackCheck(card.querySelector("input"), pack);
  }
}

function highlightPack(event) {
  const card = event.target.closest(".pack-card");
  if (!card) return;
  highlightedPack = card.dataset.path;
  for (const el of packCardsEl.children) el.classList.toggle("selected", el === card);
}

packKindEl.addEventListener("change", () => {
  packKind = packKindEl.value;
  packKindEl.blur();
  drawPacks();
  scroller.scrollTop = 0;
});
packCardsEl.addEventListener("click", highlightPack);
packCardsEl.addEventListener("focusin", highlightPack);
packCardsEl.addEventListener("dblclick", (event) => {
  if (event.target.closest(".pack-card") && !event.target.matches("input, button")) openHighlightedPack();
});
showPacksBtn.addEventListener("click", () => {
  showPacksBtn.blur(); // so Enter opens the highlighted Pack
  showPacks().catch(showError);
});
document.getElementById("back-to-packs").addEventListener("click", () => showPacks().catch(showError));

// --- Adding a whole Pack to a Crate ------------------------------------------------

const packCrateDialogEl = document.getElementById("pack-crate-dialog");
const packCrateNewEl = document.getElementById("pack-crate-new");
const packCrateExistingEl = document.getElementById("pack-crate-existing");
const packCrateNameEl = document.getElementById("pack-crate-name");
const packCratePickEl = document.getElementById("pack-crate-pick");
const packCrateTypesEl = document.getElementById("pack-crate-types");
const packCrateTotalEl = document.getElementById("pack-crate-total");
const packCrateErrorEl = document.getElementById("pack-crate-error");
const packCrateOkBtn = document.getElementById("pack-crate-ok");
let packToAdd = null;
let packLeaveOut = new Set(); // Sound Types
// What the Pack would add to the Crate picked, by Sound Type.
let packCounts = [];
let packCountsAsked = 0;

function showPackToCrate(pack) {
  packToAdd = pack;
  packLeaveOut = new Set();
  packCounts = [];
  document.getElementById("pack-crate-title").textContent = `Add ${pack.name} to a Crate`;
  document.getElementById("pack-crate-folder").textContent = packFolder(pack);
  packCrateNewEl.checked = true;
  packCrateNameEl.value = pack.name;
  packCrateExistingEl.disabled = crates.length === 0;
  packCratePickEl.replaceChildren(...crates.map((c) => new Option(c.name, c.id)));
  packCrateTypesEl.hidden = true;
  packCrateDialogEl.showModal();
  packCrateNameEl.select();
  countPack();
}

/** Count what would be added to the Crate now picked; it can be confirmed only once that is known. */
async function countPack() {
  const asked = ++packCountsAsked;
  packCrateNameEl.disabled = !packCrateNewEl.checked;
  packCratePickEl.disabled = packCrateNewEl.checked;
  packCrateOkBtn.disabled = true;
  packCrateErrorEl.textContent = "";
  packCrateTotalEl.textContent = "Counting…";
  const into = packCrateNewEl.checked ? null : Number(packCratePickEl.value);
  try {
    const counts = await invoke("pack_sound_types", { packGroup: packToAdd.path, into });
    if (asked !== packCountsAsked) return;
    packCounts = counts;
  } catch (err) {
    if (asked !== packCountsAsked) return;
    packCrateTotalEl.textContent = "";
    packCrateErrorEl.textContent = `Can't add: ${err}`;
    return;
  }
  packCrateTypesEl.querySelectorAll("label").forEach((label) => label.remove());
  packCrateTypesEl.append(...packCounts.map(packTypeLabel));
  packCrateTypesEl.hidden = false;
  showPackTotal();
}

function packTypeLabel({ sound_type, samples }) {
  const label = document.createElement("label");
  const box = document.createElement("input");
  box.type = "checkbox";
  box.checked = !packLeaveOut.has(sound_type);
  box.addEventListener("change", () => {
    if (box.checked) packLeaveOut.delete(sound_type);
    else packLeaveOut.add(sound_type);
    showPackTotal();
  });
  const count = document.createElement("span");
  count.className = "count";
  count.textContent = samples.toLocaleString();
  label.append(box, sound_type, count);
  return label;
}

function showPackTotal() {
  const included = packCounts.filter((t) => !packLeaveOut.has(t.sound_type));
  const already = included.reduce((n, t) => n + t.already_in, 0);
  const toAdd = included.reduce((n, t) => n + t.samples, 0) - already;
  packCrateOkBtn.disabled = toAdd === 0;
  if (included.length === 0) packCrateTotalEl.textContent = "Nothing to add: choose a Sound Type.";
  else if (toAdd === 0) packCrateTotalEl.textContent = "Nothing to add: every one of these Samples is already in this Crate.";
  else
    packCrateTotalEl.textContent = `${plural(toAdd, "Sample")} will be added${already > 0 ? ` (${already.toLocaleString()} already in this Crate)` : ""}`;
}

async function addPackToCrate() {
  const pack = { packGroup: packToAdd.path, leaveOut: [...packLeaveOut] };
  packCrateOkBtn.disabled = true;
  packCrateErrorEl.textContent = "";
  let done;
  try {
    if (packCrateNewEl.checked) {
      const { name, sample_count } = await invoke("create_crate_from_pack", { name: packCrateNameEl.value, ...pack });
      done = `Created the Crate ${name} with ${plural(sample_count, "Sample")}`;
    } else {
      const crateId = Number(packCratePickEl.value);
      const name = crates.find((c) => c.id === crateId)?.name;
      done = describeAddition(await invoke("add_pack_to_crate", { crateId, ...pack }), name);
    }
  } catch (err) {
    packCrateErrorEl.textContent = `Can't add: ${err}`;
    packCrateOkBtn.disabled = false;
    return;
  }
  packCrateDialogEl.close();
  await refreshCrates();
  statusEl.textContent = done;
}

document.getElementById("pack-crate-form").addEventListener("submit", (event) => {
  event.preventDefault();
  addPackToCrate().catch(showError);
});
for (const el of [packCrateNewEl, packCrateExistingEl, packCratePickEl]) el.addEventListener("change", countPack);
packCrateNameEl.addEventListener("input", () => (packCrateErrorEl.textContent = ""));
packCrateDialogEl.addEventListener("close", () => packCountsAsked++); // drops an answer still on its way
document.getElementById("pack-crate-cancel").addEventListener("click", () => packCrateDialogEl.close());
document.getElementById("add-pack-to-crate").addEventListener("click", () => showPackToCrate(openedPack));

// --- M8 Card and Upload ----------------------------------------------------------
// The Card is chosen once and found again by its volume identity, whatever
// drive letter it gets; its status is read again whenever the window regains
// focus, so plugging it in while the app runs is noticed.

const cardStatusEl = document.getElementById("card-status");
const chooseCardBtn = document.getElementById("choose-card");
const drivePickerEl = document.getElementById("drive-picker");
const useDriveBtn = document.getElementById("use-drive");
const uploadStatusEl = document.getElementById("upload-status");
const uploadCrateBtn = document.getElementById("upload-crate");
const uploadAllBtn = document.getElementById("upload-all");
const cancelUploadBtn = document.getElementById("cancel-upload");
let uploading = false;

function driveName(drive) {
  return `${drive.label ? `“${drive.label}” ` : ""}${drive.root}`;
}

async function refreshCard() {
  if (!cardChoice) {
    cardStatusEl.textContent = "not chosen";
    return;
  }
  const card = await invoke("card");
  cardStatusEl.textContent = card
    ? `${driveName(card)}, ${formatSize(card.free_bytes)} free of ${formatSize(card.total_bytes)}`
    : `“${cardChoice.label}” is not plugged in`;
}

async function pickDrive() {
  const drives = await invoke("list_drives");
  if (drives.length === 0) {
    cardStatusEl.textContent = "no drives found: plug in the Card";
    return;
  }
  drivePickerEl.replaceChildren(
    ...drives.map((d) => {
      const option = document.createElement("option");
      option.value = d.volume_id;
      option.textContent = `${driveName(d)}${d.removable ? "" : " (not removable)"}, ${formatSize(d.free_bytes)} free`;
      return option;
    }),
  );
  if (cardChoice && drives.some((d) => d.volume_id === cardChoice.volume_id)) drivePickerEl.value = cardChoice.volume_id;
  drivePickerEl.hidden = useDriveBtn.hidden = false;
}

async function useDrive() {
  await invoke("choose_card", { volumeId: drivePickerEl.value });
  drivePickerEl.hidden = useDriveBtn.hidden = true;
  showSettings(await invoke("get_settings"));
  await refreshCard();
  await refreshOnCard();
}

const FAILURES_SHOWN = 5;

function describeUpload(summary) {
  const count = (list) => list.length.toLocaleString();
  const parts = `${count(summary.added)} added, ${count(summary.skipped)} skipped (already in their Crate's folder), ${count(summary.failed)} failed`;
  const failures = summary.failed.slice(0, FAILURES_SHOWN).map((f) => `“${f.crate_name}”, ${f.sample_id}: ${f.reason}.`);
  const more = summary.failed.length - failures.length;
  if (more > 0) failures.push(`and ${more.toLocaleString()} more.`);
  const joined = summary.added.filter((f) => f.joined).length;
  const reminder = joined > 0 ? [`On the M8, set SLICE to FILE for ${joined === 1 ? "the Multisample" : `the ${joined.toLocaleString()} Multisamples`} added (names ending in C0-C5).`] : [];
  return [`Upload ${summary.cancelled ? "cancelled" : "done"}: ${parts}.`, ...reminder, ...failures].join(" ");
}

function setUploading(on) {
  uploading = on;
  uploadCrateBtn.disabled = on;
  uploadAllBtn.disabled = on || crates.length === 0;
  cancelUploadBtn.hidden = !on;
  cancelUploadBtn.disabled = false;
}

/** Upload a Crate, or every Crate if `crateId` is null. */
async function upload(crateId) {
  setUploading(true);
  uploadStatusEl.textContent = "Uploading…";
  try {
    uploadStatusEl.textContent = describeUpload(
      await (crateId == null ? invoke("upload_all") : invoke("upload", { crateId })),
    );
  } catch (err) {
    uploadStatusEl.textContent = `Upload refused: ${err}`;
  } finally {
    setUploading(false);
    await refreshCrates(); // a first Upload fixes the Crate's folder
    await refreshChecks();
    await refreshCard();
    await refreshOnCard();
    if (cardView) await showCardContents();
  }
}

// --- Confirming an Upload ----------------------------------------------------------
// Of one Crate, or of every Crate at once when `crateId` is null.

const uploadDialogEl = document.getElementById("upload-dialog");
const uploadOkBtn = document.getElementById("upload-ok");
const uploadReasonEl = document.getElementById("upload-reason");
const uploadTotalsEl = document.getElementById("upload-totals");
const uploadCratesEl = document.getElementById("upload-crates");
const uploadNotInLibraryEl = document.getElementById("upload-not-in-library");
const uploadFolderEl = document.getElementById("upload-folder");
let previewAsked = 0;

async function confirmUpload(crateId) {
  const name = crates.find((c) => c.id === crateId)?.name;
  const what = crateId == null ? "all Crates" : `“${name}”`;
  document.getElementById("upload-title").textContent = `Upload ${what} to the Card`;
  document.getElementById("upload-crates-label").hidden = uploadCratesEl.hidden = crateId != null;
  uploadTotalsEl.hidden = true;
  uploadFolderEl.hidden = true;
  uploadDialogEl.returnValue = "";
  uploadDialogEl.showModal();
  const closed = new Promise((resolve) => uploadDialogEl.addEventListener("close", resolve, { once: true }));
  previewUpload(crateId, name).then(() => {
    if (!uploadOkBtn.disabled) uploadOkBtn.focus();
  });
  await closed;
  previewAsked++; // drops an answer still on its way
  if (uploadDialogEl.returnValue === "ok") await upload(crateId);
}

/** Show what the Upload would do now; it can be started only once that is known. */
async function previewUpload(crateId, name) {
  const asked = ++previewAsked;
  uploadOkBtn.disabled = true;
  uploadReasonEl.textContent = "Reading the Card…";
  let preview;
  try {
    preview = await (crateId == null ? invoke("preview_upload_all") : invoke("preview_upload", { crateId }));
  } catch (err) {
    if (asked === previewAsked) uploadReasonEl.textContent = `Can't Upload: ${err}`;
    return;
  }
  if (asked !== previewAsked) return;
  uploadTotalsEl.hidden = false;
  showFolder(uploadFolderEl, name, preview.folder);
  const empty = crates.length - preview.crates;
  uploadCratesEl.textContent = `${preview.crates}${empty > 0 ? ` (${empty} more with nothing to Upload)` : ""}`;
  document.getElementById("upload-to-copy").textContent = plural(preview.to_copy, "file");
  document.getElementById("upload-skipped").textContent = plural(preview.skipped, "file");
  uploadNotInLibraryEl.textContent = plural(preview.not_in_library, "Sample");
  document.getElementById("upload-not-in-library-label").hidden = uploadNotInLibraryEl.hidden = preview.not_in_library === 0;
  document.getElementById("upload-needed").textContent = formatSize(preview.bytes_needed);
  document.getElementById("upload-free").textContent = formatSize(preview.free_bytes);
  uploadReasonEl.textContent = whyNoUpload(preview, crateId == null ? "your Crates" : "this Crate");
  uploadOkBtn.disabled = uploadReasonEl.textContent !== "";
}

function whyNoUpload(preview, whose) {
  if (!preview.fits) return `Not enough room: it needs ${formatSize(preview.bytes_needed - preview.free_bytes)} more.`;
  if (preview.to_copy > 0) return "";
  if (preview.skipped === 0) return `Nothing to copy: no Sample of ${whose} is in the Library.`;
  return `Nothing to copy: every Sample of ${whose} in the Library is already in its Crate's folder on the Card.`;
}

document.getElementById("upload-cancel").addEventListener("click", () => uploadDialogEl.close());

window.__TAURI__.event.listen("upload-progress", ({ payload: p }) => {
  if (uploading && !cancelUploadBtn.disabled)
    uploadStatusEl.textContent = `Uploading ${p.files_done} of ${p.files_total} (${formatSize(p.bytes_done)} of ${formatSize(p.bytes_total)}), now “${p.crate_name}”`;
});

chooseCardBtn.addEventListener("click", () => pickDrive().catch(showError));
useDriveBtn.addEventListener("click", () => useDrive().catch(showError));
cancelUploadBtn.addEventListener("click", () => {
  cancelUploadBtn.disabled = true;
  uploadStatusEl.textContent = "Cancelling…";
  invoke("cancel_upload").catch(showError);
});
uploadCrateBtn.addEventListener("click", () => confirmUpload(currentCrate).catch(showError));
uploadAllBtn.addEventListener("click", () => confirmUpload(null).catch(showError));
window.addEventListener("focus", () =>
  Promise.all([refreshCard(), refreshOnCard(), cardView ? showCardContents() : null]).catch(showError),
);

// --- Card view and Remove ----------------------------------------------------------
// The Card is read afresh each time the view is shown or the window regains
// focus; the core reconciles it with the record file. Files are auditioned
// straight from the Card. Remove is the only way anything leaves the Card, so
// it asks for a second click after warning that songs may break.

const showCardBtn = document.getElementById("show-card");
const cardViewEl = document.getElementById("card-view");
const cardManagedEl = document.getElementById("card-managed");
const cardMessageEl = document.getElementById("card-message");
const checkLeftCrateBtn = document.getElementById("check-left-crate");
const removeCheckedBtn = document.getElementById("remove-checked");
const removeWarningEl = document.getElementById("remove-warning");
let cardView = false;
// The Samples marked as on the Card: anywhere on it, or in a Crate view only in
// that Crate's own folder. `onCardIn` is the Crate they were read for, or null.
let onCard = new Set();
let onCardIn = null;
// What a Card file's state column says, and its tooltip.
const CARD_FILE_FLAGS = {
  missing: ["missing", "In the record file, but not on the Card"],
  unrecognised: ["unrecognised", "On the Card, but not put there by an Upload"],
};
const LEFT_CRATE_FLAG = ["No longer in this Crate", "Its Sample was taken out of the Crate after it was Uploaded"];
// Card paths checked in the Card view, and the one being auditioned.
let cardChecked = new Set();
let cardSelected = null;
// The Crate folders as last read, in the order their rows are drawn, and the
// keys of the expanded ones.
let crateFolders = [];
let cardExpanded = new Set();
// Card paths of files whose Sample is no longer in the Crate whose folder they are in.
let leftCrate = [];

async function refreshOnCard() {
  const crateId = currentCrate;
  if (onCardIn !== crateId) {
    onCardIn = crateId;
    onCard = new Set();
  }
  if (packView) await refreshPacksOnCard();
  const ids = await (crateId == null ? invoke("samples_on_card") : invoke("crate_samples_on_card", { crateId }));
  if (onCardIn !== crateId) return; // another view was opened meanwhile
  onCard = new Set(ids);
  renderRows();
}

/** Show the Sample `"list"`, the Pack view's cards (`"packs"`) or the `"card"` view. */
function setView(view) {
  if (packView) packScroll = scroller.scrollTop;
  cardView = view === "card";
  packView = view === "packs";
  const list = view === "list";
  cardViewEl.hidden = !cardView;
  packViewEl.hidden = !packView;
  document.querySelector("main > .checks").hidden = cardView;
  checkShownBtn.hidden = packView;
  for (const el of document.querySelectorAll("main > .bulk-tag, main > .library")) el.hidden = !list;
  if (!list) crateViewEl.hidden = true;
  emptyEl.hidden = !list || total > 0;
  openedPackEl.hidden = openedPack == null;
  packEl.hidden = packView || openedPack != null;
  for (const el of [soundTypeEl, tagInputEl, document.getElementById("tag-filters")]) el.hidden = packView;
  packKindEl.hidden = !packView;
  searchEl.placeholder = packView ? "Search Packs by name and maker" : "Search name and path";
  searchEl.setAttribute("aria-label", searchEl.placeholder);
}

async function showCardView(returningTo) {
  if (!returningTo) rememberPlace("card");
  resetList(); // its rows and Selection belong to the view being left
  leavePacks();
  setView("card");
  currentCrate = null;
  filters.crate_id = null;
  cardChecked = new Set();
  cardSelected = null;
  cardExpanded = new Set(returningTo?.cardExpanded);
  crateFolders = []; // not the rows of the last visit while the Card is read
  cardManagedEl.replaceChildren();
  await refreshCrates();
  await showCardContents();
}

/** Read the Card and draw what is on it; checks of files still there are kept. */
async function showCardContents() {
  disarmRemove();
  let contents;
  try {
    contents = await invoke("card_contents");
  } catch (err) {
    cardMessageEl.textContent = String(err);
    cardMessageEl.hidden = false;
    crateFolders = [];
    cardManagedEl.replaceChildren();
    document.getElementById("card-outside").hidden = true;
    document.getElementById("card-space").textContent = "";
    cardChecked = new Set();
    leftCrate = [];
    showCardChecks();
    return;
  }
  const files = contents.managed.flatMap(filesIn);
  leftCrate = files.filter((f) => f.left_crate).map((f) => f.card_path);
  cardChecked = new Set(files.map((f) => f.card_path).filter((p) => cardChecked.has(p)));
  document.getElementById("card-space").textContent =
    `${formatSize(contents.used_bytes)} used, ${formatSize(contents.free_bytes)} free of ${formatSize(contents.total_bytes)}`;
  cardMessageEl.hidden = files.length > 0;
  cardMessageEl.textContent = "Nothing in /LIB yet. Add Samples to a Crate and Upload it.";
  crateFolders = contents.managed;
  const focused = document.activeElement?.closest(".crate-folder .expander")?.dataset.folder;
  cardManagedEl.replaceChildren(...crateFolders.map(crateFolderElement));
  if (focused != null) {
    for (const el of cardManagedEl.querySelectorAll(".expander")) if (el.dataset.folder === focused) el.focus({ preventScroll: true });
  }
  showOutside(contents.outside);
  showCardChecks();
}

// The Card ignores case, so one folder can be written differently from one read to the next.
const folderKey = (crateFolder) => crateFolder.name.toLowerCase();
const filesIn = (crateFolder) => crateFolder.folders.flatMap((f) => f.files);

/** A Crate folder's row; its files are listed under it only while it is expanded. */
function crateFolderElement(crateFolder) {
  const section = document.createElement("section");
  section.className = "crate-folder";
  const row = document.createElement("div");
  row.className = "crate-row";
  const name = crateFolder.name || "(top of /LIB)";
  const box = document.createElement("input");
  box.type = "checkbox";
  box.title = "Check every file in this folder";
  box.setAttribute("aria-label", `Check every file in ${name}`);
  box.addEventListener("change", () => {
    box.blur();
    checkCardFiles(filesIn(crateFolder).map((f) => f.card_path), box.checked);
  });
  const heading = document.createElement("h3");
  const expander = document.createElement("button");
  expander.type = "button";
  expander.className = "expander";
  expander.dataset.folder = folderKey(crateFolder);
  expander.addEventListener("click", () => setFolderExpanded(section, crateFolder, !cardExpanded.has(folderKey(crateFolder))));
  expander.addEventListener("keydown", (event) => {
    if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
    event.preventDefault();
    setFolderExpanded(section, crateFolder, event.key === "ArrowRight");
  });
  const { totals } = crateFolder;
  const attention = [
    totals.missing && `${totals.missing.toLocaleString()} missing`,
    totals.unrecognised && `${totals.unrecognised.toLocaleString()} unrecognised`,
    totals.left_crate && `${totals.left_crate.toLocaleString()} no longer in this Crate`,
  ].filter(Boolean);
  const cell = (className, text) => {
    const span = document.createElement("span");
    span.className = className;
    span.textContent = text;
    return span;
  };
  expander.append(
    cell("toggle", ""),
    cell("name", name),
    cell("hint", folderOwner(crateFolder)),
    cell("state", attention.join(", ")),
    cell("count", plural(totals.files, "file")),
    cell("size", formatSize(totals.size)),
  );
  heading.append(expander);
  row.append(box, heading);
  section.append(row);
  drawFolderFiles(section, crateFolder);
  return section;
}

/** Whose folder it is, where its name doesn't say. */
function folderOwner({ name, crate_name }) {
  if (!name) return "files in no Crate's folder";
  if (crate_name == null) return "no Crate has this folder";
  return name === crate_name ? "" : `folder of the Crate “${crate_name}”`;
}

function setFolderExpanded(section, crateFolder, expanded) {
  if (expanded) cardExpanded.add(folderKey(crateFolder));
  else cardExpanded.delete(folderKey(crateFolder));
  drawFolderFiles(section, crateFolder);
  showCardChecks();
}

function drawFolderFiles(section, crateFolder) {
  const expanded = cardExpanded.has(folderKey(crateFolder));
  section.querySelector(".expander").setAttribute("aria-expanded", expanded);
  for (const el of section.querySelectorAll(".card-folder")) el.remove(); // the row stays, so it keeps focus
  if (expanded) section.append(...crateFolder.folders.map(cardFolderElement));
}

function cardFolderElement(folder) {
  const section = document.createElement("section");
  section.className = "card-folder";
  const heading = document.createElement("h4");
  heading.textContent = folder.name;
  heading.hidden = !folder.name;
  const table = document.createElement("table");
  table.className = "card-files";
  table.innerHTML = `<colgroup><col class="col-check"><col class="col-name"><col class="col-state"><col class="col-origin"><col class="col-size"></colgroup>`;
  const body = document.createElement("tbody");
  body.append(...folder.files.map(cardFileRow));
  table.append(body);
  section.append(heading, table);
  return section;
}

function cardFileRow(file) {
  const tr = document.createElement("tr");
  tr.dataset.cardPath = file.card_path;
  tr.classList.add(file.state);
  tr.classList.toggle("selected", file.card_path === cardSelected);
  const check = document.createElement("td");
  check.className = "check";
  const box = document.createElement("input");
  box.type = "checkbox";
  box.setAttribute("aria-label", "Check");
  box.addEventListener("change", () => {
    box.blur();
    checkCardFiles([file.card_path], box.checked);
  });
  check.append(box);
  const name = document.createElement("td");
  name.textContent = file.name;
  name.title = file.card_path;
  const state = document.createElement("td");
  state.className = "state";
  const flags = [CARD_FILE_FLAGS[file.state], file.left_crate ? LEFT_CRATE_FLAG : null].filter(Boolean);
  state.textContent = flags.map(([text]) => text).join(", ");
  state.title = flags.map(([, meaning]) => meaning).join("\n");
  const origin = document.createElement("td");
  origin.className = "path";
  origin.textContent = file.origin ?? "";
  origin.title = file.origin ?? "";
  const size = document.createElement("td");
  size.className = "size";
  size.textContent = formatSize(file.size);
  tr.append(check, name, state, origin, size);
  return tr;
}

function showOutside(outside) {
  const details = document.getElementById("card-outside");
  details.hidden = outside.length === 0;
  const bytes = outside.reduce((n, f) => n + f.size, 0);
  document.getElementById("card-outside-summary").textContent =
    `Outside /LIB: ${outside.length.toLocaleString()} ${outside.length === 1 ? "file" : "files"}, ${formatSize(bytes)}`;
  document.getElementById("card-outside-files").replaceChildren(
    ...outside.map((f) => {
      const tr = document.createElement("tr");
      const path = document.createElement("td");
      path.className = "path";
      path.textContent = f.path;
      const size = document.createElement("td");
      size.className = "size";
      size.textContent = formatSize(f.size);
      tr.append(path, size);
      return tr;
    }),
  );
}

async function auditionCardFile(cardPath) {
  stop();
  cardSelected = cardPath;
  for (const tr of cardManagedEl.querySelectorAll("tr[data-card-path]")) {
    tr.classList.toggle("selected", tr.dataset.cardPath === cardPath);
  }
  try {
    const file = await invoke("card_preview_file", { cardPath });
    if (cardSelected !== cardPath) return;
    player.src = convertFileSrc(file);
    loadedSample = null;
    await player.play();
  } catch (err) {
    if (err?.name !== "AbortError") statusEl.textContent = `Can't play: ${err}`;
  }
}

function checkCardFiles(cardPaths, checked) {
  for (const path of cardPaths) {
    if (checked) cardChecked.add(path);
    else cardChecked.delete(path);
  }
  disarmRemove();
  showCardChecks();
}

function showCardChecks() {
  for (const [i, crateFolder] of crateFolders.entries()) {
    const section = cardManagedEl.children[i];
    const files = filesIn(crateFolder);
    const checked = files.filter((f) => cardChecked.has(f.card_path)).length;
    const all = section.querySelector(".crate-row input");
    all.checked = checked === files.length;
    all.indeterminate = checked > 0 && !all.checked;
    for (const tr of section.querySelectorAll("tr[data-card-path]")) {
      tr.querySelector("input").checked = cardChecked.has(tr.dataset.cardPath);
    }
  }
  checkLeftCrateBtn.hidden = leftCrate.length === 0;
  checkLeftCrateBtn.textContent = `Check ${plural(leftCrate.length, "file")} no longer in ${leftCrate.length === 1 ? "its" : "their"} Crate`;
  removeCheckedBtn.disabled = cardChecked.size === 0;
}

function disarmRemove() {
  delete removeCheckedBtn.dataset.armed;
  removeCheckedBtn.textContent = "Remove checked from Card";
  removeWarningEl.hidden = true;
}

async function removeChecked() {
  const n = cardChecked.size;
  const files = `${n} ${n === 1 ? "file" : "files"}`;
  if (!removeCheckedBtn.dataset.armed) {
    removeCheckedBtn.dataset.armed = "true";
    removeCheckedBtn.textContent = `Click again to Remove ${files}`;
    removeWarningEl.textContent = `M8 songs that use ${n === 1 ? "this file" : "these files"} will lose ${n === 1 ? "it" : "them"}.`;
    removeWarningEl.hidden = false;
    return;
  }
  disarmRemove();
  stop();
  loadedSample = null;
  player.removeAttribute("src"); // let go of a Card file so it can be erased
  player.load();
  try {
    await invoke("remove_from_card", { cardPaths: [...cardChecked] });
    statusEl.textContent = `Removed ${files} from the Card`;
  } catch (err) {
    statusEl.textContent = `Remove failed: ${err}`;
  }
  await showCardContents();
  await refreshCard();
  await refreshOnCard();
}

cardManagedEl.addEventListener("click", (event) => {
  if (event.target.matches("input[type=checkbox]")) return;
  const tr = event.target.closest("tr[data-card-path]");
  if (tr && !tr.classList.contains("missing")) auditionCardFile(tr.dataset.cardPath);
});
showCardBtn.addEventListener("click", () => showCardView().catch(showError));
document.getElementById("refresh-card").addEventListener("click", () => showCardContents().catch(showError));
checkLeftCrateBtn.addEventListener("click", () => checkCardFiles(leftCrate, true));
removeCheckedBtn.addEventListener("click", () => removeChecked().catch(showError));

markPackBtn.addEventListener("click", () => markPack().catch((err) => (statusEl.textContent = String(err))));
chooseBtn.addEventListener("click", () => chooseRoot().catch((err) => (statusEl.textContent = String(err))));
rescanBtn.addEventListener("click", rescan);

invoke("back_up_if_due").catch((err) => (statusEl.textContent = `Automatic Backup failed: ${err}`));

(async () => {
  const settings = await invoke("get_settings");
  showSettings(settings);
  showColumnWidths(settings.column_widths);
  await loadSoundTypes();
  await showFilters(await invoke("library_filters"));
  refreshList();
  await loadChecksAndCrates();
  await refreshCard();
  await refreshOnCard();
})().catch((err) => (statusEl.textContent = String(err)));
