/** Lumi Lite is the same program without the character: `vite build --mode lite`, see `tauri.lite.conf.json`. */
export const LITE = import.meta.env.MODE === "lite";
export const NAME = LITE ? "Lumi Lite" : "Lumi";
