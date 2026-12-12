// The ordinary parts of a player: cover, names, buttons, the line you drag. The card and the overlay are both made of these.

import { clock, el, icon, key, sleeve } from "./list.js";

const { invoke } = window.__TAURI__.core;

// A slider whose filled part CSS can colour, by way of --p.
export function slider(label, className, input, done) {
  const s = el("input", { type: "range", min: 0, max: 1000, value: 0, ariaLabel: label, title: label, className });
  const fill = () => s.style.setProperty("--p", `${s.value / 10}%`);
  fill();
  s.holding = false;
  s.put = (v) => { if (!s.holding) { s.value = Math.round(v * 1000); fill(); } };
  s.oninput = () => { s.holding = true; fill(); input(s.value / 1000); };
  s.onchange = () => { s.holding = false; done(s.value / 1000); };
  return s;
}

export function player() {
  const cover = el("button", { className: "cover", title: "Show in the library (G)", ariaLabel: "Show in the library", onclick: () => invoke("reveal") });
  const title = el("div", { className: "title" }), artist = el("div", { className: "artist" });
  const prev = key("Previous song", "prev", () => invoke("step", { by: -1 }));
  const play = key("Play", "play", () => invoke("toggle"));
  const next = key("Next song", "next", () => invoke("step", { by: 1 }));
  prev.className = next.className = "key skip";
  play.className = "key go";
  prev.dataset.do = "prev";
  next.dataset.do = "next";
  const passed = el("span", { className: "time passed" }), rest = el("span", { className: "time rest" });
  let now = null, shown = null, timeLeft = false, last = 0;
  const tell = (secs) => {
    const all = now?.track?.secs ?? 0;
    passed.textContent = now?.track ? clock(secs) : "";
    rest.textContent = now?.track ? (timeLeft ? `-${clock(Math.max(0, all - secs))}` : clock(all)) : "";
  };
  const seek = slider("Place in the song", "seek", (v) => tell(v * (now?.track?.secs ?? 0)), (v) => now?.track && invoke("seek", { to: v * now.track.secs }));

  return {
    cover, title, artist, prev, play, next, seek, passed, rest,
    hear(state) {
      now = state;
      const t = now.track;
      if (t?.id !== shown) {
        shown = t?.id;
        cover.replaceChildren(sleeve(t?.id, t?.album || t?.title, t?.artist));
        title.title = t?.title ?? "";
        artist.textContent = t?.artist ?? "";
      }
      const called = t?.title ?? (now.scanning ? "Looking for songs" : "Nothing playing");
      if (title.textContent !== called) title.textContent = called;
      if (play.dataset.on !== String(now.playing)) {
        play.dataset.on = now.playing;
        play.replaceChildren(icon(now.playing ? "pause" : "play"));
        play.title = play.ariaLabel = now.playing ? "Pause" : "Play";
      }
      seek.disabled = !t;
      this.at(last);
    },
    settings(s) { timeLeft = s.time_left; this.at(last); },
    at(secs) {
      last = secs;
      if (seek.holding) return;
      seek.put(now?.track?.secs ? secs / now.track.secs : 0);
      tell(secs);
    },
  };
}
