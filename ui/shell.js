import { surface, settle, draggable } from "./gl.js";
import { columns, TALL } from "./dots.js";
import { clock, key, icon, shortcuts } from "./list.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

// The shell's middle and reach, in window pixels. The shader and the pointer both go by these.
const MID = [166, 156], REACH = [122, 106];
const LCD = { x: 166, y: 211, w: 140, h: 42, bend: .0021 };
const PLAY = [156, 141];
// barnacles: where, how big, what they do
const HOLES = [
  { at: [101, 146, 13], shape: "prev", label: "Previous song", run: () => invoke("step", { by: -1 }) },
  { at: [212, 141, 13], shape: "next", label: "Next song", run: () => invoke("step", { by: 1 }) },
  { at: [297, 174, 15], shape: "shelf", label: "Library (L)", panel: "library" },
  { at: [88, 254, 15], shape: "lines", label: "Queue (Q)", panel: "queue" },
  { at: [233, 54, 10], shape: "min", label: "Minimise", run: () => invoke("minimise") },
  { at: [271, 86, 12], shape: "close", label: "Close Homescar", run: () => invoke("quit") },
];

const SHELL = `
uniform float uBands[24]; uniform float uGlow, uAt, uTurn, uLift; uniform vec3 uHoles[6]; uniform float uHot[7];
const vec2 MID = vec2(${MID.map((v) => v.toFixed(1))}), REACH = vec2(${REACH.map((v) => v.toFixed(1))});
const vec2 PLAY = vec2(${PLAY.map((v) => v.toFixed(1))});
const float RIDGES = 48.;

// along the line from the peak through p: how far out (0 peak, 1 rim), and which way
vec2 polar(vec2 p) {
  vec2 q = (p - MID) / REACH, a = (PLAY - MID) / REACH, v = q - a;
  float r = max(length(v), 1e-4); vec2 u = v / r;
  float b = dot(a, u), t = -b + sqrt(b * b - dot(a, a) + 1.), th = atan(v.y * REACH.y, v.x * REACH.x);
  t *= 1. + .014 * cos((th - uTurn) * RIDGES) + .03 * (noise(vec2(cos(th - uTurn), sin(th - uTurn)) * 2.6 + 9.) - .5);
  return vec2(r / t, th);
}
float level(float th) {
  // low notes at the bottom, climbing both sides to the top
  float k = clamp(abs(atan(cos(th), sin(th))) / PI * 24. - .5, 0., 23.);
  int i = int(k);
  return mix(uBands[i], uBands[min(i + 1, 23)], fract(k));
}
float ridge(vec2 d) { return .5 + .5 * cos((d.y - uTurn) * RIDGES + (noise(vec2(d.x * 5., (d.y - uTurn) * 3.)) - .5) * 1.6); }
float lcd(vec2 p) {
  vec2 q = p - vec2(${LCD.x}., ${LCD.y}.); q.y += q.x * q.x * ${LCD.bend};
  return box(q, vec2(${LCD.w / 2 + 5}., ${LCD.h / 2 + 3}.), 12.);
}
float holes(vec2 p, out float inside, out float hot, out float solid) {
  float h = 0.; inside = 0.; hot = 0.; solid = 0.;
  for (int i = 0; i < 6; i++) {
    vec2 v = p - uHoles[i].xy; float r = uHoles[i].z * 1.32, d = length(v) / r;
    if (d > 1.) continue;
    float plates = .5 + .5 * cos(atan(v.y, v.x) * 6. + float(i) * 1.7);
    float wall = smoothstep(1., .76, d) - smoothstep(.76, .6, d) * .95;
    h = max(h, wall * r * .62 * (.86 + .14 * pow(plates, .5)));
    solid = max(solid, smoothstep(1., .9, d)); inside = max(inside, smoothstep(.72, .6, d)); hot = max(hot, uHot[i] * smoothstep(.75, .3, d));
  }
  return h;
}
float height(vec2 p) {
  vec2 d = polar(p);
  float inside, hot, solid, h = 0.;
  if (d.x < 1.) {
    h = 66. * pow(1. - d.x, .78) + 3.;
    h += (ridge(d) - .5) * (1.1 + 3.6 * level(d.y) * uGlow) * smoothstep(.12, .5, d.x);
    h += (noise(vec2(d.x * 26. + noise(vec2(d.y * 4., 2.)) * 3., d.y * .6)) - .5) * .9;
    float ring = length((p - MID) / REACH);
    h -= 3.2 * smoothstep(.875, .9, ring) * smoothstep(.985, .96, ring);
    // the play button: the peak worn smooth
    float k = length(p - PLAY) / 23.;
    h = mix(h, 61. + 5. * sqrt(max(0., 1. - k * k)), smoothstep(1., .93, k));
    float s = lcd(p);
    h = mix(h, 30., smoothstep(1.5, -1.5, s)) + 1.6 * smoothstep(4., 1., abs(s - 1.));
  }
  return h + holes(p, inside, hot, solid);
}
float shape(vec2 p) {
  float s = (1. - polar(p).x) * 60.;
  for (int i = 0; i < 6; i++) s = max(s, uHoles[i].z * 1.32 - length(p - uHoles[i].xy));
  return s;
}
void main() {
  vec2 p = here();
  float mask = smoothstep(-.6, .6, shape(p) * 1.);
  // what it throws on your desktop; more of it when the shell is lifted
  vec2 sp = p - vec2(2. + 3. * uLift, 5. + 8. * uLift);
  float dark = smoothstep(-13. - 7. * uLift, 9., (1. - length((sp - MID) / REACH)) * 108.);
  for (int i = 0; i < 6; i++) dark = max(dark, smoothstep(6., -6., length(sp - uHoles[i].xy) - uHoles[i].z * 1.2));
  vec4 under = vec4(0., 0., 0., dark * (.5 - .12 * uLift));
  if (mask <= 0.) { colour = vec4(0., 0., 0., under.a); return; }

  vec2 e = vec2(.7, 0.);
  vec3 n = normalize(vec3(height(p - e.xy) - height(p + e.xy), height(p - e.yx) - height(p + e.yx), 1.4));
  vec2 d = polar(p); float w = ridge(d), lv = level(d.y), ring = length((p - MID) / REACH);
  vec2 turned = vec2(cos(d.y - uTurn), sin(d.y - uTurn));
  float inside, hot, solid; holes(p, inside, hot, solid);
  bool shell = d.x < 1.;

  // weathered bone, grey-green at the top, brown between the ridges, and the growth rings
  float rings = noise(vec2(d.x * 15. + fbm(turned * 2.) * 2.5, 3.)), ray = fbm(turned * 5. + 4.);
  vec3 bone = vec3(.80, .74, .61), green = vec3(.40, .44, .36), brown = vec3(.33, .20, .12);
  vec3 c = mix(bone, green, smoothstep(.75, .1, d.x) * .75);
  c = mix(c, brown, (1. - w) * smoothstep(.15, .6, d.x) * smoothstep(.3, .62, ray) * .9);
  c *= .74 + .42 * rings;
  // one ridge is painted, so you can see how far the cone is turned
  float mark = smoothstep(3.6, 2.4, abs(sin(d.y - uTurn + PI / 2.)) * length(p - PLAY)) * step(0., cos(d.y - uTurn + PI / 2.));
  mark *= smoothstep(27., 29., length(p - PLAY)) * smoothstep(.85, .83, ring) * float(shell);
  c = mix(c, vec3(.74, .17, .06), mark * .95);
  if (!shell) c = vec3(.70, .66, .57) * (.8 + .4 * noise(p * .5));
  c = mix(c, vec3(.83, .80, .71) * (.85 + .3 * noise(p * .9)), float(!shell) * .6 + solid * .4);

  // light coming through from underneath while it plays: strongest along a ridge, out as far as its note is loud
  float reach = smoothstep(.06, -.10, d.x - (.24 + .72 * lv));
  vec3 lamp = mix(vec3(1., .36, .05), vec3(1., .72, .30), w * lv);
  vec3 through = lamp * uGlow * (.17 + reach * (.25 + .85 * w) * (.35 + lv)) * (1. - .55 * (1. - w) * ray) * float(shell) * (1. - .8 * mark);

  // the rim: a groove that fills with light as the song goes by, clockwise from the top
  vec2 q = (p - MID) / REACH;
  float f = fract(atan(q.x, -q.y) / (2. * PI) + 1.), rim = smoothstep(.885, .9, ring) * smoothstep(.975, .96, ring) * float(shell);
  float done = step(f, uAt) * step(.0001, uAt);
  vec2 tip = MID + REACH * .93 * vec2(sin(uAt * 2. * PI), -cos(uAt * 2. * PI));
  float bead = smoothstep(6.5, 5., length(p - tip)) * step(.0001, uAt);
  c = mix(c, vec3(.10, .085, .07), rim * .85);
  through = mix(through, vec3(1., .58, .16) * (.35 + .65 * uGlow) * done, rim);

  float knob = smoothstep(24., 22., length(p - PLAY));
  c = mix(c, vec3(.19, .155, .12), knob); through *= (1. - knob * .96) * (1. - solid);
  c = mix(c, vec3(.07, .055, .04), inside * .75); through = mix(through, vec3(1., .55, .15) * .8, max(hot, 0.) );
  through += knob * uHot[6] * vec3(.45, .22, .05);

  float diffuse = max(dot(n, LAMP), 0.), sheen = pow(max(dot(n, normalize(LAMP + vec3(0., 0., 1.))), 0.), 46.);
  vec3 lit = c * (.30 + .86 * diffuse) + sheen * vec3(.55) + through;
  // the soft wide highlight every plastic thing had in 2002
  lit += .13 * smoothstep(.95, .1, length((p - MID - vec2(-26., -46.)) / vec2(92., 46.))) * float(shell) * (1. - rim);
  lit *= .55 + .45 * smoothstep(0., 9., shape(p));

  // the display
  float s = lcd(p), glass = smoothstep(.6, -.6, s);
  vec3 screen = mix(vec3(.39, .42, .34), vec3(.13, .060, .018), uGlow) * (.86 + .14 * smoothstep(-20., 20., p.y - ${LCD.y}.));
  screen *= .62 + .38 * smoothstep(0., -5., s);
  screen += .10 * smoothstep(1., -1., (p.y - ${LCD.y}. + 8.) + (p.x - ${LCD.x}.) * .10) * smoothstep(-2., -4., s);
  lit = mix(lit, screen, glass);
  lit = mix(lit, vec3(1., .93, .76) * (.75 + .45 * smoothstep(5., 0., length(p - tip + vec2(1.5, 2.)))), bead * float(shell));

  vec4 top = vec4(pow(clamp(lit, 0., 1.), vec3(.92)), mask);
  colour = vec4(over(top, under), top.a + under.a * (1. - top.a));
}`;

const skin = document.getElementById("skin"), lcd = document.getElementById("lcd"), play = document.getElementById("play");
const hot = new Float32Array(7), bands = new Float32Array(24);
let now = null, heard = new Float32Array(24), at = 0, glow = 0, lift = 0, turn = 0, moved = true;
let message = null, messageUntil = 0, seeking = null;

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const say = (text, ms = 1400) => { message = text; messageUntil = performance.now() + ms; wake(); };

// ---- buttons ----

play.style.cssText = `left:${PLAY[0]}px;top:${PLAY[1]}px;width:42px;height:42px`;
play.onclick = () => now?.track ? invoke("toggle") : now?.panels.includes("library") || invoke("panel", { name: "library" });
const heat = (b, i) => {
  b.onpointerenter = b.onfocus = () => { hot[i] = 1; wake(); };
  b.onpointerleave = b.onblur = () => { hot[i] = 0; wake(); };
};
heat(play, 6);
HOLES.forEach((h, i) => {
  const b = key(h.label, h.shape, h.run ?? (() => invoke("panel", { name: h.panel })));
  b.className = "hole";
  b.style.cssText = `left:${h.at[0]}px;top:${h.at[1]}px;width:${h.at[2] * 2}px;height:${h.at[2] * 2}px`;
  heat(b, i);
  document.body.append(b);
  h.button = b;
});

// ---- the cone and the rim ----

const unit = (e) => [(e.clientX - MID[0]) / REACH[0], (e.clientY - MID[1]) / REACH[1]];
const onRim = (e) => { const r = Math.hypot(...unit(e)); return r > .86 && r < 1.03; };
const onCone = (e) => { const r = Math.hypot(...unit(e)); return r > .6 && r <= .86 && e.clientY < LCD.y - 24; };
const along = (e) => { const [x, y] = unit(e); return (Math.atan2(x, -y) / (2 * Math.PI) + 1) % 1; };
const angle = (e) => Math.atan2(e.clientY - MID[1], e.clientX - MID[0]);
let volume = 0, volumeTold = 0;

function setVolume(v) {
  volume = Math.max(0, Math.min(1, v));
  say(`VOLUME ${Math.round(volume * 100)}`);
  if (performance.now() - volumeTold > 30) { volumeTold = performance.now(); invoke("set_volume", { v: volume }); }
}

// Follow the pointer from here until it's let go.
function hold(e, move, done) {
  skin.setPointerCapture(e.pointerId);
  skin.addEventListener("pointermove", move);
  skin.addEventListener("lostpointercapture", () => { skin.removeEventListener("pointermove", move); done(); }, { once: true });
}
skin.addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  if (onRim(e) && now?.track) {
    const go = (e) => { seeking = along(e); say(clock(seeking * now.track.secs), 600); };
    go(e);
    hold(e, go, () => { at = seeking * now.track.secs; seeking = null; invoke("seek", { to: at }); });
  } else if (onCone(e)) {
    let last = angle(e);
    hold(e, (e) => {
      const a = angle(e), by = Math.atan2(Math.sin(a - last), Math.cos(a - last));
      last = a;
      setVolume(volume + by / (1.5 * Math.PI));
    }, () => invoke("set_volume", { v: volume }));
  }
});
draggable(skin, (e) => !onCone(e) && !(onRim(e) && now?.track));
skin.addEventListener("pointermove", (e) => { skin.style.cursor = onRim(e) && now?.track ? "pointer" : onCone(e) ? "grab" : "default"; });
addEventListener("wheel", (e) => { setVolume(volume - Math.sign(e.deltaY) * .04); invoke("set_volume", { v: volume }); }, { passive: true });

// ---- the display ----

const DOT = 2, WIDE = LCD.w / DOT;
const bendRoom = Math.ceil((LCD.w / 2) ** 2 * LCD.bend);
Object.assign(lcd.style, { left: `${LCD.x - LCD.w / 2}px`, top: `${LCD.y - LCD.h / 2 - bendRoom}px`, width: `${LCD.w}px`, height: `${LCD.h + bendRoom}px` });
const ink = lcd.getContext("2d");
let title = [], titleText = "", slideFrom = 0, drawn = "";

function display(t) {
  if (message && t > messageUntil) message = null;
  const track = now?.track;
  const text = message ?? (track ? [track.title, track.artist].filter(Boolean).join(" - ") : now?.scanning ? "LOOKING FOR SONGS" : "HOMESCAR");
  if (text !== titleText) { titleText = text; title = columns(text); slideFrom = t; }
  // long titles wait a moment, then slide round and round while the song plays
  const over = title.length > WIDE;
  if (!now?.playing) slideFrom = t;
  const slide = over ? Math.max(0, Math.floor((t - slideFrom - 1600) / 85)) % (title.length + 14) : 0;
  const pos = seeking === null ? at : seeking * (track?.secs ?? 0);
  const left = track ? clock(Math.min(pos, track.secs || pos)) : "", right = track ? clock(track.secs) : "";
  const scale = devicePixelRatio, state = [text, slide, left, right, scale, glow.toFixed(2)].join();
  if (state === drawn) return;
  drawn = state;

  [lcd.width, lcd.height] = [Math.round(LCD.w * scale), Math.round((LCD.h + bendRoom) * scale)];
  ink.scale(scale, scale);
  const on = glow > .5 ? "#ffb44e" : "#1d231b", off = glow > .5 ? "rgba(255,170,70,.09)" : "rgba(20,28,18,.08)";
  const bright = new Path2D(), faint = new Path2D();
  const start = over ? 0 : Math.floor((WIDE - title.length) / 2);
  const a = columns(left), b = columns(right);
  for (let x = 0; x < WIDE; x++) {
    const cx = x * DOT + DOT / 2, off0 = cx - LCD.w / 2, dy = bendRoom - off0 * off0 * LCD.bend;
    const from = over ? (x + slide) % (title.length + 14) : x - start;
    const line = title[from] ?? 0, below = (a[x - 3] ?? 0) | (b[x - (WIDE - b.length - 2)] ?? 0);
    for (let y = 0; y < 20; y++) {
      const lit = y < TALL ? line >> y & 1 : below >> (y - TALL) & 1;
      const s = lit ? DOT * .92 : DOT * .7;
      (lit ? bright : faint).rect(cx - s / 2, y * DOT + 1 + dy + (DOT - s) / 2, s, s);
    }
  }
  ink.fillStyle = off;
  ink.fill(faint);
  if (glow > .5) { ink.shadowColor = "rgba(255,140,30,.75)"; ink.shadowBlur = 3 * scale; }
  ink.fillStyle = on;
  ink.fill(bright);
}

// ---- keeping up with the player ----

const round = { v: HOLES.flatMap((h) => h.at), n: 3 };
function paint() {
  const at01 = seeking ?? (now?.track?.secs ? Math.min(at / now.track.secs, 1) : 0);
  shell.draw({ uBands: bands, uGlow: glow, uAt: now?.track ? at01 : 0, uTurn: turn, uLift: lift, uHoles: round, uHot: hot });
}

function hear(state) {
  now = state;
  if (state.trouble) say(state.trouble.toUpperCase(), 5000);
  if (Math.abs(volume - state.volume) > .001 && performance.now() - volumeTold > 250) volume = state.volume;
  play.replaceChildren(icon(state.playing ? "pause" : "play"));
  play.ariaLabel = play.title = state.playing ? "Pause (space)" : "Play (space)";
  HOLES.forEach((h) => h.panel && h.button.setAttribute("aria-pressed", state.panels.includes(h.panel)));
  const line = state.track ? `${state.track.title}, ${state.track.artist}` : "Nothing playing";
  const say_ = document.getElementById("say");
  if (say_.textContent !== line) { say_.textContent = line; document.title = state.track ? `${state.track.title} - Homescar` : "Homescar"; }
  ask();
  wake();
}

const ease = (from, to, dt, ms) => Math.abs(to - from) < .002 ? to : from + (to - from) * (1 - Math.exp(-dt / ms));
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
  const was = [glow, lift, turn];
  glow = ease(glow, now?.playing ? 1 : 0, dt, 160);
  lift = ease(lift, now?.panels.length ? 1 : 0, dt, 120);
  turn = ease(turn, (volume - .5) * 1.5 * Math.PI, dt, 45);
  if (now?.playing) at += dt / 1000;
  for (let i = 0; i < 24; i++) bands[i] = ease(bands[i], heard[i], dt, heard[i] > bands[i] ? 28 : 150);
  const moving = moved || now?.playing || glow !== was[0] || lift !== was[1] || turn !== was[2] || seeking !== null;
  if (moving) paint();
  moved = false;
  display(t);
  awake = moving || message !== null;
  if (awake) requestAnimationFrame(tick);
}

// What is sounding: 30 times a second while it plays, once when something changes, and otherwise never.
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

const shell = surface(skin, SHELL);
await listen("now", (e) => hear(e.payload));
hear(await invoke("now"));
turn = (volume - .5) * 1.5 * Math.PI;
shortcuts(invoke, () => now);
await settle(skin, paint);
