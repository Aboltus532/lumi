import { useEffect, useState } from "react";

/** How big the character is: beside the chat and on the desktop, 1 = full height. */
export type Place = "home" | "desktop";
export const SIZE_LIMITS: Record<Place, [number, number]> = { home: [0.4, 2.5], desktop: [0.4, 1.6] };
const DEFAULTS: Record<Place, number> = { home: 0.82, desktop: 0.8 };
/** Space above the head in the desktop window, for speech bubbles and raised arms. */
export const HEADROOM = 96;
const key = (place: Place) => `lumi.size.${place}`;
const CHANGED = "lumi-size";

export function getSize(place: Place): number {
  const [min, max] = SIZE_LIMITS[place];
  const saved = Number(localStorage.getItem(key(place)));
  return saved ? Math.min(Math.max(saved, min), max) : DEFAULTS[place];
}

export function setSize(place: Place, size: number) {
  const [min, max] = SIZE_LIMITS[place];
  localStorage.setItem(key(place), Math.min(Math.max(size, min), max).toFixed(3));
  dispatchEvent(new Event(CHANGED));
}

/** Calls back on every change, also when it was made in Lumi's other window. */
export function onSize(callback: () => void) {
  addEventListener(CHANGED, callback);
  addEventListener("storage", callback);
  return () => {
    removeEventListener(CHANGED, callback);
    removeEventListener("storage", callback);
  };
}

export function useSize(place: Place) {
  const [size, update] = useState(() => getSize(place));
  useEffect(() => onSize(() => update(getSize(place))), [place]);
  return size;
}
