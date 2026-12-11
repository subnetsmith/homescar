// What the player you're wearing sounds like: its keys, starting and stopping, and changing the song.
// They're recordings of real things, which the engine plays over the music. The plain players make no sound.
import { worn } from "./theme.js";

const SOUNDS = {
  limpet: "stone", abalone: "stone", squid: "stone",
  tape: "tape", walkman: "walkman", tv: "tv", scope: "scope", meter: "meter", laptop: "laptop", craft: "craft", manga: "manga",
};
let take = 0;

// "go", "next", or "key": there are three takes of a key, so it never sounds the same twice running
export function click(what) {
  const set = SOUNDS[worn.look];
  if (set) window.__TAURI__.core.invoke("click", { name: `${set}-${what}${what === "key" ? 1 + take++ % 3 : ""}` });
}
