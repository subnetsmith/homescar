import { settle, draggable } from "./piece.js";
import { clock, el, key, list, shortcuts, sleeve } from "./list.js";
import { choose } from "./playlists.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const piece = document.getElementById("piece"), well = document.getElementById("well"), top_ = document.getElementById("top");

let songs = [], byId = new Map(), albums = [], now = null, rows = null, folders = [], lists = [], filled = [];
// where you are: a view, and an album, artist or playlist opened inside it
let view = { name: localStorage.tab ?? "albums" };

const fold = (s) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
const find = el("input", { type: "search", placeholder: "Search", ariaLabel: "Search your library", spellcheck: false, oninput: () => {
  if (view.name === "folders" || view.album || view.playlist) view = { name: "songs" };
  show();
} });
const tabs = Object.entries({ albums: "Albums", artists: "Artists", songs: "Songs", playlists: "Playlists", folders: "Folders" }).map(([name, label]) => {
  const b = el("button", { className: "key", textContent: label, onclick: () => go({ name }) });
  b.dataset.name = name;
  return b;
});
const progress = el("span", { className: "dim" });
const shut = key("Put the library away (L)", "close", () => invoke("panel", { name: "library" }));
shut.className = "key round shut";
top_.append(...tabs, progress, el("span", { className: "gap" }), find, shut);

function go(to) {
  view = to;
  localStorage.tab = to.name;
  well.scrollTop = 0;
  show();
}

const words = () => fold(find.value).split(/\s+/).filter(Boolean);
const matching = (list, text) => { const w = words(); return w.length ? list.filter((x) => w.every((q) => text(x).includes(q))) : list; };
const plural = (n, what) => `${n} ${what}${n === 1 ? "" : "s"}`;

const ids = (list) => list.map((t) => t.id);
const playFrom = (list, i) => list.length && invoke("play_tracks", { ids: ids(list), start: i });
const shuffled = async (list) => { await invoke("set_shuffle", { on: true }); playFrom(list, Math.floor(Math.random() * list.length)); };
const add = (list, next = false) => {
  invoke("enqueue", { ids: ids(list), next });
  note(`${plural(list.length, "song")} ${next ? "up next" : "added"}`);
};
let noteTimer;
const note = (text) => { progress.textContent = text; clearTimeout(noteTimer); noteTimer = setTimeout(() => (progress.textContent = ""), 2500); };

const keep = (list) => choose(well, ids(list), note);

function songRow(list, i, numbered, ...more) {
  const t = list[i];
  const r = el("div", {},
    el("span", { className: "num dim", textContent: numbered ? t.no || "" : "" }),
    el("span", { className: "grow", textContent: t.title }),
    ...(numbered && !t.mixed ? [] : [el("span", { className: "dim", style: "flex:.7", textContent: t.artist })]),
    ...(numbered ? [] : [el("span", { className: "dim", style: "flex:.7", textContent: t.album })]),
    el("span", { className: "acts" }, key("Play next", "after", () => add([t], true)), key("Add to the queue", "add", () => add([t])), key("Add to a playlist", "list", () => keep([t])), ...more),
    el("span", { className: "dim", style: "width:86px;flex:none;text-align:right", textContent: t.kind }),
    el("span", { className: "dim time", textContent: clock(t.secs) }));
  if (!numbered) r.firstChild.remove();
  r.classList.toggle("now", t.id === now?.track?.id);
  return r;
}
const songList = (list_, numbered, above) =>
  (rows = list(well, { above, count: () => list_.length, row: (i) => songRow(list_, i, numbered), enter: (i) => playFrom(list_, i) }));

const keyed = (text, onclick, on) => el("button", { className: on ? "key on" : "key", textContent: text, onclick });

const VIEWS = {
  albums() {
    let shown = matching(albums, (a) => a.text);
    if (view.artist !== undefined) shown = albums.filter((a) => a.artists.has(view.artist));
    const grid = el("div", { className: "albums" }, ...shown.map((a) => {
      const b = el("button", { className: "album", title: `${a.name || "No album"}\n${a.artist}`, onclick: () => go({ name: "albums", album: a.key, back: view }) },
        sleeve(a.songs[0].id, a.name, a.artist), el("div", { className: "name", textContent: a.name || "No album" }), el("div", { className: "dim", textContent: a.artist }));
      b.classList.toggle("now", a.songs.some((t) => t.id === now?.track?.id));
      return b;
    }));
    const all = shown.flatMap((a) => a.songs.filter((t) => t.artist === view.artist || t.album_artist === view.artist));
    const head = view.artist === undefined ? [] : [el("div", { className: "head" }, el("div", {},
      el("h1", { textContent: view.artist || "No artist" }), el("div", { className: "dim", textContent: plural(all.length, "song") }),
      el("div", { className: "keys" }, keyed("Play all", () => playFrom(all, 0), true), keyed("Add all to the queue", () => add(all)), keyed("Back", () => go({ name: "artists" })))))];
    well.replaceChildren(...head, shown.length ? grid : nothing());
  },
  album() {
    const a = albums.find((a) => a.key === view.album);
    if (!a) return go({ name: "albums" });
    const head = el("div", { className: "head" }, sleeve(a.songs[0].id, a.name, a.artist), el("div", { style: "min-width:0" },
      el("h1", { textContent: a.name || "No album" }),
      el("div", { className: "dim", textContent: [a.artist, a.songs[0].year || "", plural(a.songs.length, "song"), mins(a.songs)].filter(Boolean).join(", ") }),
      el("div", { className: "keys" }, keyed("Play", () => playFrom(a.songs, 0), true), keyed("Shuffle", () => shuffled(a.songs)), keyed("Add to the queue", () => add(a.songs)), keyed("Add to a playlist", () => keep(a.songs)), keyed("Back", () => go(view.back ?? { name: "albums" })))));
    songList(a.songs, true, head);
  },
  artists() {
    const by = new Map();
    for (const t of songs) {
      const a = by.get(t.album_artist) ?? { name: t.album_artist, songs: 0, albums: new Set() };
      a.songs++;
      a.albums.add(t.group);
      by.set(t.album_artist, a);
    }
    const shown = matching([...by.values()], (a) => fold(a.name)).sort((a, b) => !a.name - !b.name || a.name.localeCompare(b.name));
    if (!shown.length) return well.replaceChildren(nothing());
    const open = (i) => go({ name: "albums", artist: shown[i].name });
    rows = list(well, {
      count: () => shown.length,
      row: (i) => el("div", {}, el("span", { className: "grow", textContent: shown[i].name || "No artist" }),
        el("span", { className: "acts" }, key("Show albums", "next", () => open(i))),
        el("span", { className: "dim", textContent: `${plural(shown[i].albums.size, "album")}, ${plural(shown[i].songs, "song")}` })),
      enter: open,
    });
  },
  songs() {
    const shown = matching(songs, (t) => t.text);
    const head = el("div", { className: "keys", style: "padding:10px 9px 8px" }, keyed("Play all", () => playFrom(shown, 0), true),
      keyed("Shuffle", () => shuffled(shown)), el("span", { className: "dim", textContent: plural(shown.length, "song") }));
    if (shown.length) songList(shown, false, head);
    else well.replaceChildren(nothing());
  },
  playlists() {
    const shown = matching([...filled, ...lists], (p) => fold(p.name));
    const open = async () => {
      const opened = await invoke("playlist_open").catch(note);
      if (!opened) return;
      await refill();
      go({ name: "playlists", playlist: opened[0] });
      note(opened[1]);
    };
    const head = el("div", { className: "keys", style: "padding:10px 9px 8px" }, keyed("Open a playlist file...", open, !lists.length),
      el("span", { className: "dim", textContent: lists.length ? plural(lists.length, "playlist")
        : "An .m3u from another player, or a Spotify playlist saved as a .csv with Exportify. Or make one here: every song, album and queue has a button for it." }));
    const into = (i) => go({ name: "playlists", playlist: shown[i].id });
    rows = list(well, {
      above: head,
      count: () => shown.length,
      row: (i) => {
        const here = playable(shown[i]);
        return el("div", {}, el("span", { className: "grow", textContent: shown[i].name }),
          el("span", { className: "acts" }, key("Play", "play", () => playFrom(here, 0)), key("Add to the queue", "add", () => add(here)), key("Show its songs", "next", () => into(i))),
          el("span", { className: "dim", textContent: `${plural(shown[i].songs.length, "song")}, ${mins(here)}` }));
      },
      enter: into,
    });
  },
  playlist() {
    const p = lists.find((p) => p.id === view.playlist);
    if (!p) return filled.some((p) => p.id === view.playlist) ? VIEWS.filled() : go({ name: "playlists" });
    const here = playable(p), away = p.songs.length - here.length;
    const order = (places) => invoke("playlist_order", { id: p.id, order: places }).catch(note);
    const places = p.songs.map((_, i) => i), without = (i) => order(places.toSpliced(i, 1));
    const name = el("input", { type: "text", value: p.name, maxLength: 80, ariaLabel: "The playlist's name", spellcheck: false, className: "title",
      onchange: () => invoke("playlist_rename", { id: p.id, name: name.value }).catch((e) => { name.value = p.name; note(e); }),
      onkeydown: (e) => { e.stopPropagation(); if (e.key === "Escape") name.value = p.name; if (e.key === "Enter" || e.key === "Escape") name.blur(); } });
    const bin = keyed("Throw away", () => {
      if (bin.textContent === "Really?") return invoke("playlist_delete", { id: p.id }).then(() => go({ name: "playlists" }), note);
      bin.textContent = "Really?";
      setTimeout(() => (bin.textContent = "Throw away"), 4000);
    });
    const head = el("div", { className: "head" }, el("div", { style: "min-width:0;flex:1" }, name,
      el("div", { className: "dim", textContent: `${plural(p.songs.length, "song")}, ${mins(here)}${away ? `, ${away} not in your library` : ""}` }),
      el("div", { className: "keys" }, keyed("Play", () => playFrom(here, 0), true), keyed("Shuffle", () => here.length && shuffled(here)), keyed("Add to the queue", () => add(here)), bin, keyed("Back", () => go({ name: "playlists" })))));
    rows = list(well, {
      above: head,
      count: () => p.songs.length,
      row: (i) => {
        const t = byId.get(p.songs[i].track), out = key("Take out of the playlist", "close", () => without(i));
        return t ? songRow([t], 0, false, out)
          : el("div", { className: "dim" }, el("span", { className: "grow", textContent: p.songs[i].file }), el("span", { className: "acts" }, out), el("span", { textContent: "not in your library" }));
      },
      enter: (i) => { const t = byId.get(p.songs[i].track); if (t) playFrom(here, p.songs.slice(0, i).filter((s) => byId.has(s.track)).length); },
      del: without,
      move: (from, to) => order(places.toSpliced(from, 1).toSpliced(to, 0, from)),
    });
  },
  // Homescar keeps these two itself, so there is nothing to rename, reorder or throw away
  filled() {
    const p = filled.find((p) => p.id === view.playlist), here = playable(p);
    const head = el("div", { className: "head" }, el("div", {}, el("h1", { textContent: p.name }),
      el("div", { className: "dim", textContent: here.length ? `${plural(here.length, "song")}, ${mins(here)}` : p.empty }),
      el("div", { className: "keys" }, keyed("Play", () => playFrom(here, 0), true), keyed("Shuffle", () => here.length && shuffled(here)), keyed("Add to the queue", () => add(here)), keyed("Back", () => go({ name: "playlists" })))));
    rows = list(well, {
      above: head,
      count: () => here.length,
      row: (i) => {
        const r = songRow(here, i, false);
        if (p.songs[i].plays) r.lastChild.before(el("span", { className: "dim", style: "width:56px;flex:none;text-align:right", textContent: plural(p.songs[i].plays, "play") }));
        return r;
      },
      enter: (i) => playFrom(here, i),
    });
  },
  folders() {
    const music = keyed("Use my Music folder", () => grab(true), !folders.length);
    well.replaceChildren(el("div", { className: "note" },
      el("h1", { textContent: folders.length ? "Where your music is" : "Show Homescar your music" }),
      el("div", { className: "dim", textContent: "Homescar reads these folders and everything inside them. It never changes your files. Songs on a drive you unplug are hidden, and come back when the drive does." }),
      el("div", { className: "keys" }, keyed("Add a folder...", () => grab(false)), ...(folders.length ? [keyed("Look again", () => invoke("rescan"))] : [music])),
      ...folders.map((f) => el("div", { style: "display:flex;gap:10px;align-items:center;padding:4px 0" },
        el("span", { style: "flex:1;overflow-wrap:anywhere", textContent: f.path }), el("span", { className: "dim", textContent: plural(f.songs, "song") }),
        keyed("Forget", () => invoke("remove_folder", { id: f.id }))))));
  },
};
const playable = (p) => p.songs.map((s) => byId.get(s.track)).filter(Boolean);
const mins = (list) => `${Math.round(list.reduce((s, t) => s + t.secs, 0) / 60)} min`;
const nothing = () => el("div", { className: "note dim", textContent: now?.scanning ? "Looking through your folders..." : `Nothing here matches "${find.value}".` });
const grab = (music) => invoke("add_folder", { music }).catch((e) => note(e));

function show() {
  rows = null;
  well.onscroll = null;
  if (!folders.length) view = { name: "folders" };
  tabs.forEach((b) => b.classList.toggle("on", b.dataset.name === view.name));
  VIEWS[view.album !== undefined ? "album" : view.playlist ? "playlist" : view.name]();
}

// a song that isn't in `songs` yet is left out until the next refill
const fill = ([played, added]) => (filled = [
  { id: "played", name: "Most played", empty: "A song turns up here once it has played to the end, or past halfway.", songs: played.filter(([id]) => byId.has(id)).map(([track, plays]) => ({ track, plays })) },
  { id: "added", name: "Recently added", empty: "The newest songs in your folders turn up here.", songs: added.filter((id) => byId.has(id)).map((track) => ({ track })) },
]);

async function refill() {
  let auto;
  [songs, folders, lists, auto] = await Promise.all([invoke("tracks"), invoke("folders"), invoke("playlists"), invoke("filled")]);
  byId = new Map(songs.map((t) => [t.id, t]));
  fill(auto);
  const by = new Map();
  for (const t of songs) {
    t.text = fold([t.title, t.artist, t.album, t.album_artist].join(" "));
    let a = by.get(t.group);
    if (!a) by.set(t.group, (a = { key: t.group, name: t.album, artist: t.album && t.album_artist, artists: new Set(), songs: [], text: "" }));
    a.songs.push(t);
    a.artists.add(t.album_artist).add(t.artist);
    a.text += `${t.text} `;
  }
  albums = [...by.values()];
  // a compilation lists who plays each song; an ordinary album doesn't need to
  for (const a of albums) if (a.artists.size > 1) a.songs.forEach((t) => (t.mixed = true));
  const top = well.scrollTop;
  show();
  well.scrollTop = top;
}

function hear(state) {
  const changed = state.track?.id !== now?.track?.id;
  now = state;
  if (!changed) return;
  if (rows) rows.draw();
  else if (view.name === "albums") { const top = well.scrollTop; show(); well.scrollTop = top; }
}

draggable(piece);
draggable(top_, (e) => !e.target.closest("button, input"));
shortcuts(invoke, () => now);
addEventListener("keydown", (e) => {
  if (e.key === "f" && e.ctrlKey) { e.preventDefault(); find.select(); }
  if (e.key === "Escape") { if (find.value) { find.value = ""; show(); } else if (view.back || view.artist !== undefined || view.playlist) go(view.back ?? { name: view.playlist ? "playlists" : "artists" }); }
});
await listen("now", (e) => hear(e.payload));
await listen("scan", (e) => note(`Looking... ${plural(e.payload, "song")}`));
await listen("library", refill);
function again() {
  const at = rows?.at() ?? -1, top = well.scrollTop, focus = document.activeElement.matches("[role=listbox]");
  show();
  well.scrollTop = top;
  rows.select(at, focus);
}
await listen("playlists", async () => {
  lists = await invoke("playlists");
  if (view.name === "playlists") again();
});
await listen("played", async () => {
  fill(await invoke("filled"));
  // not under someone's hands: your own lists don't change, and a box that's open stays open
  if (view.name === "playlists" && !lists.some((p) => p.id === view.playlist) && !well.querySelector("dialog")) again();
});
// show the song that's playing, in its album
await listen("reveal", () => {
  const a = albums.find((a) => a.songs.some((t) => t.id === now?.track?.id));
  if (!a) return;
  find.value = "";
  go({ name: "albums", album: a.key });
  rows.show(a.songs.findIndex((t) => t.id === now.track.id));
});
hear(await invoke("now"));
await refill();
await settle(piece);
