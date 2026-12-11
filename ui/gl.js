// Draws a piece of the player with a shader, and cuts its window to the shape that comes out.

const { invoke } = window.__TAURI__.core;

const VERT = `#version 300 es
in vec2 p; void main() { gl_Position = vec4(p, 0., 1.); }`;

// shared by every piece: noise, and the one lamp they all sit under (up and to the left)
const COMMON = `#version 300 es
precision highp float;
uniform vec2 uSize; uniform float uScale;
out vec4 colour;
const float PI = 3.14159265;
const vec3 LAMP = normalize(vec3(-.5, -.62, .72));
float hash(vec2 p) { p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p); f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
float fbm(vec2 p) { float a = .5, s = 0.; for (int i = 0; i < 5; i++) { s += a * noise(p); p = p * 2.03 + 17.; a *= .5; } return s; }
float box(vec2 p, vec2 b, float r) { vec2 q = abs(p) - b + r; return length(max(q, 0.)) + min(max(q.x, q.y), 0.) - r; }
vec2 here() { return vec2(gl_FragCoord.x, uSize.y * uScale - gl_FragCoord.y) / uScale; }
vec3 over(vec4 top, vec4 under) { return top.rgb * top.a + under.rgb * under.a * (1. - top.a); }
`;

export function surface(canvas, frag) {
  const gl = canvas.getContext("webgl2", { alpha: true, premultipliedAlpha: true, antialias: false });
  if (!gl) throw new Error("This computer's graphics can't draw Homescar (it needs WebGL 2).");
  const program = gl.createProgram();
  for (const [type, src] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, COMMON + frag]]) {
    const s = gl.createShader(type);
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s));
    gl.attachShader(program, s);
  }
  gl.linkProgram(program);
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  // asking the driver is slow, and the answer never changes
  const places = {};
  const at = (name) => (places[name] ??= gl.getUniformLocation(program, name));

  return {
    // numbers are floats; arrays go in as vec-n by `n`, or plain floats
    draw(values = {}) {
      const scale = window.devicePixelRatio;
      const [w, h] = [canvas.clientWidth, canvas.clientHeight];
      const [pw, ph] = [Math.round(w * scale), Math.round(h * scale)];
      if (canvas.width !== pw || canvas.height !== ph) [canvas.width, canvas.height] = [pw, ph];
      gl.viewport(0, 0, pw, ph);
      gl.uniform2f(at("uSize"), w, h);
      gl.uniform1f(at("uScale"), scale);
      for (const [name, v] of Object.entries(values)) {
        if (typeof v === "number") gl.uniform1f(at(name), v);
        else if (v.n === 3) gl.uniform3fv(at(name), v.v);
        else gl.uniform1fv(at(name), v);
      }
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    },
  };
}

// Tell the window which pixels are part of it. Call straight after drawing.
export function cut(canvas) {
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

// Draw once, cut, show, and do it again if the window moves to a screen with another scale.
export async function settle(canvas, draw) {
  draw();
  await cut(canvas);
  await invoke("ready");
  const again = () => {
    matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`).addEventListener("change", () => { draw(); cut(canvas); again(); }, { once: true });
  };
  again();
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
