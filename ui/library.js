import { surface, settle, draggable } from "./gl.js";
import { clock, el, key, list, shortcuts } from "./list.js";

const { invoke, convertFileSrc } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

// The rock the shell lives on. The bite out of its left side is the home scar: the shell fits it exactly.
const ROCK = `
const vec2 SCAR = vec2(-86., 260.), BITE = vec2(158., 134.);
float scar(vec2 p) { return (length((p - SCAR) / BITE) - 1.) * 134.; }
float shape(vec2 p) {
  vec2 q = p - vec2(404., 258.);
  float s = box(q, vec2(382., 244.), 74.) + (fbm(p * .012 + 3.) - .5) * 34. + (noise(p * .07) - .5) * 4.;
  return max(s, -scar(p) + (noise(p * .06 + 8.) - .5) * 3.);
}
float height(vec2 p) {
  float s = -shape(p), k = clamp(s / 22., 0., 1.);
  float h = 15. * sqrt(1. - (1. - k) * (1. - k));
  // layers, tilted, the way slate breaks
  float layer = p.y * .055 + p.x * .016 + fbm(p * .011) * 5.;
  h += (smoothstep(.0, .35, fract(layer)) + floor(layer) * .02) * 2.2 + fbm(p * .07) * 6. + noise(p * .7) * .55;
  // years of a limpet grinding round in the same place
  float r = scar(p);
  h += sin(r * .85 + noise(p * .05) * 2.) * .9 * smoothstep(26., 2., r);
  return h;
}
void main() {
  vec2 p = here(); float s = shape(p), mask = smoothstep(.6, -.6, s);
  vec4 under = vec4(0., 0., 0., .45 * smoothstep(13., -9., shape(p - vec2(2., 7.))));
  vec2 e = vec2(.7, 0.);
  vec3 n = normalize(vec3(height(p - e.xy) - height(p + e.xy), height(p - e.yx) - height(p + e.yx), 1.7));
  float r = scar(p), wet = smoothstep(120., 0., r);
  vec3 c = mix(vec3(.26, .30, .30), vec3(.40, .42, .38), fbm(p * .02));
  c = mix(c, vec3(.33, .29, .33), smoothstep(.5, .75, fbm(p * .009 + 20.)) * .6);
  c = mix(c, vec3(.56, .55, .47), smoothstep(22., 3., r) * .7);
  // lichen: a few grey-gold rosettes away from the water
  float l = smoothstep(.66, .72, fbm(p * .035 + 40.)) * (1. - wet) * (.5 + .5 * noise(p * .5));
  c = mix(c, vec3(.72, .58, .25), l * .75);
  c *= 1. - .3 * wet;
  float sheen = pow(max(dot(n, normalize(LAMP + vec3(0., 0., 1.))), 0.), 24.);
  vec3 lit = c * (.36 + .95 * max(dot(n, LAMP), 0.)) + sheen * (.10 + .34 * wet);
  vec4 top = vec4(clamp(lit, 0., 1.), mask);
  colour = vec4(over(top, under), top.a + under.a * (1. - top.a));
}`;

const skin = document.getElementById("skin"), well = document.getElementById("well"), top_ = document.getElementById("top");
const rock = surface(skin, ROCK);

let songs = [], albums = [], now = null, rows = null, folders = [];
// where you are: a view, and an album or artist opened inside it
let view = { name: "albums" };

const fold = (s) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
const find = el("input", { type: "search", placeholder: "Search", ariaLabel: "Search your library", spellcheck: false, oninput: () => {
  if (view.name === "folders" || view.album) view = { name: "songs" };
  show();
} });
const tabs = Object.entries({ albums: "Albums", artists: "Artists", songs: "Songs", folders: "Folders" }).map(([name, label]) => {
  const b = el("button", { className: "key", textContent: label, onclick: () => go({ name }) });
  b.dataset.name = name;
  return b;
});
const progress = el("span", { className: "dim" });
const shut = key("Put the library away (L)", "close", () => invoke("panel", { name: "library" }));
shut.className = "key round";
top_.append(...tabs, progress, el("span", { className: "gap" }), find, shut);

function go(to) {
  view = to;
  well.scrollTop = 0;
  show();
}

const words = () => fold(find.value).split(/\s+/).filter(Boolean);
const matching = (list, text) => { const w = words(); return w.length ? list.filter((x) => w.every((q) => text(x).includes(q))) : list; };
const plural = (n, what) => `${n} ${what}${n === 1 ? "" : "s"}`;

function sleeve(album) {
  // the letter shows until the picture arrives, and stays if there isn't one
  const img = el("img", { loading: "lazy", alt: "", src: convertFileSrc(String(album.songs[0].id), "cover"), onerror: () => img.remove() });
  return el("div", { className: "sleeve" }, [...(album.name || "?")][0], img);
}

const ids = (list) => list.map((t) => t.id);
const playFrom = (list, i) => invoke("play_tracks", { ids: ids(list), start: i });
const add = (list, next = false) => {
  invoke("enqueue", { ids: ids(list), next });
  note(`${plural(list.length, "song")} ${next ? "up next" : "added"}`);
};
let noteTimer;
const note = (text) => { progress.textContent = text; clearTimeout(noteTimer); noteTimer = setTimeout(() => (progress.textContent = ""), 2500); };

function songRow(list, i, numbered) {
  const t = list[i];
  const r = el("div", {},
    el("span", { className: "num dim", textContent: numbered ? t.no || "" : "" }),
    el("span", { className: "grow", textContent: t.title }),
    ...(numbered && !t.mixed ? [] : [el("span", { className: "dim", style: "flex:.7", textContent: t.artist })]),
    ...(numbered ? [] : [el("span", { className: "dim", style: "flex:.7", textContent: t.album })]),
    el("span", { className: "acts" }, key("Play next", "after", () => add([t], true)), key("Add to the queue", "add", () => add([t]))),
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
        sleeve(a), el("div", { className: "name", textContent: a.name || "No album" }), el("div", { className: "dim", textContent: a.artist }));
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
    const mins = Math.round(a.songs.reduce((s, t) => s + t.secs, 0) / 60);
    const head = el("div", { className: "head" }, sleeve(a), el("div", { style: "min-width:0" },
      el("h1", { textContent: a.name || "No album" }),
      el("div", { className: "dim", textContent: [a.artist, a.songs[0].year || "", plural(a.songs.length, "song"), `${mins} min`].filter(Boolean).join(", ") }),
      el("div", { className: "keys" }, keyed("Play", () => playFrom(a.songs, 0), true), keyed("Add to the queue", () => add(a.songs)), keyed("Back", () => go(view.back ?? { name: "albums" })))));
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
    if (shown.length) songList(shown, false);
    else well.replaceChildren(nothing());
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
const nothing = () => el("div", { className: "note dim", textContent: now?.scanning ? "Looking through your folders..." : `Nothing here matches "${find.value}".` });
const grab = (music) => invoke("add_folder", { music }).catch((e) => note(e));

function show() {
  rows = null;
  well.onscroll = null;
  if (!folders.length) view = { name: "folders" };
  tabs.forEach((b) => b.classList.toggle("on", b.dataset.name === view.name));
  VIEWS[view.album !== undefined ? "album" : view.name]();
}

async function refill() {
  [songs, folders] = await Promise.all([invoke("tracks"), invoke("folders")]);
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

draggable(skin);
draggable(top_, (e) => !e.target.closest("button, input"));
shortcuts(invoke, () => now);
addEventListener("keydown", (e) => {
  if (e.key === "f" && e.ctrlKey) { e.preventDefault(); find.select(); }
  if (e.key === "Escape") { if (find.value) { find.value = ""; show(); } else if (view.back || view.artist !== undefined) go(view.back ?? { name: "artists" }); }
});
await listen("now", (e) => hear(e.payload));
await listen("scan", (e) => note(`Looking... ${plural(e.payload, "song")}`));
await listen("library", refill);
hear(await invoke("now"));
await refill();
await settle(skin, () => rock.draw());
