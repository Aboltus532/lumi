import { Eye as Icon } from "lucide-react";
import { useVision, visionLook } from "../lib/api";

/** Shown for as long as Lumi may look at the game, and glows while she does. A click asks her to look now. */
export default function Eye() {
  const vision = useVision();
  if (!vision || vision.phase === "off") return null;
  const looking = vision.phase === "looking";
  const title = looking ? "Lumi смотрит на игру" : vision.phase === "limit" ? "Взгляды на сегодня закончились" : "Lumi поглядывает на игру. Нажмите, чтобы посмотрела сейчас";
  return (
    <button className="eye" data-phase={vision.phase} title={title} aria-label={title} disabled={looking} onClick={() => visionLook().catch(() => {})}>
      <Icon size={17} />
    </button>
  );
}
