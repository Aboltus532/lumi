import { MonitorUp, UserRound, Undo2 } from "lucide-react";
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { avatarList, avatarSet, AvatarSettings, EVENT_CHAT_BUSY, EVENT_SPEECH_LEVEL, EVENT_VOICE_STATE, getSettings, VoiceStateEvent } from "../lib/api";
import { LITE } from "../lib/edition";
import type { Stage } from "../lib/stage";
import { useEvent } from "../lib/useEvent";
import Bubble from "./Bubble";
import Chat from "./Chat";
import Eye from "./Eye";
import Lamp from "./Lamp";

const poke: typeof import("./CharacterCanvas").poke = (...args) => void (LITE || import("./CharacterCanvas").then((m) => m.poke(...args)));
const CharacterCanvas = LITE ? () => null : lazy(() => import("./CharacterCanvas"));

function useMood() {
  const [phase, setPhase] = useState("idle");
  const [busy, setBusy] = useState(false);
  const [speaking, setSpeaking] = useState(false);
  useEvent<VoiceStateEvent>(EVENT_VOICE_STATE, (e) => setPhase(e.phase));
  useEvent<boolean>(EVENT_CHAT_BUSY, setBusy);
  const quiet = useRef(0);
  useEvent<number>(EVENT_SPEECH_LEVEL, (level) => {
    if (level > 0.02) {
      quiet.current = 0;
      setSpeaking(true);
    } else if (level === 0 && ++quiet.current > 0) setSpeaking(false);
  });
  if (phase === "listening") return "Слушаю вас";
  if (phase === "transcribing") return "Разбираю слова";
  if (speaking) return "Говорю";
  return busy ? "Думаю" : "Я рядом";
}

/** Lumi Lite: the conversation takes the whole place, remarks appear above it. */
function Conversation() {
  return (
    <div className="home lite">
      <Bubble />
      <Eye />
      <Chat />
    </div>
  );
}

/** The first screen: the character on her stage and the conversation beside her. */
function WithCharacter({ visible, onCharacters }: { visible: boolean; onCharacters: () => void }) {
  const [avatar, setAvatar] = useState<AvatarSettings | null>(null);
  const [name, setName] = useState("Lumi");
  const stage = useRef<Stage | null>(null);
  const mood = useMood();

  // The choice is made in another section, so look again on every return.
  useEffect(() => {
    if (!visible) return;
    getSettings()
      .then(async ({ avatar }) => {
        setAvatar(avatar);
        setName((await avatarList()).find((c) => c.id === avatar.character)?.title ?? "Lumi");
      })
      .catch(() => {});
  }, [visible]);

  async function setDesktop(enabled: boolean) {
    if (!avatar) return;
    const next = { ...avatar, enabled };
    await avatarSet(next).then(() => setAvatar(next)).catch(() => {});
  }

  const here = avatar?.character && !avatar.enabled;
  return (
    <div className="home">
      <section
        className="stage"
        aria-label="Персонаж"
        onPointerMove={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          stage.current?.lookAt({ x: ((e.clientX - r.left) / r.width) * 2 - 1, y: ((e.clientY - r.top) / r.height) * 2 - 1 });
        }}
        onPointerLeave={() => stage.current?.lookAt(null)}
      >
        <div className="halo" />
        <div className="floor" />
        {!avatar?.enabled && <Bubble />}
        <Eye />
        {here ? (
          <div className="figure" key={avatar.character} onClick={(e) => poke(stage.current, e.currentTarget, e.clientX, e.clientY)}>
            <Suspense>
              <CharacterCanvas place="home" stageRef={stage} greet />
            </Suspense>
          </div>
        ) : (
          <div className="figure alone">
            <Lamp size={150} />
            {avatar?.enabled && avatar.character ? (
              <button onClick={() => setDesktop(false)}>
                <Undo2 size={16} /> Позвать с рабочего стола
              </button>
            ) : (
              avatar && (
                <button className="primary" onClick={onCharacters}>
                  <UserRound size={16} /> Выбрать персонажа
                </button>
              )
            )}
          </div>
        )}
        <footer className="plate">
          <div>
            <strong>{name}</strong>
            <span role="status">{mood}</span>
          </div>
          {here && (
            <button className="icon-button" onClick={() => setDesktop(true)} title="Выпустить на рабочий стол" aria-label="Выпустить на рабочий стол">
              <MonitorUp size={18} />
            </button>
          )}
          <button className="icon-button" onClick={onCharacters} title="Сменить персонажа" aria-label="Сменить персонажа">
            <UserRound size={18} />
          </button>
        </footer>
      </section>
      <Chat />
    </div>
  );
}

export default LITE ? Conversation : WithCharacter;
