import { Check } from "lucide-react";
import { useState } from "react";
import { ComponentStatus, errorText, formatMB, voiceDownload } from "../lib/api";

/** Downloadable parts: size, licence and a button that turns into progress. */
export default function Downloads({ items, onChanged }: { items: ComponentStatus[]; onChanged: () => void }) {
  const [progress, setProgress] = useState<Record<string, { label: string; percent: number }>>({});
  const [error, setError] = useState<string | null>(null);

  async function download(c: ComponentStatus) {
    const show = (label: string, percent: number) => setProgress((p) => ({ ...p, [c.id]: { label, percent } }));
    setError(null);
    show("Подключаюсь…", 0);
    try {
      await voiceDownload(c.id, (e) => {
        if (e.type === "progress") show(`${formatMB(e.done)} из ${formatMB(e.total)}`, Math.floor((e.done / e.total) * 100));
        else if (e.type === "verifying") show("Проверяю и распаковываю…", 100);
      });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setProgress(({ [c.id]: _, ...rest }) => rest);
      onChanged();
    }
  }

  return (
    <div className="components">
      {items.map((c) => {
        const p = progress[c.id];
        return (
          <div key={c.id} className="component">
            <div>
              {c.title}
              <small>
                {formatMB(c.size)}, {c.license}
              </small>
            </div>
            {p ? (
              <div className="progress" role="status">
                <div className="bar" style={{ width: `${p.percent}%` }} />
                <span>{p.label}</span>
              </div>
            ) : c.installed ? (
              <span className="good installed">
                <Check size={16} /> Скачано
              </span>
            ) : (
              <button onClick={() => download(c)}>Скачать</button>
            )}
          </div>
        );
      })}
      {error && (
        <div className="banner error" role="alert">
          {error}
        </div>
      )}
    </div>
  );
}
