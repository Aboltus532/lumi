/** Colour moods of the interface: the accent and the two aurora colours live in styles.css. */
export const LOOKS = [
  ["amber", "Янтарь"],
  ["lilac", "Сирень"],
  ["ice", "Лёд"],
  ["rose", "Роза"],
  ["mint", "Мята"],
] as const;
export type Look = (typeof LOOKS)[number][0];

const KEY = "lumi.look";
export const currentLook = (): Look => LOOKS.find(([id]) => id === localStorage.getItem(KEY))?.[0] ?? "amber";
export function applyLook(look: Look = currentLook()) {
  localStorage.setItem(KEY, look);
  document.documentElement.dataset.look = look;
}
