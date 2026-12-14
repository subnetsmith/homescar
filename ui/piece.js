// Shows a piece of the player, and cuts its window to the shape of whatever it is wearing.

import { dress, worn } from "./theme.js";

const { invoke } = window.__TAURI__.core;

// A window stays hidden until it has drawn itself, so one that can't has to say why.
let drawn = false;
const fail = (e) => { const why = e.error ?? e.reason ?? e.message; invoke("broken", { why: String(why?.message ?? why), fatal: !drawn }); };
addEventListener("error", fail);
addEventListener("unhandledrejection", fail);

// Tell the window which pixels are part of it.
function cut(canvas) {
  const { width: w, height: h } = canvas;
  const flat = Object.assign(document.createElement("canvas"), { width: w, height: h }).getContext("2d", { willReadFrequently: true });
  flat.drawImage(canvas, 0, 0);
  const alpha = flat.getImageData(0, 0, w, h).data;
  const rows = [];
  let last = "", from = 0;
  for (let y = 0; y < h; y++) {
    const runs = [];
    for (let x = 0; x < w; x++) {
      if (alpha[(y * w + x) * 4 + 3] < 6) continue;
      const start = x;
      while (x < w && alpha[(y * w + x) * 4 + 3] >= 6) x++;
      runs.push(start, x - start);
    }
    const key = runs.join();
    if (key === last) for (let i = from; i < rows.length; i++) rows[i][3]++;
    else {
      from = rows.length;
      for (let i = 0; i < runs.length; i += 2) rows.push([runs[i], y, runs[i + 1], 1]);
      last = key;
    }
  }
  return invoke("cut", { rows });
}

// A card is a plain box: its window is that box and the shadow round it.
function cutBox(box) {
  const s = window.devicePixelRatio, r = box.getBoundingClientRect(), px = (v) => Math.max(0, Math.round(v * s));
  const [x, y] = [px(r.left - 10), px(r.top - 10)];
  return invoke("cut", { rows: [[x, y, px(r.right + 10) - x, px(r.bottom + 10) - y]] });
}

// A thing is cut round its own edge, and its shadow's, so clicks beside it or through its handle get past.
async function cutArt(box) {
  const picture = new Image(), art = worn.art;
  picture.src = worn.art;
  await picture.decode();
  if (worn.art !== art) return;
  // measured after the wait, so a cut started before a resize still uses the new size
  const s = window.devicePixelRatio, r = box.getBoundingClientRect();
  const flat = Object.assign(document.createElement("canvas"), { width: Math.round(innerWidth * s), height: Math.round(innerHeight * s) }), g = flat.getContext("2d");
  Object.assign(g, { shadowColor: "#000", shadowBlur: 7 * s, shadowOffsetY: 2 * s });
  g.drawImage(picture, r.left * s, r.top * s, r.width * s, r.height * s);
  return cut(flat);
}

// Dress it, cut it, show it, and cut it again if the look changes or the window moves to a screen with another scale.
export async function settle(box) {
  let look, size;
  const fit = () => { [look, size] = [worn.look, worn.size]; return worn.art ? cutArt(box) : cutBox(box); };
  await dress(() => { if (drawn && (look !== worn.look || size !== worn.size)) fit(); });
  // On COSMIC's one window a piece can be cut while it still has the whole screen's size, so cut again when it changes,
  // even if that happens while the first cut is being made.
  // A film filling the screen keeps its own cut.
  let resized;
  addEventListener("resize", () => {
    clearTimeout(resized);
    resized = setTimeout(() => { if (!document.documentElement.classList.contains("cinema")) fit(); }, 100);
  });
  // On Linux a window has no size until it is shown. It is see-through until it's drawn on, so it can be shown first.
  if (innerWidth < 2) {
    await invoke("ready");
    await new Promise((sized) => new ResizeObserver((_, o) => { if (innerWidth > 1) { o.disconnect(); sized(); } }).observe(document.documentElement));
  }
  await fit();
  await invoke("ready");
  drawn = true;
  const again = () => {
    matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`).addEventListener("change", () => { fit(); again(); }, { once: true });
  };
  again();
  return fit;
}

// Anything that isn't a control moves the window.
export function draggable(el, isHandle = () => true) {
  el.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || !isHandle(e)) return;
    el.setPointerCapture(e.pointerId);
    invoke("drag", { step: "start" });
    const move = () => invoke("drag", { step: "move" });
    const end = () => {
      el.removeEventListener("pointermove", move);
      invoke("drag", { step: "end" });
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("lostpointercapture", end, { once: true });
  });
}
