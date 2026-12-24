import { useEffect, useState } from "react";
import { EVENT_COMPANION, Line } from "../lib/api";
import { useEvent } from "../lib/useEvent";

/** What the character says on her own, outside the conversation. */
export default function Bubble() {
  const [line, setLine] = useState<Line | null>(null);
  useEvent<Line>(EVENT_COMPANION, setLine);
  useEffect(() => {
    if (!line) return;
    const timer = setTimeout(() => setLine(null), 3500 + line.text.length * 70);
    return () => clearTimeout(timer);
  }, [line]);
  return (
    <div className="bubble-place" role="status">
      {line && (
        <div className="bubble" key={line.text}>
          {line.text}
        </div>
      )}
    </div>
  );
}
