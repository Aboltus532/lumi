import { LogicalSize, PhysicalPosition } from "@tauri-apps/api/dpi";
import { availableMonitors, getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useRef } from "react";
import { getSize, HEADROOM, onSize } from "../lib/size";
import type { Stage } from "../lib/stage";
import Bubble from "./Bubble";
import Eye from "./Eye";
import CharacterCanvas, { poke } from "./CharacterCanvas";

const PLACE_KEY = "lumi.avatar.place3";

const windowSize = (size: number) => new LogicalSize(Math.max(230, Math.round(390 * size)), Math.round(640 * size) + HEADROOM);

/** Resizes the window around the character's feet, so she grows and shrinks where she stands. */
async function fitWindow() {
  const win = getCurrentWindow();
  const [at, old, scale] = await Promise.all([win.outerPosition(), win.innerSize(), win.scaleFactor()]);
  const next = windowSize(getSize("desktop")).toPhysical(scale);
  if (Math.abs(next.width - old.width) < 2 && Math.abs(next.height - old.height) < 2) return;
  await win.setSize(next);
  await win.setPosition(new PhysicalPosition(Math.round(at.x + (old.width - next.width) / 2), Math.round(at.y + old.height - next.height)));
}

/** Puts the window back where it was left, unless that screen is gone. */
async function restorePlace() {
  const win = getCurrentWindow();
  await fitWindow();
  try {
    const saved = JSON.parse(localStorage.getItem(PLACE_KEY) ?? "null");
    const { width } = await win.innerSize();
    const x = saved && saved.x + width / 2;
    const screens = await availableMonitors();
    const visible = saved && screens.some(({ position: p, size: s }) => x > p.x && x < p.x + s.width && saved.y > p.y - 200 && saved.y + 40 < p.y + s.height);
    if (visible) await win.setPosition(new PhysicalPosition(saved.x, saved.y));
  } catch {
    localStorage.removeItem(PLACE_KEY);
  }
  return win.onMoved(({ payload: p }) => localStorage.setItem(PLACE_KEY, JSON.stringify({ x: p.x, y: p.y })));
}

/** The desktop window: nothing but the character on a transparent background. */
export default function Avatar() {
  const stage = useRef<Stage | null>(null);
  const press = useRef<{ x: number; y: number } | null>(null);

  useEffect(() => {
    // One change at a time: every step starts from the size the previous one left.
    let work: Promise<unknown> = restorePlace();
    const place = work as ReturnType<typeof restorePlace>;
    let waiting = false;
    const off = onSize(() => {
      if (waiting) return;
      waiting = true;
      work = work.catch(() => {}).then(() => ((waiting = false), fitWindow()));
    });
    return () => {
      off();
      void place.then((stop) => stop()).catch(() => {});
    };
  }, []);

  return (
    <div className="avatar" title="Перетаскивайте мышью, колесо меняет размер">
      <Bubble />
      <Eye />
      <div
        className="figure"
        onPointerDown={(e) => e.button === 0 && (press.current = { x: e.clientX, y: e.clientY })}
        onPointerMove={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          stage.current?.lookAt({ x: ((e.clientX - r.left) / r.width) * 2 - 1, y: ((e.clientY - r.top) / r.height) * 2 - 1 });
          const from = press.current;
          if (from && Math.hypot(e.clientX - from.x, e.clientY - from.y) > 4) {
            press.current = null;
            getCurrentWindow().startDragging().catch(() => {});
          }
        }}
        onPointerLeave={() => stage.current?.lookAt(null)}
        onPointerUp={(e) => {
          if (press.current) poke(stage.current, e.currentTarget, e.clientX, e.clientY);
          press.current = null;
        }}
      >
        <CharacterCanvas place="desktop" stageRef={stage} greet />
      </div>
    </div>
  );
}
