import { RefObject, useEffect, useRef, useState } from "react";
import { avatarModel, companionPoke, errorText, EVENT_CHAT_BUSY, EVENT_COMPANION, EVENT_MOOD, EVENT_SPEECH_LEVEL, EVENT_VOICE_STATE, Line, VoiceStateEvent } from "../lib/api";
import { getSize, HEADROOM, onSize, Place, setSize } from "../lib/size";
import { Stage } from "../lib/stage";
import { useEvent } from "../lib/useEvent";

/** The living character: loads the chosen model and follows the conversation. */
export default function CharacterCanvas({ place, stageRef, greet = false }: { place: Place; stageRef?: RefObject<Stage | null>; greet?: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const stage = useRef<Stage | null>(null);
  const [message, setMessage] = useState<string | null>("Уже иду…");

  async function load() {
    const target = stage.current;
    try {
      const bytes = await avatarModel();
      if (!bytes.byteLength) return setMessage("Выберите персонажа в разделе «Персонажи».");
      await target?.load(bytes);
      if (target !== stage.current) return;
      setMessage(null);
      if (greet) ["happy", "wave"].forEach((tag) => target?.play(tag));
    } catch (e) {
      if (target === stage.current) setMessage(`Не удалось показать персонажа: ${errorText(e)}`);
    }
  }

  useEffect(() => {
    let s: Stage;
    try {
      s = new Stage(canvas.current!);
    } catch {
      setMessage("Видеокарта не дала нарисовать персонажа (нет WebGL).");
      return;
    }
    stage.current = s;
    if (stageRef) stageRef.current = s;
    if (import.meta.env.DEV) Object.assign(window, { lumiStage: s });
    const box = canvas.current!.parentElement!;
    // On the desktop the window itself grows, and she fills it up to the space for speech and raised arms.
    const fit = () => (s.resize(), s.setSize(place === "home" ? getSize("home") : Math.max(0.3, 1 - HEADROOM / box.clientHeight)));
    fit();
    const offSize = onSize(fit);
    const resize = new ResizeObserver(fit);
    resize.observe(box);
    // React cannot cancel wheel events, and the page behind must not scroll.
    const onWheel = (e: WheelEvent) => (e.preventDefault(), setSize(place, getSize(place) * Math.exp(-e.deltaY / 1200)));
    box.addEventListener("wheel", onWheel, { passive: false });
    load();
    return () => {
      offSize();
      resize.disconnect();
      box.removeEventListener("wheel", onWheel);
      stage.current = null;
      if (stageRef) stageRef.current = null;
      s.dispose();
    };
  }, [place]);

  useEvent("avatar-changed", load);
  useEvent<string>(EVENT_MOOD, (tag) => stage.current?.play(tag));
  useEvent<Line>(EVENT_COMPANION, (line) => line.tags.forEach((tag) => stage.current?.play(tag)));
  useEvent<number>(EVENT_SPEECH_LEVEL, (level) => stage.current && (stage.current.level = level));
  const listening = useRef(false);
  const busy = useRef(false);
  const settle = () => stage.current && (stage.current.mood = listening.current ? "listening" : busy.current ? "thinking" : "idle");
  useEvent<VoiceStateEvent>(EVENT_VOICE_STATE, (e) => ((listening.current = e.phase !== "idle"), settle()));
  useEvent<boolean>(EVENT_CHAT_BUSY, (b) => ((busy.current = b), settle()));

  return (
    <>
      <canvas ref={canvas} />
      {message && <p>{message}</p>}
    </>
  );
}

/** Reacts to a click at a point of the canvas's box. */
export function poke(stage: Stage | null, box: HTMLElement, clientX: number, clientY: number) {
  const r = box.getBoundingClientRect();
  const part = stage?.partAt(clientX - r.left, clientY - r.top);
  if (part) companionPoke(part).catch(() => {});
}
