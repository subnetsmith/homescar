import { surface, settle, draggable } from "./gl.js";
import { clock, el, key, list, shortcuts } from "./list.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

// a mermaid's purse: the leathery case a ray lays its egg in, a tendril at each corner
const PURSE = `
float horn(vec2 p, vec2 a, vec2 b, vec2 c) {
  float s = 1e3;
  for (int i = 0; i < 40; i++) {
    float t = float(i) / 39.; vec2 q = mix(mix(a, b, t), mix(b, c, t), t);
    s = min(s, length(p - q) - mix(17., 2.2, pow(t, .62)));
  }
  return s;
}
float join(float a, float b, float k) { float h = clamp(.5 + .5 * (b - a) / k, 0., 1.); return mix(b, a, h) - k * h * (1. - h); }
float shape(vec2 p) {
  vec2 q = p - vec2(150., 200.);
  // pinched a little at the waist, fuller at the bottom
  q.x *= 1. + .035 * cos(q.y / 46.); 
  float s = box(q, vec2(120., 134.), 44.);
  s = join(s, horn(p, vec2(58., 88.), vec2(30., 58.), vec2(17., 22.)), 16.);
  s = join(s, horn(p, vec2(242., 88.), vec2(272., 60.), vec2(281., 30.)), 16.);
  s = join(s, horn(p, vec2(56., 310.), vec2(24., 344.), vec2(34., 384.)), 16.);
  s = join(s, horn(p, vec2(244., 312.), vec2(280., 342.), vec2(262., 386.)), 16.);
  return s + (noise(p * .09) - .5) * 1.6;
}
float height(vec2 p) {
  float s = -shape(p), k = clamp(s / 34., 0., 1.);
  float h = 24. * sqrt(1. - (1. - k) * (1. - k));
  return h + (fbm(vec2(p.x * .30, p.y * .022)) - .5) * 3.4 * k + (noise(p * .8) - .5) * .3;
}
void main() {
  vec2 p = here(); float s = shape(p), mask = smoothstep(.6, -.6, s);
  vec4 under = vec4(0., 0., 0., .42 * smoothstep(11., -8., shape(p - vec2(2., 6.))));
  vec2 e = vec2(.7, 0.);
  vec3 n = normalize(vec3(height(p - e.xy) - height(p + e.xy), height(p - e.yx) - height(p + e.yx), 1.4));
  float grain = fbm(vec2(p.x * .22, p.y * .018)), thin = smoothstep(-16., 0., s);
  vec3 c = mix(vec3(.15, .085, .045), vec3(.34, .20, .09), grain);
  c = mix(c, vec3(.52, .29, .09), thin * .7);
  float sheen = pow(max(dot(n, normalize(LAMP + vec3(0., 0., 1.))), 0.), 30.);
  vec3 lit = c * (.4 + .95 * max(dot(n, LAMP), 0.)) + sheen * vec3(.62, .55, .45);
  lit += vec3(.5, .24, .05) * thin * .35 * max(0., -dot(n.xy, LAMP.xy));
  vec4 top = vec4(clamp(lit, 0., 1.), mask);
  colour = vec4(over(top, under), top.a + under.a * (1. - top.a));
}`;

const skin = document.getElementById("skin"), well = document.getElementById("well"), top_ = document.getElementById("top");
const purse = surface(skin, PURSE);
let now = null, entries = [], known = new Map();

const count = el("span", { className: "dim" });
const mix = key("Shuffle", "mix", () => invoke("set_shuffle", { on: !now.shuffle }));
const loop = key("Repeat", "loop", () => invoke("set_repeat", { to: { off: "all", all: "one", one: "off" }[now.repeat] }));
const one = el("span", { textContent: "1", style: "display:none;margin-left:-2px" });
loop.append(one);
const clear = el("button", { className: "key", textContent: "Clear", onclick: () => invoke("queue_clear") });
mix.className = "key round";
loop.className = "key round";
loop.style.cssText = "display:inline-flex;align-items:center;justify-content:center";
top_.append(count, el("span", { className: "gap" }), mix, loop, clear);

let dropAt = -1;
const rows = list(well, {
  count: () => entries.length,
  row(i) {
    const e = entries[i], t = known.get(e.track);
    const r = el("div", { title: t ? [t.title, t.artist, t.album].filter(Boolean).join("\n") : "" },
      el("span", { className: "grow" }, t?.title ?? "(not found)", el("span", { className: "dim", textContent: t?.artist ? `  ${t.artist}` : "" })),
      el("span", { className: "dim time", textContent: t ? clock(t.secs) : "" }),
      el("span", { className: "acts" }, key("Take out of the queue", "close", () => invoke("queue_remove", { uid: e.uid }))));
    r.classList.toggle("now", e.uid === now?.uid);
    r.classList.toggle("drop", i === dropAt);
    return r;
  },
  enter: (i) => invoke("queue_jump", { uid: entries[i].uid }),
  del: (i) => invoke("queue_remove", { uid: entries[i].uid }),
});

// drag a row to move it
rows.pad.addEventListener("pointerdown", (e) => {
  const r = e.target.closest(".row");
  if (e.button !== 0 || !r || e.target.closest("button")) return;
  const uid = entries[+r.dataset.i].uid, from = +r.dataset.i, y0 = e.clientY;
  const over = (e) => Math.max(0, Math.min(entries.length, Math.round((e.clientY - rows.pad.getBoundingClientRect().top) / rows.ROW)));
  const move = (e) => {
    if (dropAt < 0 && Math.abs(e.clientY - y0) < 5) return;
    rows.pad.setPointerCapture(e.pointerId);
    dropAt = over(e);
    rows.draw();
  };
  const end = () => {
    rows.pad.removeEventListener("pointermove", move);
    if (dropAt >= 0 && dropAt !== from && dropAt !== from + 1) invoke("queue_move", { uid, to: dropAt > from ? dropAt - 1 : dropAt });
    dropAt = -1;
    rows.draw();
  };
  rows.pad.addEventListener("pointermove", move);
  addEventListener("pointerup", end, { once: true });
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
  if (entries.some((e) => !known.has(e.track))) known = new Map((await invoke("tracks")).map((t) => [t.id, t]));
  const secs = entries.reduce((s, e) => s + (known.get(e.track)?.secs ?? 0), 0);
  count.textContent = entries.length ? `${entries.length} songs, ${Math.round(secs / 60)} min` : "Nothing queued";
  rows.draw();
}

draggable(skin);
draggable(top_, (e) => !e.target.closest("button"));
shortcuts(invoke, () => now);
await listen("now", (e) => hear(e.payload));
await listen("queue", refill);
await listen("library", () => { known = new Map(); refill(); });
await refill();
hear(await invoke("now"));
await settle(skin, () => purse.draw());
