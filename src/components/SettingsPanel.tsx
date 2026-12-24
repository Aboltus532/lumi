import { useEffect, useState } from "react";
import { errorText, getSettings, hasApiKey, listModels, ProviderKind, saveSettings, setApiKey, Settings } from "../lib/api";
import { applyLook, currentLook, LOOKS } from "../lib/look";
import AboutSection from "./AboutSection";
import PersonaSection from "./PersonaSection";
import ReactionsSection from "./ReactionsSection";
import ToolsSection from "./ToolsSection";
import VoiceSection from "./VoiceSection";

const PRESETS: { name: string; provider: ProviderKind; base_url: string; hint: string }[] = [
  { name: "Ollama", provider: "ollama", base_url: "http://localhost:11434", hint: "Локально и бесплатно. Нужна установленная Ollama." },
  { name: "LM Studio", provider: "open_ai_compatible", base_url: "http://localhost:1234/v1", hint: "Локально и бесплатно. Включите сервер в LM Studio." },
  { name: "OpenRouter", provider: "open_ai_compatible", base_url: "https://openrouter.ai/api/v1", hint: "Облако: нужен ваш ключ, сообщения уходят провайдеру." },
];

const TABS = [
  ["model", "Модель"],
  ["persona", "Характер"],
  ["voice", "Голос"],
  ["reactions", "Реакции"],
  ["tools", "Инструменты"],
  ["look", "Вид"],
  ["about", "О Lumi"],
] as const;
type Tab = (typeof TABS)[number][0];

export default function SettingsPanel({ first = "model" }: { first?: Tab }) {
  const [tab, setTab] = useState<Tab>(first);
  const [stored, setStored] = useState<Settings | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [look, setLook] = useState(currentLook);
  const [models, setModels] = useState<string[]>([]);
  const [keySaved, setKeySaved] = useState(false);
  const [newKey, setNewKey] = useState("");
  const [status, setStatus] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    getSettings()
      .then((s) => (setStored(s), setSettings(s)))
      .catch((e) => setError(errorText(e)));
    hasApiKey().then(setKeySaved).catch(() => setKeySaved(false));
  }, []);

  if (!settings) return <div className="page">{error ? <div className="banner error">{error}</div> : <p className="muted">Загрузка…</p>}</div>;

  const update = (patch: Partial<Settings>) => {
    setSettings({ ...settings, ...patch });
    setStatus(null);
  };
  const dirty = newKey.trim() !== "" || JSON.stringify(settings) !== JSON.stringify(stored);
  const preset = PRESETS.find((p) => p.provider === settings.provider && p.base_url === settings.base_url);

  async function save(): Promise<boolean> {
    if (!settings) return false;
    setError(null);
    try {
      if (newKey.trim()) {
        await setApiKey(newKey);
        setKeySaved(true);
        setNewKey("");
      }
      await saveSettings(settings);
      setStored(settings);
      setStatus("Сохранено");
      return true;
    } catch (e) {
      // Settings may be stored even when applying one of them failed.
      getSettings().then(setStored).catch(() => {});
      setError(errorText(e));
      return false;
    }
  }

  function addPersona(character: string, text: string) {
    const add = (s: Settings | null) => s && { ...s, persona: { ...s.persona, texts: { ...s.persona.texts, [character]: text } } };
    setStored(add);
    setSettings(add);
  }

  async function refreshModels() {
    if (!(await save())) return;
    setStatus("Получаю список моделей…");
    try {
      const names = await listModels();
      setModels(names);
      setStatus(names.length ? `Найдено моделей: ${names.length}. Выберите в поле «Модель».` : "Сервер не вернул ни одной модели.");
    } catch (e) {
      setModels([]);
      setStatus(null);
      setError(errorText(e));
    }
  }

  async function removeKey() {
    try {
      await setApiKey("");
      setKeySaved(false);
    } catch (e) {
      setError(errorText(e));
    }
  }

  return (
    <div className="page settings">
      <header className="page-head">
        <h1>Настройки</h1>
      </header>
      <div className="segments" role="tablist">
        {TABS.map(([id, label]) => (
          <button key={id} role="tab" aria-selected={tab === id} onClick={() => setTab(id)}>
            {label}
          </button>
        ))}
      </div>

      <div className="form">
        {tab === "model" && (
          <>
            <div className="field">
              <span className="label">Где работает модель</span>
              <div className="presets">
                {PRESETS.map((p) => (
                  <button key={p.name} aria-pressed={p === preset} onClick={() => update({ provider: p.provider, base_url: p.base_url })}>
                    <strong>{p.name}</strong>
                    <small>{p.hint}</small>
                  </button>
                ))}
              </div>
            </div>
            <div className="field">
              <label htmlFor="provider">Тип сервера</label>
              <select id="provider" value={settings.provider} onChange={(e) => update({ provider: e.target.value as ProviderKind })}>
                <option value="ollama">Ollama</option>
                <option value="open_ai_compatible">OpenAI-совместимый (LM Studio, llama.cpp, OpenRouter)</option>
              </select>
            </div>
            <div className="field">
              <label htmlFor="base_url">Адрес</label>
              <input id="base_url" value={settings.base_url} onChange={(e) => update({ base_url: e.target.value })} />
            </div>
            {settings.provider === "open_ai_compatible" && (
              <div className="field">
                <label htmlFor="key">API-ключ</label>
                <div className="row">
                  <input id="key" type="password" autoComplete="off" value={newKey} placeholder={keySaved ? "Сохранён, введите новый для замены" : "Для локальных серверов не нужен"} onChange={(e) => setNewKey(e.target.value)} />
                  {keySaved && <button onClick={removeKey}>Удалить</button>}
                </div>
                <small>Хранится в диспетчере учётных данных Windows.</small>
              </div>
            )}
            <div className="field">
              <label htmlFor="model">Модель</label>
              <div className="row">
                <input id="model" list="models" value={settings.model} onChange={(e) => update({ model: e.target.value })} />
                <datalist id="models">
                  {models.map((m) => (
                    <option key={m} value={m} />
                  ))}
                </datalist>
                <button onClick={refreshModels}>Получить список</button>
              </div>
            </div>
            <div className="field">
              <label htmlFor="temperature">Температура: {settings.temperature.toFixed(1)}</label>
              <input id="temperature" type="range" min={0} max={2} step={0.1} value={settings.temperature} onChange={(e) => update({ temperature: Number(e.target.value) })} />
              <small>Меньше — точнее и предсказуемее, больше — разнообразнее.</small>
            </div>
          </>
        )}
        {tab === "persona" && <PersonaSection settings={settings} onChange={update} onSave={save} onCreated={addPersona} />}
        {tab === "voice" && <VoiceSection voice={settings.voice} onChange={(patch) => update({ voice: { ...settings.voice, ...patch } })} />}
        {tab === "reactions" && <ReactionsSection settings={settings} dirty={dirty} onChange={update} />}
        {tab === "about" && <AboutSection auto={settings.check_updates} onAuto={(check_updates) => update({ check_updates })} />}
        {tab === "look" && (
          <div className="field">
            <span className="label">Настроение</span>
            <div className="looks">
              {LOOKS.map(([id, label]) => (
                <button key={id} data-look={id} aria-pressed={look === id} onClick={() => (applyLook(id), setLook(id))}>
                  <i />
                  {label}
                </button>
              ))}
            </div>
            <small>Меняет цвет огонька, кнопок и северного сияния. Применяется сразу.</small>
          </div>
        )}
        {tab === "tools" && <ToolsSection settings={settings} onChange={update} />}
      </div>

      {(dirty || status || error) && (
        <footer className="save-bar">
          {error ? (
            <span className="bad" role="alert">
              {error}
            </span>
          ) : (
            <span role="status">{dirty ? "Есть несохранённые изменения" : status}</span>
          )}
          {dirty && (
            <div className="buttons">
              <button onClick={() => (setSettings(stored), setNewKey(""), setError(null))}>Отменить</button>
              <button className="primary" onClick={save}>
                Сохранить
              </button>
            </div>
          )}
        </footer>
      )}
    </div>
  );
}
