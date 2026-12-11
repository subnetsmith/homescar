// A theme is a handful of colours and the body they go on, which is in looks.css. No look at all is the limpet.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

// Looks that are something real (or drawn). Those in ART are a picture, with its moving parts laid over it.
export const SHELLS = ["limpet", "abalone", "squid"];
export const ART = [...SHELLS, "tape", "tv", "scope", "walkman", "meter", "laptop", "craft"], THINGS = [...ART, "manga"];

// What can be coloured: what it's called, and its usual colour. A thing is the colour it is, so only the first three can change on one.
export const COLOURS = {
  light: ["Highlights", "#ff9429"], text: ["Writing", "#e9e2cf"], screen: ["Lists", "#14120e"],
  shell: ["Player", "#6b6459"], rock: ["Library", "#5a554c"], purse: ["Queue", "#5a554c"], glass: ["Settings", "#5a554c"],
};

const card = (name, look, shell, light, text, screen, rock, purse, glass) => ({ name, look, colours: { shell, light, text, screen, rock, purse, glass } });

export const THEMES = [
  { name: "Limpet", look: "", colours: {} },
  //                                player     highlights writing    lists      library    queue      settings
  card("Night dive",    "abalone",  "#3d5a70", "#38d0ff", "#d7ecf5", "#0a1319", "#2a3a44", "#2a3a44", "#2a3a44"),
  card("Squid ink",     "squid",    "#34343a", "#f2f0ff", "#e4e4ea", "#0c0c0e", "#2a2a2c", "#2a2a2c", "#2a2a2c"),
  card("Tape recorder", "tape",     "#8d9196", "#d9480f", "#2b2622", "#f0e8d4", "#878b90", "#878b90", "#878b90"),
  card("Old TV",        "tv",       "#4a4844", "#ffb347", "#ece8dc", "#0e0f10", "#6b2e1b", "#6b2e1b", "#6b2e1b"),
  card("Round scope",   "scope",    "#8c9a82", "#7dff8a", "#dfe9d6", "#0e150f", "#8f8f78", "#8f8f78", "#8f8f78"),
  card("Walkman",       "walkman",  "#6d8d8e", "#ffcf3f", "#e8f1f2", "#10212a", "#55787a", "#55787a", "#55787a"),
  card("Needle meter",  "meter",    "#2a2a30", "#c8281f", "#221d18", "#ece7da", "#7d4b27", "#7d4b27", "#7d4b27"),
  card("90s laptop",    "laptop",   "#bdbbb0", "#46ff6e", "#b7ffc4", "#07110a", "#bdbbb2", "#bdbbb2", "#bdbbb2"),
  card("Craft hour",    "craft",    "#d9a52a", "#e23b2e", "#33251c", "#f5ecd4", "#4f8f66", "#b33a38", "#3a76b0"),
  card("Bizarre",       "manga",    "#6b2fb3", "#ffd21f", "#1a1026", "#fffaf0", "#6b2fb3", "#0f9a93", "#d9348b"),
  card("Simple",        "simple",   "#ffffff", "#1c1c1f", "#1c1c1f", "#f4f4f5", "#ffffff", "#ffffff", "#ffffff"),
  card("Simple dark",   "simple",   "#202124", "#f1f1f3", "#ececf0", "#18191b", "#202124", "#202124", "#202124"),
  card("Frutiger Aero", "aero",     "#5cc4ee", "#4fb321", "#0b3b57", "#eefaff", "#7fcdf0", "#9bdc74", "#72d3d6"),
  card("Streaming",     "stream",   "#181818", "#1ed760", "#ffffff", "#121212", "#0c0c0c", "#121212", "#121212"),
];

const rgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
const css = (c) => `rgb(${c.map((v) => Math.round(v * 255))})`;
const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
const brightness = ([r, g, b]) => .2126 * r ** 2.2 + .7152 * g ** 2.2 + .0722 * b ** 2.2;
const contrast = (a, b) => { const [x, y] = [brightness(a), brightness(b)].sort((p, q) => q - p); return (x + .05) / (y + .05); };
const BLACK = [.06, .06, .07], WHITE = [1, 1, 1];
const against = (c) => (contrast(c, BLACK) > contrast(c, WHITE) ? BLACK : WHITE);
// whatever colours someone picks, words have to stay readable on what they're written on
function legible(c, on, least) {
  for (let i = 0; i < 40 && contrast(c, on) < least; i++) c = mix(c, against(on), .08);
  return c;
}

export const full = (colours) => Object.fromEntries(Object.entries(COLOURS).map(([k, [, usual]]) => [k, colours?.[k] ?? usual]));

export const worn = { look: "", art: "", size: 0 };

export function wear({ look, colours }) {
  const c = full(colours), page = document.documentElement, set = (k, v) => page.style.setProperty(k, v);
  for (const k in c) set(`--${k}`, c[k]);
  const light = rgb(c.light), text = rgb(c.text), list = rgb(c.screen), lamp = legible(light, list, 3.2);
  set("--lamp", css(lamp));
  set("--on-lamp", css(against(lamp)));
  set("--on-light", css(against(light)));
  set("--bone", css(legible(text, list, 6)));
  set("--dim", css(legible(mix(text, list, .34), list, 3.6)));
  for (const k of ["shell", "rock", "purse", "glass"]) set(`--on-${k}`, css(legible(text, rgb(c[k]), 4.5)));
  // dark lists are tinted with white, light ones with black
  set("--tint", brightness(list) < .2 ? "255, 255, 255" : "0, 0, 0");
  worn.look = page.dataset.look = look || "limpet";
  page.toggleAttribute("data-thing", THINGS.includes(worn.look));
  // the laptop's panels are windows on its screen, so there is no picture of those
  worn.art = ART.includes(worn.look) && (worn.look !== "laptop" || page.className === "shell") ? `art/${worn.look}${page.className === "shell" ? "" : `-${page.className}`}.webp` : "";
  set("--art", worn.art ? `url(${worn.art})` : "none");
}

// Put the theme on now, and again whenever it's changed.
export async function dress(changed) {
  await listen("settings", (e) => { worn.size = e.payload.size; wear(e.payload.theme); changed(); });
  const s = await invoke("settings");
  worn.size = s.size;
  wear(s.theme);
}
