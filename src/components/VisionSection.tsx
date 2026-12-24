import { useState } from "react";
import { errorText, GamesStatus, isCloud, Settings, useVision, visionLook } from "../lib/api";
import { LITE } from "../lib/edition";

const EVERY: [number, string][] = [
  [10, "Каждые 10 секунд"],
  [30, "Каждые 30 секунд"],
  [60, "Каждую минуту"],
  [120, "Каждые 2 минуты"],
  [300, "Каждые 5 минут"],
];
/** One look: about 1200 tokens for the picture, 600 for the text and 100 for the answer. */
const LOOK_TOKENS = 1900;

const thousands = (n: number) => (n < 1000 ? `${n}` : `${Math.round(n / 1000)} тыс.`);

interface Props {
  settings: Settings;
  status: GamesStatus | null;
  dirty: boolean;
  onChange: (patch: Partial<Settings>) => void;
}

export default function VisionSection({ settings, status, dirty, onChange }: Props) {
  const v = settings.vision;
  const live = useVision();
  const [error, setError] = useState<string | null>(null);
  const patch = (change: Partial<typeof v>) => onChange({ vision: { ...v, ...change } });

  // The running game first, then the known ones, then ticked programs Lumi has no name for.
  const names = new Map<string, string>();
  if (status?.current) names.set(status.current.exe, status.current.name);
  status?.seen.forEach(([exe, name]) => names.has(exe) || names.set(exe, name));
  v.games.forEach((exe) => names.has(exe) || names.set(exe, exe));

  return (
    <>
      <h2>Взгляд на игру</h2>
      <label className="check">
        <input type="checkbox" checked={v.enabled} onChange={(e) => patch({ enabled: e.target.checked })} />
        <span>
          Разрешить Lumi смотреть на игру (эксперимент)
          <small>Lumi иногда снимает окно игры и показывает снимок модели, а та комментирует или молчит. Другие окна в снимок не попадают, на диск он не сохраняется.</small>
        </span>
      </label>
      {v.enabled && (
        <div className="subform">
          <small className={isCloud(settings.base_url) ? "lit" : undefined}>
            {isCloud(settings.base_url)
              ? "Модель облачная: снимки вместе с никами и чатом игры уйдут её провайдеру. В соревновательных играх подсказки могут нарушать правила."
              : "Модель работает на этом компьютере, снимки его не покидают. Она займёт видеопамять рядом с игрой."}
          </small>
          <div className="field" role="group" aria-label="На какие игры можно смотреть">
            <span className="label">На какие игры можно смотреть</span>
            {names.size === 0 && <small>Запустите игру, и она появится здесь.</small>}
            {[...names].map(([exe, name]) => (
              <label className="check" key={exe}>
                <input type="checkbox" checked={v.games.includes(exe)} onChange={(e) => patch({ games: e.target.checked ? [...v.games, exe] : v.games.filter((x) => x !== exe) })} />
                <span>
                  {name}
                  {exe === status?.current?.exe && <small>Запущена сейчас</small>}
                </span>
              </label>
            ))}
          </div>
          <div className="field">
            <label htmlFor="vision_every">Как часто смотреть</label>
            <select id="vision_every" value={v.every_seconds} onChange={(e) => patch({ every_seconds: Number(e.target.value) })}>
              {EVERY.map(([n, label]) => (
                <option key={n} value={n}>
                  {label}
                </option>
              ))}
            </select>
            <small>До {thousands((3600 / v.every_seconds) * LOOK_TOKENS)} токенов в час. Если картинка не изменилась или вы в другом окне, взгляд не тратится.</small>
          </div>
          <div className="field">
            <label htmlFor="vision_limit">Взглядов в день, не больше</label>
            <select id="vision_limit" value={v.daily_looks} onChange={(e) => patch({ daily_looks: Number(e.target.value) })}>
              {[100, 200, 500, 1000, 3000].map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </select>
            {live && (
              <small>
                Сегодня: {live.usage.looks}, токенов: {thousands(live.usage.tokens)}
                {live.usage.cost > 0 && `, потрачено $${live.usage.cost.toFixed(live.usage.cost < 0.1 ? 4 : 2)}`}.
              </small>
            )}
          </div>
          <div className="field">
            <label htmlFor="vision_model">Модель для взгляда</label>
            <input id="vision_model" value={v.model} placeholder={`Как в чате: ${settings.model}`} onChange={(e) => patch({ model: e.target.value })} />
            <small>Нужна модель, которая понимает картинки, на том же сервере, что и чат.</small>
          </div>
          <div className="field">
            <button className="fit" disabled={dirty || !live || live.phase === "off" || live.phase === "looking"} onClick={() => (setError(null), visionLook().catch((e) => setError(errorText(e))))}>
              {live?.phase === "looking" ? "Смотрит…" : "Посмотри сейчас"}
            </button>
            <small>{dirty ? "Сначала сохраните изменения." : `Работает, когда запущена отмеченная игра. То же делает глазок ${LITE ? "над чатом" : "рядом с персонажем"}, а ещё можно спросить в чате или голосом: «Что мне тут делать?»`}</small>
          </div>
          {(error ?? live?.error) && (
            <div className="banner error" role="alert">
              {error ?? live?.error}
            </div>
          )}
        </div>
      )}
    </>
  );
}
