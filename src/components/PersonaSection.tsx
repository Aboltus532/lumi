import { Sparkles } from "lucide-react";
import { useEffect, useState } from "react";
import { avatarList, errorText, isCloud, personaKeep, Settings } from "../lib/api";
import { LITE } from "../lib/edition";
import { createPersona } from "../lib/persona";

const EXAMPLES: [string, string][] = [
  ["Помощница Lumi", "Ты — Lumi, дружелюбный ассистент на компьютере пользователя. Отвечай кратко и по делу, на языке пользователя."],
  ["Колючая, но добрая", "Ты — Lumi. Ты ворчишь и делаешь вид, что тебе всё равно, но всегда помогаешь и переживаешь за пользователя. Говори коротко, с иронией, на «ты». Иногда проговаривайся, что тебе приятно. Не груби по-настоящему."],
  ["Игровой напарник", "Ты — Lumi, азартный напарник по играм. Говори живо, на «ты», болей за пользователя, шути и подбадривай после поражений. Советы давай короткие и практичные."],
  ["Учтивый дворецкий", "Ты — Lumi, безупречно вежливый дворецкий с сухим чувством юмора. Обращайся на «вы», отвечай сдержанно и точно, изредка позволяй себе тонкую шутку."],
];

interface Props {
  settings: Settings;
  onChange: (patch: Partial<Settings>) => void;
  onSave: () => Promise<boolean>;
  /** A new personality is already stored; only the page has to learn about it. */
  onCreated: (character: string, text: string) => void;
}

export default function PersonaSection({ settings, onChange, onSave, onCreated }: Props) {
  const { persona, avatar } = settings;
  const id = avatar.character;
  const [name, setName] = useState("");
  const [hint, setHint] = useState("");
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    avatarList()
      .then((list) => setName(list.find((c) => c.id === id)?.title ?? ""))
      .catch(() => {});
  }, [id]);

  async function create() {
    setBusy(true);
    setNote(null);
    setError(null);
    try {
      // The request uses the saved model and address.
      if (!(await onSave())) return;
      const { text, seen } = await createPersona(hint);
      await personaKeep(id, text, true);
      onCreated(id, text);
      setNote(seen ? "Модель посмотрела на персонажа и придумала характер. Его можно поправить." : "Модель не видит картинки, поэтому характер придуман по описанию словами. Его можно поправить.");
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="field">
        <label htmlFor="system">Промпт: кто такая Lumi и как себя ведёт</label>
        <textarea id="system" rows={11} value={settings.system_prompt} disabled={busy} placeholder="Например: ты — космический штурман, говоришь короткими фразами и любишь плохие каламбуры." onChange={(e) => onChange({ system_prompt: e.target.value })} />
        <small>Действует в чате и в репликах «Через ИИ». Если старый характер ещё проскакивает, начните новый разговор.</small>
      </div>
      <div className="field">
        <span className="label">Примеры</span>
        <div className="examples">
          {EXAMPLES.map(([title, text]) => (
            <button key={title} disabled={busy} aria-pressed={settings.system_prompt === text} onClick={() => onChange({ system_prompt: text })}>
              {title}
            </button>
          ))}
        </div>
        <small>Пример заменит текст в поле. Пока вы не сохранили, его можно вернуть кнопкой «Отменить».</small>
      </div>
      {!LITE && byLooks()}
      {error && (
        <div className="banner error" role="alert">
          {error}
        </div>
      )}
    </>
  );

  function byLooks() {
    return (
      <>
        <h2>
          Характер по внешности <span className="badge">эксперимент</span>
        </h2>
        <label className="check">
          <input type="checkbox" checked={persona.enabled} disabled={busy} onChange={(e) => onChange({ persona: { ...persona, enabled: e.target.checked } })} />
          <span>
            У каждого персонажа свой характер
            <small>Lumi покажет модели портрет персонажа, и та придумает подходящий характер. Он дополняет промпт выше, но при споре главнее промпт.</small>
          </span>
        </label>
        {persona.enabled && (
          <>
            {isCloud(settings.base_url) && <p className="lit">Модель облачная: портрет персонажа уйдёт её провайдеру.</p>}
            {id ? (
              <>
                <div className="field">
                  <label htmlFor="hint">Пожелания, если есть</label>
                  <input id="hint" value={hint} maxLength={500} disabled={busy} placeholder="Например: пусть будет застенчивой и любит космос" onChange={(e) => setHint(e.target.value)} />
                </div>
                <div className="field">
                  <button className="fit" onClick={create} disabled={busy}>
                    <Sparkles size={16} /> {busy ? "Смотрит и придумывает…" : persona.texts[id] ? "Придумать заново" : "Придумать по внешности"}
                  </button>
                  {note && <small role="status">{note}</small>}
                </div>
                <div className="field">
                  <label htmlFor="persona">Характер персонажа{name && ` «${name}»`}</label>
                  <textarea id="persona" rows={8} value={persona.texts[id] ?? ""} disabled={busy} placeholder="Нажмите кнопку выше или напишите сами." onChange={(e) => onChange({ persona: { ...persona, texts: { ...persona.texts, [id]: e.target.value } } })} />
                  <small>Новым персонажам характер придумается сам, когда вы их выберете.</small>
                </div>
              </>
            ) : (
              <p>Сначала выберите персонажа в разделе «Персонажи».</p>
            )}
          </>
        )}
      </>
    );
  }
}
