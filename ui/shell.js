import { settle, draggable } from "./piece.js";
import { el, key, icon, shortcuts, asleep } from "./list.js";
import { player, slider } from "./card.js";
import { worn } from "./theme.js";
import { click } from "./clicks.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const piece = document.getElementById("piece"), p = player(), notice = el("div", { className: "notice", role: "alert" });
let now = null, fit, bands = new Float32Array(24), heard = bands, at = 0, glow = 0, moved = true;
let trouble = null, volume = 0, volumeTold = 0, timeLeft = false;

// ---- buttons ----

const tool = (what, label, shape, run) => {
  const b = key(label, shape, run);
  b.className = "key round";
  b.dataset.do = what;
  return b;
};
const toggles = Object.entries({ library: ["Library (L)", "shelf"], queue: ["Queue (Q)", "lines"], settings: ["Settings (S)", "dials"], overlay: ["Overlay (O)", "float"] })
  .map(([name, [label, shape]]) => tool(name, label, shape, () => invoke("panel", { name })));
const min = tool("min", "Minimise", "min", () => invoke("minimise")), shut = tool("close", "Close Homescar", "close", () => invoke("quit"));
const hush = tool("hush", "Mute (M)", "loud", () => invoke("mute"));

function setVolume(v) {
  volume = Math.max(0, Math.min(1, v));
  if (performance.now() - volumeTold > 30) { volumeTold = performance.now(); invoke("set_volume", { v: volume }); }
  wake();
}
const loud = slider("Volume", "seek loud", setVolume, (v) => invoke("set_volume", { v }));
addEventListener("wheel", (e) => { setVolume(volume - Math.sign(e.deltaY) * .04); invoke("set_volume", { v: volume }); }, { passive: true });
// the middle button mutes
addEventListener("mousedown", (e) => { if (e.button === 1) { e.preventDefault(); invoke("mute"); } });
addEventListener("contextmenu", (e) => { e.preventDefault(); if (!big) invoke("panel", { name: "settings" }); });

// what the player itself sounds like
let own = null, ranOn = false;
piece.addEventListener("pointerdown", (e) => { const b = e.target.closest(".key"); if (b && e.button === 0 && b !== p.play) click("key"); });

// with nothing to play, play is the way to the library
p.play.onclick = () => now?.track ? invoke("toggle") : now?.panels.includes("library") || invoke("panel", { name: "library" });

// ---- what moves ----

// Reels, a needle, eyes. looks.css says what each part is, and moves it by the numbers show() gives it.
const part = (i) => { const e = el("i", { className: `part p${i}` }); e.ariaHidden = "true"; return e; };
const wave = el("canvas", { className: "wave" }), brush = wave.getContext("2d");
let flash = part(5), spun = 0, beat = 0;
// the picture of a video, for the television. The engine makes the sound; this only keeps up with it.
const reel = el("video", { className: "reel", muted: true, playsInline: true, disableRemotePlayback: true, onloadeddata: () => piece.classList.add("film") });
reel.ariaHidden = "true";
let showing = 0;
// The whole screen for it. The words and the pointer go when the mouse is still.
let big = false, still;
const fill = key("Fill the screen (F)", "fill", () => cinema(!big));
fill.className = "key fill";
async function cinema(on) {
  if (on === big || (on && !piece.classList.contains("film"))) return;
  big = on;
  stir();
  document.documentElement.classList.toggle("cinema", on);
  await invoke("fill", { on });
  if (!on) fit();
}
function stir() {
  piece.classList.remove("idle");
  clearTimeout(still);
  if (big) still = setTimeout(() => piece.classList.add("idle"), 2500);
}
addEventListener("pointermove", stir);
// the window has to be cut to the whole screen too
addEventListener("resize", () => { if (big) invoke("cut", { rows: [[0, 0, Math.ceil(innerWidth * devicePixelRatio), Math.ceil(innerHeight * devicePixelRatio)]] }); });
piece.addEventListener("dblclick", (e) => { if (!e.target.closest("button, input")) cinema(!big); });
addEventListener("keydown", (e) => {
  if (e.key === "f" && !e.ctrlKey) cinema(!big);
  else if (e.key === "Escape") cinema(false);
  // nothing opens in front of a film
  else if (big && "lqsog".includes(e.key.toLowerCase())) e.stopImmediatePropagation();
});

// The television's channels are the albums. Its knob and Page Up and Down change them, and the number comes up on the screen.
let number = part(6);
async function channel(by) {
  const n = await invoke("channel", { by });
  if (!n) return;
  const c = part(6);
  c.textContent = n;
  c.classList.add("new");
  number.replaceWith(c);
  number = c;
  piece.style.setProperty("--channel", n);
}
const knob = [["down", "Previous album (Page Down)", "prev", -1], ["up", "Next album (Page Up)", "next", 1]].map(([name, label, shape, by]) => {
  const b = key(label, shape, () => channel(by));
  b.className = "key knob";
  b.dataset.do = name;
  return b;
});
addEventListener("keydown", (e) => {
  const by = { PageUp: 1, PageDown: -1 }[e.key];
  if (!by || worn.look !== "tv" || e.repeat || e.ctrlKey || e.altKey || e.target.matches("input")) return;
  e.preventDefault();
  channel(by);
});

function roll() {
  // shortcut: the app has no video player on Linux, and asking WebKit for one there stops the page. Needs GStreamer in the AppImage.
  const t = now?.track, id = worn.look === "tv" && !navigator.userAgent.includes("Linux") && /^(MP4|M4V)\b/.test(t?.kind ?? "") ? t.id : 0;
  if (id !== showing) {
    showing = id;
    piece.classList.remove("film");
    if (!id) cinema(false);
    if (id) reel.src = window.__TAURI__.core.convertFileSrc(String(id), "film");
    else { reel.removeAttribute("src"); reel.load(); }
  }
  // not a kind of video this system can show: the cover stays
  if (!id || reel.readyState < 1) return;
  if (reel.paused === now.playing && !reel.ended) now.playing ? reel.play().catch(() => {}) : reel.pause();
  const behind = at - reel.currentTime;
  if (Math.abs(behind) > .3) { if (!reel.seeking) reel.currentTime = Math.min(at, reel.duration || at); }
  else reel.playbackRate = 1 + Math.max(-.08, Math.min(.08, behind));
}

piece.append(...[1, 2, 3, 4].map(part), wave, reel, fill, flash, number, el("div", { className: "strip" }, ...toggles, el("span", { className: "gap" }), min, shut),
  p.cover, el("div", { className: "names" }, p.title, p.artist), el("div", { className: "line" }, p.passed, p.seek, p.rest),
  el("div", { className: "buttons" }, p.prev, p.play, p.next, part(7), ...knob), el("div", { className: "volume" }, hush, loud), notice);
draggable(piece, (e) => !big && !e.target.closest("button, input"));

const ease = (from, to, dt, ms) => Math.abs(to - from) < .002 ? to : from + (to - from) * (1 - Math.exp(-dt / ms));

function show(dt) {
  p.at(at);
  roll();
  loud.put(volume);
  const sound = (bands[1] + bands[2] + bands[3] + bands[6] + bands[10]) / 5 * glow, left = (now?.track?.secs ?? 0) - at;
  beat = ease(beat, sound, dt, sound > beat ? 40 : 190);
  spun = (spun + dt * .13 * glow) % 3600;
  for (const [k, v] of Object.entries({ beat: beat.toFixed(3), spun: `${spun.toFixed(1)}deg`, loud: volume.toFixed(3) })) piece.style.setProperty(`--${k}`, v);
  piece.classList.toggle("off", !now?.playing);
  piece.classList.toggle("ending", !!now?.playing && left < 12 && now.track.secs > 40);
  const s = devicePixelRatio, w = Math.round(wave.clientWidth * s), h = Math.round(wave.clientHeight * s);
  if (!w) return;
  if (wave.width !== w || wave.height !== h) [wave.width, wave.height] = [w, h];
  brush.clearRect(0, 0, w, h);
  brush.fillStyle = brush.strokeStyle = getComputedStyle(wave).color;
  (DRAW[worn.look] ?? bars)(w, h, s);
}

function bars(w, h, s) {
  const wide = w / 24;
  for (let i = 0; i < 24; i++) { const tall = Math.max(s, bands[i] * glow * h); brush.fillRect(Math.round(i * wide), h - tall, Math.ceil(wide - 2 * s), tall); }
}
function blocks(w, h, s) {
  const wide = w / 24, line = 5 * s;
  for (let i = 0; i < 24; i++) for (let n = Math.max(1, Math.round(bands[i] * glow * h / line)); n--;) brush.fillRect(Math.round(i * wide), h - (n + 1) * line + s, Math.ceil(wide - s), line - s);
}
// a closed line round (x, y): low notes at the bottom, both sides the same. `far` says how far out a note goes that way.
function round(x, y, far) {
  brush.beginPath();
  for (let i = 0; i <= 96; i++) {
    const a = i / 96 * 2 * Math.PI, k = Math.abs(Math.atan2(Math.sin(a), Math.cos(a))) / Math.PI * 23, n = Math.floor(k), v = (bands[n] + (bands[Math.min(n + 1, 23)] - bands[n]) * (k - n)) * glow;
    const [fx, fy] = far(v, a);
    brush.lineTo(x + Math.sin(a) * fx, y + Math.cos(a) * fy);
  }
}
function scope(w) {
  const r = w / 2;
  Object.assign(brush, { lineWidth: r / 42, shadowColor: brush.strokeStyle, shadowBlur: r / 9 });
  round(r, r, (v, a) => { const far = r * (.46 + .46 * v + .012 * Math.sin(a * 9 + at * 5) * glow); return [far, far]; });
  brush.stroke();
  brush.shadowBlur = 0;
}
// light coming through a shell from underneath: out from the thinnest place, as far as each note is loud
const through = (x, y) => (w, h) => {
  // drawn well off the canvas, so that only its shadow lands on it: that is a blur every engine has
  brush.translate(-w * 3, 0);
  round(x * w, y * h, (v, a) => [(Math.sin(a) > 0 ? 1 - x : x) * w * (.2 + .72 * v), (Math.cos(a) > 0 ? 1 - y : y) * h * (.2 + .72 * v)]);
  Object.assign(brush, { globalAlpha: glow, shadowColor: brush.fillStyle, shadowBlur: w / 8, shadowOffsetX: w * 3 });
  brush.fill();
  brush.setTransform(1, 0, 0, 1, 0, 0);
  Object.assign(brush, { globalAlpha: 1, shadowBlur: 0, shadowOffsetX: 0 });
};
const DRAW = { scope, laptop: blocks, limpet: through(.33, .44), abalone: through(.5, .55), squid: through(.5, .5) };

// ---- keeping up with the player ----

function hear(state) {
  // halfway through an album a tape is turned over
  const turned = now && (worn.look === "tape" || worn.look === "walkman") && state.side_b !== now.side_b;
  // a song that ends by itself runs into the next one without a clunk
  if (turned) click("go");
  else if (!ranOn && now && state.track && state.uid !== now.uid) click("next");
  else if (!ranOn && now && state.playing !== now.playing) click("go");
  ranOn = false;
  // a fresh one, so whatever it does happens again
  if (state.track?.id !== now?.track?.id) {
    const f = part(5);
    f.classList.add("new");
    flash.replaceWith(f);
    flash = f;
  }
  now = state;
  piece.classList.toggle("side-b", state.side_b);
  if (state.trouble) { notice.textContent = state.trouble; clearTimeout(trouble); trouble = setTimeout(() => (notice.textContent = ""), 5000); }
  p.hear(state);
  if (!loud.holding && performance.now() - volumeTold > 250) volume = state.volume;
  toggles.forEach((b) => { const on = state.panels.includes(b.dataset.do); b.setAttribute("aria-pressed", on); b.classList.toggle("on", on); });
  if (hush.dataset.off !== String(state.volume === 0)) { hush.dataset.off = state.volume === 0; hush.replaceChildren(icon(state.volume ? "loud" : "quiet")); }
  const line = state.track ? `${state.track.title}, ${state.track.artist}` : "Nothing playing";
  const say = document.getElementById("say");
  if (say.textContent !== line) { say.textContent = line; document.title = state.track ? `${state.track.title} - Homescar` : "Homescar"; }
  piece.title = asleep(state);
  ask();
  wake();
}

// Draws about 30 times a second while something moves, then sleeps until wake().
let before = 0, awake = false;
function wake() {
  moved = true;
  if (!awake) { awake = true; before = performance.now(); requestAnimationFrame(tick); }
}
function tick(t) {
  const dt = Math.min(100, t - before);
  if (dt < 30) return requestAnimationFrame(tick);
  before = t;
  const was = glow;
  glow = ease(glow, now?.playing ? 1 : 0, dt, 160);
  if (now?.playing) at += dt / 1000;
  for (let i = 0; i < 24; i++) bands[i] = ease(bands[i], heard[i], dt, heard[i] > bands[i] ? 28 : 150);
  show(dt);
  awake = moved || now?.playing || glow !== was || beat > .002;
  moved = false;
  if (awake) requestAnimationFrame(tick);
}

// What is sounding: 30 times a second while it plays, once when something changes, and otherwise never.
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let asking = false, due = false;
async function ask() {
  due = true;
  if (asking) return;
  asking = true;
  do {
    due = false;
    const [secs, levels] = await invoke("frame");
    heard = levels;
    if (Math.abs(secs - at) > .12 || !now?.playing) at = secs;
    wake();
    await wait(33);
    while (document.hidden && now?.playing) await wait(300);
  } while (now?.playing || due);
  asking = false;
}

bands = new Float32Array(24);
await listen("ran_on", () => (ranOn = true));
await listen("now", (e) => hear(e.payload));
hear(await invoke("now"));
shortcuts(invoke, () => now);
const set = (s) => {
  // hear what you're choosing
  const to = `${s.clicks_off} ${s.clicks}`;
  if (own && own !== to) click("key");
  own = to;
  p.settings(s);
  wake();
};
await listen("settings", (e) => set(e.payload));
set(await invoke("settings"));
fit = await settle(piece);
