import { useRef, useState } from "react";
import { EVENT_CHAT_BUSY, EVENT_SPEECH_LEVEL, EVENT_VOICE_STATE, VoicePhase, VoiceStateEvent } from "../lib/api";
import { useEvent } from "../lib/useEvent";

/** Lumi's light: breathes at rest, turns blue while listening, flickers with her voice. */
export default function Lamp({ size }: { size: number }) {
  const ref = useRef<HTMLDivElement>(null);
  const [phase, setPhase] = useState<VoicePhase>("idle");
  const [busy, setBusy] = useState(false);
  useEvent<VoiceStateEvent>(EVENT_VOICE_STATE, (e) => setPhase(e.phase));
  useEvent<boolean>(EVENT_CHAT_BUSY, setBusy);
  // Thirty updates a second go straight to CSS, without re-rendering.
  useEvent<number>(EVENT_SPEECH_LEVEL, (level) => ref.current?.style.setProperty("--level", level.toFixed(2)));
  const state = phase !== "idle" ? phase : busy ? "thinking" : "idle";
  return <div ref={ref} className={`lamp ${state}`} style={{ width: size, height: size }} aria-hidden />;
}
