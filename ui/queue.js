import { settle, draggable } from "./piece.js";
import { clock, el, key, list, shortcuts } from "./list.js";
import { choose } from "./playlists.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const piece = document.getElementById("piece"), well = document.getElementById("well"), top_ = document.getElementById("top");
let now = null, entries = [], known = new Map();

const count = el("span", { className: "dim" });
const mix = key("Shuffle", "mix", () => invoke("set_shuffle", { on: !now.shuffle }));
const loop = key("Repeat", "loop", () => invoke("set_repeat", { to: { off: "all", all: "one", one: "off" }[now.repeat] }));
const one = el("span", { textContent: "1", style: "display:none;margin-left:-2px" });
loop.append(one);
// clearing a long queue by mistake hurts, so for ten seconds the same button brings it back
let cleared = false, forget;
const clear = el("button", { className: "key", title: "A song that's playing stays", textContent: "Clear", onclick: () => {
  if (cleared) invoke("queue_unclear");
  else if (entries.length > (now?.playing ? 1 : 0)) invoke("queue_clear");
  else return;
  offer(!cleared);
} });
function offer(undo) {
  cleared = undo;
  clear.textContent = undo ? "Undo" : "Clear";
  clearTimeout(forget);
  if (undo) forget = setTimeout(offer, 10000, false);
}
const keep = key("Keep this queue as a playlist", "list", () => entries.length && choose(well, entries.map((e) => e.track), say));
keep.className = "key round";
const shut = key("Put the queue away (Q)", "close", () => invoke("panel", { name: "queue" }));
shut.className = "key round shut";
mix.className = "key round";
loop.className = "key round";
loop.style.cssText = "display:inline-flex;align-items:center;justify-content:center";
top_.append(count, el("span", { className: "gap" }), mix, loop, keep, clear, shut);

const rows = list(well, {
  count: () => entries.length,
  row(i) {
    const e = entries[i], t = known.get(e.track);
    const r = el("div", { title: t ? [t.title, t.artist, t.album].filter(Boolean).join("\n") : "" },
      el("span", { className: "grow" }, t?.title ?? "(not found)", el("span", { className: "dim", textContent: t?.artist ? `  ${t.artist}` : "" })),
      el("span", { className: "dim time", textContent: t ? clock(t.secs) : "" }),
      el("span", { className: "acts" }, key("Take out of the queue", "close", () => invoke("queue_remove", { uid: e.uid }))));
    r.classList.toggle("now", e.uid === now?.uid);
    return r;
  },
  enter: (i) => invoke("queue_jump", { uid: entries[i].uid }),
  del: (i) => invoke("queue_remove", { uid: entries[i].uid }),
  move: (i, to) => invoke("queue_move", { uid: entries[i].uid, to }),
});

function hear(state) {
  const moved = state.uid !== now?.uid;
  now = state;
  mix.classList.toggle("on", now.shuffle);
  mix.setAttribute("aria-pressed", now.shuffle);
  loop.classList.toggle("on", now.repeat !== "off");
  loop.title = loop.ariaLabel = { off: "Repeat: off", all: "Repeat: everything", one: "Repeat: this song" }[now.repeat];
  one.style.display = now.repeat === "one" ? "" : "none";
  const i = entries.findIndex((e) => e.uid === now.uid);
  if (moved && i >= 0) rows.show(i);
  else rows.draw();
}
async function refill() {
  entries = await invoke("queue");
  if (entries.length > 1 && cleared) offer(false);
  if (entries.some((e) => !known.has(e.track))) known = new Map((await invoke("tracks")).map((t) => [t.id, t]));
  counted();
  rows.draw();
}
function counted() {
  const secs = entries.reduce((s, e) => s + (known.get(e.track)?.secs ?? 0), 0);
  if (entries.length) count.replaceChildren(`${entries.length} song${entries.length === 1 ? "" : "s"}`, el("span", { className: "mins", textContent: `, ${Math.round(secs / 60)} min` }));
  else count.textContent = "Nothing queued";
}
let said;
function say(text) {
  count.textContent = text;
  clearTimeout(said);
  said = setTimeout(counted, 2500);
}

draggable(piece);
draggable(top_, (e) => !e.target.closest("button"));
shortcuts(invoke, () => now);
await listen("now", (e) => hear(e.payload));
await listen("queue", refill);
await listen("library", () => { known = new Map(); refill(); });
await refill();
hear(await invoke("now"));
await settle(piece);
