import { X } from "lucide-react";
import { useEffect, useState } from "react";
import { LITE } from "../lib/edition";
import VisionSection from "./VisionSection";
import { companionPreview, errorText, GamesStatus, gamesStatus, isCloud, ReactionMode, Settings } from "../lib/api";

const MODES: [ReactionMode, string, string][] = [
  ["off", "Выключены", "Lumi не комментирует игры."],
  ["phrases", "Готовые фразы", "Без интернета и без модели."],
  ["ai", "Через ИИ", "Реплики про игру и ответы на щелчки придумывает ваша модель, в своём характере."],
];

const time = (minutes: number) => (minutes < 60 ? `${minutes} мин` : `${Math.floor(minutes / 60)} ч ${minutes % 60} мин`);

export default function ReactionsSection({ settings, dirty, onChange }: { settings: Settings; dirty: boolean; onChange: (patch: Partial<Settings>) => void }) {
  const r = settings.reactions;
  const [status, setStatus] = useState<GamesStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const look = () => gamesStatus().then(setStatus).catch((e) => setError(errorText(e)));
    look();
    const timer = setInterval(look, 5000);
    return () => clearInterval(timer);
  }, []);

  const patch = (change: Partial<typeof r>) => onChange({ reactions: { ...r, ...change } });
  const mark = (exe: string, game: boolean) =>
    patch({
      added: game ? [...r.added.filter((x) => x !== exe), exe] : r.added.filter((x) => x !== exe),
      ignored: game ? r.ignored.filter((x) => x !== exe) : [...r.ignored.filter((x) => x !== exe), exe],
    });
  const forget = (exe: string) => patch({ added: r.added.filter((x) => x !== exe), ignored: r.ignored.filter((x) => x !== exe) });

  async function preview() {
    setBusy(true);
    setError(null);
    await companionPreview().catch((e) => setError(errorText(e)));
    setBusy(false);
  }

  const cloud = isCloud(settings.base_url);
  const others = status?.programs.filter(([exe]) => exe !== status.current?.exe && !r.added.includes(exe) && !r.ignored.includes(exe)) ?? [];
  const marked = [...r.added.map((exe) => [exe, "игра"]), ...r.ignored.map((exe) => [exe, "не игра"])];

  return (
    <>
      <div className="field">
        <span className="label">Реакции на игры</span>
        <div className="presets">
          {MODES.map(([id, name, hint]) => (
            <button key={id} aria-pressed={r.games === id} onClick={() => patch({ games: id })}>
              <strong>{name}</strong>
              <small>{hint}</small>
            </button>
          ))}
        </div>
        {r.games === "ai" && (
          <small className={cloud ? "lit" : undefined}>
            {cloud ? "Модель облачная: её провайдер будет получать название игры и время в ней." : "Модель работает на этом компьютере, название игры его не покидает."}
          </small>
        )}
      </div>
      {(r.games !== "off" || settings.vision.enabled) && (
        <label className="check">
          <input type="checkbox" checked={r.speak} onChange={(e) => patch({ speak: e.target.checked })} />
          <span>
            Говорить вслух
            <small>Иначе реплика появится только {LITE ? "в облачке над чатом" : "в облачке над персонажем"}.</small>
          </span>
        </label>
      )}
      {r.games !== "off" && (
        <>
          <div className="field">
            <label htmlFor="every">Напоминать о себе во время игры</label>
            <select id="every" value={r.every_minutes} onChange={(e) => patch({ every_minutes: Number(e.target.value) })}>
              <option value={0}>Никогда</option>
              {[15, 30, 45, 60, 120].map((m) => (
                <option key={m} value={m}>
                  Каждые {m} минут
                </option>
              ))}
            </select>
          </div>
          <div className="field">
            <button className="fit" onClick={preview} disabled={busy || dirty}>
              {busy ? "Придумывает…" : "Показать реакцию"}
            </button>
            <small>{dirty ? "Сначала сохраните изменения." : "Lumi отреагирует так, будто вы только что запустили игру."}</small>
          </div>
        </>
      )}

      <VisionSection settings={settings} status={status} dirty={dirty} onChange={onChange} />

      <h2>Что запущено</h2>
      <p className="muted">Lumi узнаёт игры из Steam, Epic, GOG, Riot, Xbox и Ubisoft, игры из списка Windows и полноэкранные программы. Если ошиблась, поправьте.</p>
      {status?.current ? (
        <div className="program now">
          <div>
            <strong>{status.current.name}</strong>
            <small>
              Сейчас: {time(status.current.session_minutes)}, всего при Lumi: {time(status.current.total_minutes)}
            </small>
          </div>
          <button onClick={() => mark(status.current!.exe, false)}>Это не игра</button>
        </div>
      ) : (
        <p>Сейчас вы ни во что не играете.</p>
      )}
      {others.length > 0 && (
        <details>
          <summary>Другие открытые программы: {others.length}</summary>
          {others.map(([exe, title]) => (
            <div className="program" key={exe}>
              <div>
                <strong>{title}</strong>
                <small>{exe}</small>
              </div>
              <button onClick={() => mark(exe, true)}>Это игра</button>
            </div>
          ))}
        </details>
      )}
      {marked.map(([exe, kind]) => (
        <div className="program" key={exe}>
          <div>
            <strong>{exe}</strong>
            <small>Вы отметили: {kind}</small>
          </div>
          <button className="icon-button" onClick={() => forget(exe)} title="Убрать отметку" aria-label={`Убрать отметку: ${exe}`}>
            <X size={16} />
          </button>
        </div>
      ))}
      {error && (
        <div className="banner error" role="alert">
          {error}
        </div>
      )}
    </>
  );
}
