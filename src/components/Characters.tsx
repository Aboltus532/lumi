import { Plus, Trash2, UserRound } from "lucide-react";
import { useEffect, useState } from "react";
import { avatarAdd, avatarList, avatarRemove, avatarSet, AvatarSettings, Character, errorText, formatMB, getSettings, openLink, voiceDownload } from "../lib/api";
import { ensurePersona } from "../lib/persona";
import { Place, setSize, SIZE_LIMITS, useSize } from "../lib/size";

const pictures = import.meta.glob<string>("../assets/avatars/*.webp", { eager: true, query: "?url", import: "default" });
const picture = (id: string) => pictures[`../assets/avatars/${id.replace("avatar-", "")}.webp`];

function SizeSlider({ place, label }: { place: Place; label: string }) {
  const size = useSize(place);
  const [min, max] = SIZE_LIMITS[place];
  return (
    <label className="size">
      <span>
        {label}: {Math.round(size * 100)}%
      </span>
      <input type="range" min={min} max={max} step={0.01} value={size} onChange={(e) => setSize(place, Number(e.target.value))} />
    </label>
  );
}

export default function Characters() {
  const [list, setList] = useState<Character[]>([]);
  const [avatar, setAvatar] = useState<AvatarSettings | null>(null);
  const [progress, setProgress] = useState<Record<string, number>>({});
  const [inventing, setInventing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const refresh = () => avatarList().then(setList).catch((e) => setError(errorText(e)));
  useEffect(() => {
    refresh();
    getSettings()
      .then((s) => setAvatar(s.avatar))
      .catch((e) => setError(errorText(e)));
  }, []);

  async function apply(patch: Partial<AvatarSettings>) {
    if (!avatar) return false;
    const next = { ...avatar, ...patch };
    setError(null);
    try {
      await avatarSet(next);
      setAvatar(next);
      return true;
    } catch (e) {
      setError(errorText(e));
      return false;
    }
  }

  /** One click: download if needed, then she moves in. */
  async function choose(c: Character) {
    if (progress[c.id] !== undefined) return;
    setError(null);
    if (!c.installed) {
      setProgress((p) => ({ ...p, [c.id]: 0 }));
      try {
        await voiceDownload(c.id, (e) => {
          if (e.type === "progress") setProgress((p) => ({ ...p, [c.id]: Math.floor((e.done / e.total) * 100) }));
        });
        await refresh();
      } catch (e) {
        return setError(errorText(e));
      } finally {
        setProgress(({ [c.id]: _, ...rest }) => rest);
      }
    }
    await moveIn(c.id);
  }

  async function moveIn(id: string) {
    if (!(await apply({ character: id }))) return;
    await ensurePersona(id, () => setInventing(true)).catch((e) => setError(`Характер не придумался: ${errorText(e)}`));
    setInventing(false);
  }

  async function add() {
    setError(null);
    try {
      const id = await avatarAdd();
      if (!id) return;
      await refresh();
      await moveIn(id);
    } catch (e) {
      setError(errorText(e));
    }
  }

  async function remove(c: Character) {
    try {
      if (c.id === avatar?.character) await apply({ character: "", enabled: false });
      await avatarRemove(c.id);
    } catch (e) {
      setError(errorText(e));
    }
    refresh();
  }

  return (
    <div className="page wide">
      <header className="page-head">
        <h1>Персонажи</h1>
        <button className="push-right" onClick={add}>
          <Plus size={16} /> Добавить свой .vrm
        </button>
      </header>
      <p className="muted lead">
        Нажмите на персонажа, и он появится рядом с чатом. Ещё больше моделей есть на{" "}
        <button className="link" onClick={() => openLink("https://hub.vroid.com/en").catch((e) => setError(errorText(e)))}>
          VRoid Hub
        </button>
        : скачайте файл .vrm и добавьте его сюда.
      </p>
      {avatar?.character && (
        <div className="avatar-options">
          <label className="check">
            <input type="checkbox" checked={avatar.enabled} onChange={(e) => apply({ enabled: e.target.checked })} />
            <span>
              Выпустить на рабочий стол
              <small>Поверх всех окон. Двигается мышью, колесо меняет размер.</small>
            </span>
          </label>
          <label className="check">
            <input type="checkbox" checked={avatar.click_through} onChange={(e) => apply({ click_through: e.target.checked })} />
            <span>
              Пропускать клики насквозь
              <small>Чтобы персонаж не мешал в играх.</small>
            </span>
          </label>
          <SizeSlider place="home" label="Размер рядом с чатом" />
          <SizeSlider place="desktop" label="Размер на рабочем столе" />
        </div>
      )}
      {error && (
        <div className="banner error" role="alert">
          {error}
        </div>
      )}
      {inventing && (
        <div className="banner notice" role="status">
          Модель смотрит на персонажа и придумывает характер…
        </div>
      )}
      <div className="characters">
        {list.map((c) => {
          const percent = progress[c.id];
          const active = c.id === avatar?.character;
          const src = picture(c.id);
          return (
            <div key={c.id} className={active ? "character active" : "character"}>
              <button className="portrait" onClick={() => choose(c)} aria-pressed={active} aria-label={`Выбрать: ${c.title}`} disabled={!avatar}>
                {src ? <img src={src} alt="" /> : <UserRound size={64} />}
                <span className="caption">{percent !== undefined ? `Скачиваю, ${percent}%` : active ? "Сейчас с вами" : c.installed ? "Выбрать" : `Установить, ${formatMB(c.size)}`}</span>
                {percent !== undefined && <span className="bar" style={{ width: `${percent}%` }} />}
              </button>
              <div className="character-name">
                <div>
                  <strong>{c.title}</strong>
                  <small>{c.custom ? "Ваш файл" : c.license}</small>
                </div>
                {c.installed && (
                  <button className="icon-button" onClick={() => remove(c)} title={c.custom ? "Удалить копию из Lumi" : "Удалить скачанный файл"} aria-label={`Удалить: ${c.title}`}>
                    <Trash2 size={15} />
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
