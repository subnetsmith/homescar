import { settle, draggable } from "./piece.js";
import { slider } from "./card.js";
import { el, key, shortcuts, SLEEP, asleep } from "./list.js";
import { ART, COLOURS, SHELLS, THEMES, THINGS, full } from "./theme.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const piece = document.getElementById("piece"), well = document.getElementById("well"), top_ = document.getElementById("top");
let settings = await invoke("settings"), now = null;

const shut = key("Put settings away (S)", "close", () => invoke("panel", { name: "settings" }));
shut.className = "key round shut";
top_.append(el("span", { className: "gap" }), shut);

// Dragging through a colour picker asks for hundreds of changes: send one at a time, and always the last.
let sending = false, waiting = false;
async function change(what) {
  settings = { ...settings, ...what };
  waiting = true;
  if (sending) return;
  sending = true;
  while (waiting) { waiting = false; await invoke("change", { to: settings }); }
  sending = false;
}

const same = (a, b) => a.look === b.look && JSON.stringify(full(a.colours)) === JSON.stringify(full(b.colours));
const copy = (t) => structuredClone(t);
const [shells, things, cards, kept] = [1, 2, 3, 4].map(() => el("div", { className: "themes" })), colours = el("div", { className: "colours" }), pickers = {};

function tile(t, mine) {
  const c = full(t.colours), look = t.look || "limpet";
  const b = el("button", { className: "theme", onclick: () => { change({ theme: copy(t) }); name.value = mine ? t.name : ""; show(); } },
    el("span", { className: `chip ${ART.includes(look) ? "picture" : look}`, style: ART.includes(look) ? `background-image:url(art/${look}.webp)` : `--a:${c.shell};--b:${c.text};--c:${c.light}` }), el("span", { className: "name", textContent: t.name }));
  const on = t.name === settings.theme.name && same(t, settings.theme);
  b.classList.toggle("on", on);
  b.setAttribute("aria-pressed", on);
  if (!mine) return b;
  const bin = key(`Throw away ${t.name}`, "close", () => { change({ mine: settings.mine.filter((m) => m !== t) }); show(); });
  bin.className = "bin";
  return el("div", { className: "kept" }, b, bin);
}
function show() {
  const kind = (t) => { const look = t.look || "limpet"; return SHELLS.includes(look) ? shells : THINGS.includes(look) ? things : cards; };
  for (const box of [shells, things, cards]) box.replaceChildren(...THEMES.filter((t) => kind(t) === box).map((t) => tile(t)));
  kept.replaceChildren(...settings.mine.map((t) => tile(t, true)));
  const c = full(settings.theme.colours), thing = THINGS.includes(settings.theme.look || "limpet");
  for (const k in pickers) {
    const [box, label] = pickers[k];
    box.value = c[k];
    label.hidden = thing && !["light", "text", "screen"].includes(k);
  }
}

for (const k in COLOURS) {
  const box = el("input", { type: "color", oninput: (e) => {
    change({ theme: { name: "", look: settings.theme.look, colours: { ...full(settings.theme.colours), [k]: e.target.value } } });
    show();
  } });
  pickers[k] = [box, el("label", {}, box, COLOURS[k][0])];
  colours.append(pickers[k][1]);
}
const name = el("input", { type: "text", maxLength: 40, placeholder: "Name your theme", ariaLabel: "Name your theme", spellcheck: false });
const keep = el("form", { className: "keep", onsubmit: (e) => {
  e.preventDefault();
  const called = name.value.trim();
  if (!called) return name.focus();
  const t = { name: called, look: settings.theme.look, colours: full(settings.theme.colours) };
  change({ theme: t, mine: [...settings.mine.filter((m) => m.name !== called), copy(t)] });
  show();
} }, name, el("button", { className: "key on", textContent: "Keep" }));

const sizes = el("div", { className: "keys" }, ...[100, 125, 150, 200].map((s) => {
  const b = el("button", { className: "key", textContent: `${s}%`, onclick: () => { change({ size: s }); sized(); } });
  b.value = s;
  return b;
}));
const sized = () => [...sizes.children].forEach((b) => { const on = +b.value === (settings.size || 100); b.classList.toggle("on", on); b.setAttribute("aria-pressed", on); });
sized();

const LEVELS = [["off", "Off"], ["song", "By song"], ["album", "By album"]];
const levels = el("div", { className: "keys" }, ...LEVELS.map(([v, words]) => {
  const b = el("button", { className: "key", textContent: words, onclick: () => { change({ level: v }); levelled(); } });
  b.value = v;
  return b;
}));
const levelled = () => [...levels.children].forEach((b) => { const on = b.value === settings.level; b.classList.toggle("on", on); b.setAttribute("aria-pressed", on); });
levelled();

const sleeps = el("div", { className: "keys" }, ...SLEEP.map((m) => {
  const b = el("button", { className: "key", textContent: m === 0 ? "Off" : m < 0 ? "End of this song" : `${m} min`, onclick: () => invoke("sleep", { minutes: m }) });
  b.value = m;
  return b;
})), sleepLeft = el("p", { className: "dim" });

const tick = (k, label) => el("label", { className: "tick" }, el("input", { type: "checkbox", checked: settings[k], onchange: (e) => change({ [k]: e.target.checked }) }), label);

const overlay = el("label", { className: "tick" }, el("input", { type: "checkbox", onchange: () => invoke("panel", { name: "overlay" }) }), "Show the overlay (O)");
const clearer = (v) => change({ overlay_clear: Math.round(v * 80) });
const clearness = slider("How see-through the overlay is", "seek", clearer, clearer);
clearness.put(settings.overlay_clear / 80);
const hear = (state) => {
  now = state;
  overlay.firstChild.checked = now.panels.includes("overlay");
  [...sleeps.children].forEach((b) => { const on = +b.value === now.sleep; b.classList.toggle("on", on); b.setAttribute("aria-pressed", on); });
  sleepLeft.textContent = asleep(now) || "Fades the music out, then pauses it (Z).";
};

// Homescar only goes online when you ask it to, here.
const updateSays = el("p", { className: "dim", textContent: "Homescar only goes online when you press this. Your music, folders and settings stay as they are." });
const updater = el("button", { className: "key", textContent: "Look for a new version" });
updater.onclick = async () => {
  const install = updater.dataset.found === "yes";
  updater.disabled = true;
  updateSays.textContent = install ? "Fetching it. Homescar starts again by itself when it's in." : "Looking on GitHub...";
  try {
    const [have, found] = await invoke("update", { install });
    updater.dataset.found = found ? "yes" : "";
    updater.textContent = found ? "Get it and restart" : "Look for a new version";
    updateSays.textContent = found ? `Homescar ${found} is out. You have ${have}.` : `You have the newest Homescar, ${have}.`;
  } catch (e) {
    updateSays.textContent = `${e}`;
  }
  updater.disabled = false;
};

const clicks = (v) => change({ clicks: Math.round(v * 100) });
const clicking = slider("How loud they are", "seek", clicks, clicks);
clicking.put((settings.clicks ?? 60) / 100);

well.append(el("div", { className: "settings" },
  el("h1", { textContent: "Shells" }), shells, el("h1", { textContent: "Things" }), things, el("h1", { textContent: "Plain players" }), cards, kept,
  el("h1", { textContent: "Your own colours" }), colours, keep,
  el("h1", { textContent: "Size" }), sizes, el("h1", { textContent: "Player" }), tick("on_top", "Keep on top of other windows"), tick("play_on_start", "Start playing when Homescar opens"), tick("time_left", "Show the time left, not the length"),
  el("h1", { textContent: "Level the volume" }), levels,
  el("p", { className: "dim", textContent: "Uses the ReplayGain tags in your files, from the next song. Songs without them play as they are." }),
  el("h1", { textContent: "Sleep" }), sleeps, sleepLeft,
  el("h1", { textContent: "Sounds of the player" }), el("p", { className: "dim", textContent: "Keys click, tape clunks, the television warms up. The plain players are silent." }),
  tick("clicks_off", "Mute them"), el("label", { className: "tick" }, "How loud", clicking),
  el("h1", { textContent: "Overlay" }), el("p", { className: "dim", textContent: "A small player that stays over your other windows." }),
  overlay, tick("overlay_through", "Let clicks go through it"), el("label", { className: "tick" }, "See-through", clearness),
  el("h1", { textContent: "Updates" }), el("div", { className: "keys" }, updater), updateSays));
show();

draggable(piece);
draggable(top_, (e) => !e.target.closest("button"));
shortcuts(invoke, () => now);
await listen("now", (e) => hear(e.payload));
hear(await invoke("now"));
await settle(piece);
