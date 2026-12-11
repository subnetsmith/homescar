// What's playing, small, over everything else. Its buttons come out when the mouse is on it.

import { settle, draggable } from "./piece.js";
import { el, key } from "./list.js";
import { player } from "./card.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const piece = document.getElementById("piece"), p = player();
const shut = key("Put the overlay away (O)", "close", () => invoke("panel", { name: "overlay" }));
shut.className = "key round shut";
piece.append(p.cover, el("div", { className: "names" }, p.title, p.artist), p.rest, el("div", { className: "buttons" }, p.prev, p.play, p.next, shut), p.seek);
addEventListener("contextmenu", (e) => { e.preventDefault(); invoke("panel", { name: "settings" }); });
draggable(piece, (e) => !e.target.closest("button, input"));

let now = null, following = false, again = false;
async function follow() {
  again = true;
  if (following) return;
  following = true;
  do {
    again = false;
    p.at((await invoke("frame"))[0]);
    await new Promise((r) => setTimeout(r, 250));
  } while ((now?.playing && !document.hidden) || again);
  following = false;
}
const hear = (state) => { now = state; p.hear(now); follow(); };

let through = null, recut;
const set = (s) => {
  p.settings(s);
  piece.style.opacity = 1 - s.overlay_clear / 100;
  if (through !== s.overlay_through) recut?.();
  through = s.overlay_through;
};
document.addEventListener("visibilitychange", follow);
await listen("now", (e) => hear(e.payload));
await listen("settings", (e) => set(e.payload));
set(await invoke("settings"));
hear(await invoke("now"));
recut = await settle(piece);
