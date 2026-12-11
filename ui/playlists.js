// The box that asks which playlist some songs should go in.
import { el } from "./list.js";

const { invoke } = window.__TAURI__.core;
const songs = (n) => `${n} song${n === 1 ? "" : "s"}`;

// `well` is where it opens, `say` gets one line about what happened
export async function choose(well, ids, say) {
  const all = await invoke("playlists");
  const run = (what) => { box.close(); what.then(say, say); };
  const name = el("input", { type: "text", maxLength: 80, placeholder: "Name a new playlist", ariaLabel: "Name a new playlist", spellcheck: false });
  const make = el("form", { className: "keep", onsubmit: (e) => {
    e.preventDefault();
    const called = name.value.trim();
    if (called) run(invoke("playlist_new", { name: called, ids }).then(() => `${songs(ids.length)} in ${called}`));
    else name.focus();
  } }, name, el("button", { className: "key on", textContent: "Make it" }));
  const box = el("dialog", { className: "ask", ariaLabel: "Add to a playlist", onclose: () => box.remove(),
    // a click outside the box lands on the dialog itself
    onpointerdown: (e) => { if (e.target === box) box.close(); }, onkeydown: (e) => e.stopPropagation() },
  el("div", {}, el("h1", { textContent: `Put ${songs(ids.length)} in a playlist` }),
    el("div", { className: "lists" }, ...all.map((p) => el("button", { onclick: () => run(invoke("playlist_add", { id: p.id, ids }).then(() => `${songs(ids.length)} added to ${p.name}`)) },
      el("span", { className: "grow", textContent: p.name }), el("span", { className: "dim", textContent: songs(p.songs.length) })))), make));
  well.append(box);
  box.showModal();
  name.focus();
}
