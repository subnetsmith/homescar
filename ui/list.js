// A long list that only builds the rows you can see. Arrow keys move, Enter activates.

export const el = (tag, props = {}, ...kids) => {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...kids);
  return e;
};

export const clock = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;

const SHAPES = {
  next: "M2 3v10M6 3l7 5-7 5z", prev: "M14 3v10M10 3L3 8l7 5z", play: "M4 2l9 6-9 6z", pause: "M5 3v10M11 3v10",
  add: "M8 3v10M3 8h10", close: "M4 4l8 8M12 4l-8 8", min: "M3 11h10", shelf: "M3 2v12M7 2v12M10.5 2.5l3 11", lines: "M3 4h10M3 8h10M3 12h6",
  after: "M3 3v6h8M8 5.5L11.500 9 8 12.500", mix: "M2 4h3l6 8h3M2 12h3l6-8h3M12 2l2 2-2 2M12 10l2 2-2 2",
  loop: "M4 11V5h8M10 3l2 2-2 2M12 5v6H4M6 13l-2-2 2-2", back: "M9 3L4 8l5 5",
};
export function icon(name) {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 16 16");
  s.setAttribute("aria-hidden", "true");
  const p = document.createElementNS("http://www.w3.org/2000/svg", "path");
  p.setAttribute("d", SHAPES[name]);
  s.append(p);
  return s;
}
export const key = (label, shape, onclick) => {
  const b = el("button", { title: label, ariaLabel: label, onclick });
  b.append(icon(shape));
  return b;
};

const ROW = 22;

// `well` scrolls, `above` (optional) is content that scrolls away over the rows.
export function list(well, { above, count, row, enter, del }) {
  const pad = el("div", { role: "listbox", tabIndex: 0, style: "position:relative;outline-offset:-2px" });
  well.replaceChildren(...(above ? [above] : []), pad);
  let at = -1;
  const draw = () => {
    const n = count();
    pad.style.height = `${n * ROW}px`;
    const top = well.scrollTop - pad.offsetTop;
    const from = Math.max(0, Math.floor(top / ROW) - 4);
    const to = Math.min(n, Math.ceil((top + well.clientHeight) / ROW) + 4);
    const rows = [];
    for (let i = from; i < to; i++) {
      const r = row(i);
      r.classList.add("row");
      r.classList.toggle("at", i === at);
      r.setAttribute("role", "option");
      r.setAttribute("aria-selected", i === at);
      r.dataset.i = i;
      r.style.top = `${i * ROW}px`;
      rows.push(r);
    }
    pad.replaceChildren(...rows);
  };
  const index = (e) => {
    const r = e.target.closest?.(".row");
    return r && pad.contains(r) && !e.target.closest("button") ? +r.dataset.i : -1;
  };
  const show = (i) => {
    const y = pad.offsetTop + i * ROW;
    if (y < well.scrollTop) well.scrollTop = y;
    if (y + ROW > well.scrollTop + well.clientHeight) well.scrollTop = y + ROW - well.clientHeight;
  };
  well.onscroll = draw;
  pad.onpointerdown = (e) => {
    const i = index(e);
    if (i >= 0) { at = i; pad.querySelectorAll(".row").forEach((r) => r.classList.toggle("at", +r.dataset.i === i)); }
  };
  pad.ondblclick = (e) => { const i = index(e); if (i >= 0) enter(i); };
  pad.onkeydown = (e) => {
    const n = count();
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, PageDown: at + 12, PageUp: at - 12, Home: 0, End: n - 1 }[e.key];
    if (to !== undefined && !e.ctrlKey) at = Math.max(0, Math.min(n - 1, to));
    else if (e.key === "Enter" && at >= 0 && at < n) enter(at);
    else if (e.key === "Delete" && del && at >= 0 && at < n) del(at);
    else return;
    e.preventDefault();
    e.stopPropagation();
    show(at);
    draw();
  };
  draw();
  return { draw, show: (i) => { show(i); draw(); }, pad, ROW };
}

// The keys that work in every window.
export function shortcuts(invoke, now) {
  addEventListener("keydown", (e) => {
    if (e.target.matches("input")) return;
    const s = now();
    const run = {
      " ": () => invoke("toggle"),
      ArrowRight: () => e.ctrlKey ? invoke("step", { by: 1 }) : invoke("frame").then(([at]) => invoke("seek", { to: at + 5 })),
      ArrowLeft: () => e.ctrlKey ? invoke("step", { by: -1 }) : invoke("frame").then(([at]) => invoke("seek", { to: Math.max(0, at - 5) })),
      ArrowUp: () => invoke("set_volume", { v: Math.min(1, (s?.volume ?? 0) + .05) }),
      ArrowDown: () => invoke("set_volume", { v: Math.max(0, (s?.volume ?? 0) - .05) }),
      l: () => invoke("panel", { name: "library" }),
      q: () => invoke("panel", { name: "queue" }),
    }[e.key];
    if (!run || (e.key === " " && e.target.matches("button"))) return;
    e.preventDefault();
    run();
  });
  // it's a player, not a web page
  addEventListener("contextmenu", (e) => e.preventDefault());
}
