// The display: text as rows of round dots. Letters the 5x7 set doesn't have (日本語, é, ж) are drawn
// small with the system's font and read back as dots, so any title can be shown.

const FIVE_BY_SEVEN =
  "0000000000 00005f0000 0007000700 147f147f14 242a7f2a12 2313086462 3649562050 0005030000 001c224100 0041221c00 14083e0814 08083e0808 " +
  "0050300000 0808080808 0060600000 2010080402 3e5149453e 00427f4000 4261514946 2141454b31 1814127f10 2745454539 3c4a494930 0171090503 " +
  "3649494936 064949291e 0036360000 0056360000 0814224100 1414141414 0041221408 0201510906 324979413e 7e1111117e 7f49494936 3e41414122 " +
  "7f4141221c 7f49494941 7f09090901 3e4149497a 7f0808087f 00417f4100 2040413f01 7f08142241 7f40404040 7f020c027f 7f0408107f 3e4141413e " +
  "7f09090906 3e4151215e 7f09192946 4649494931 01017f0101 3f4040403f 1f2040201f 3f4038403f 6314081463 0708700807 6151494543 007f414100 " +
  "0204081020 0041417f00 0402010204 4040404040 0001020400 2054545478 7f48444438 3844444420 384444487f 3854545418 087e090102 0c5252523e " +
  "7f08040478 00447d4000 2040443d00 7f10284400 00417f4000 7c04180478 7c08040478 3844444438 7c14141408 081414187c 7c08040408 4854545420 " +
  "043f444020 3c4040207c 1c2040201c 3c4030403c 4428102844 0c5050503c 4464544c44 0008364100 00007f0000 0041360800 0804081008";
const glyphs = FIVE_BY_SEVEN.split(" ").map((g) => g.match(/../g).map((c) => parseInt(c, 16)));

export const TALL = 11;
const pen = Object.assign(document.createElement("canvas"), { width: 24, height: 16 }).getContext("2d", { willReadFrequently: true });

// A letter as columns; bit 0 is the top of TALL rows.
const made = new Map();
function letter(ch) {
  if (made.has(ch)) return made.get(ch);
  const code = ch.codePointAt(0) - 32;
  let cols;
  if (glyphs[code]) {
    cols = glyphs[code].map((c) => c << 2);
    // space and the thin ones don't need five columns
    while (cols.length > 3 && cols[0] === 0) cols.shift();
    while (cols.length > 3 && cols.at(-1) === 0) cols.pop();
  } else {
    pen.clearRect(0, 0, 24, 16);
    pen.font = "11px 'MS Gothic', 'Noto Sans CJK JP', 'Noto Sans', sans-serif";
    pen.textBaseline = "alphabetic";
    pen.fillText(ch, 1, 10);
    const w = Math.min(22, Math.max(2, Math.ceil(pen.measureText(ch).width)));
    const d = pen.getImageData(1, 0, w, TALL).data;
    cols = Array.from({ length: w }, (_, x) => {
      let bits = 0;
      for (let y = 0; y < TALL; y++) if (d[(y * w + x) * 4 + 3] > 105) bits |= 1 << y;
      return bits;
    });
  }
  if (made.size > 2000) made.clear();
  made.set(ch, cols);
  return cols;
}

export const columns = (text) => [...text].flatMap((ch) => [...letter(ch), 0]);
