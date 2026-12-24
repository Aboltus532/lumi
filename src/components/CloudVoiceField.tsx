import { useEffect, useState } from "react";
import { CloudModel, cloudVoices, cloudVoiceTest, CloudVoice, errorText, openLink, setSpeechKey, speechKeySource, voiceStopSpeaking } from "../lib/api";

const SAMPLE = "Ого, ты всё-таки открыл этот замок! Я уж думала, мы тут до утра просидим.";
/** A typical reply, for turning a price into something imaginable. */
const REPLY = 200;

const price = (m: CloudModel) =>
  m.price === 0 ? "Бесплатно, но число запросов ограничено." : `Примерно $${m.price} за 1000 символов: на $1 около ${Math.round(1000 / m.price / REPLY / 5) * 5} ответов.`;

interface Props {
  cloud: CloudVoice;
  onChange: (cloud: CloudVoice) => void;
  onError: (message: string | null) => void;
}

/** Paid voices from OpenRouter. The key is stored at once, the choice with the other settings. */
export default function CloudVoiceField({ cloud, onChange, onError }: Props) {
  const [models, setModels] = useState<CloudModel[]>([]);
  const [source, setSource] = useState<"own" | "chat" | null>(null);
  const [key, setKey] = useState("");

  const refreshKey = () => speechKeySource().then(setSource).catch((e) => onError(errorText(e)));
  useEffect(() => {
    cloudVoices().then(setModels).catch((e) => onError(errorText(e)));
    refreshKey();
  }, []);

  const model = models.find((m) => m.id === cloud.model);
  const listed = model?.voices.some(([id]) => id === cloud.voice) ?? false;
  const run = (action: Promise<void>) => {
    onError(null);
    return action.catch((e) => onError(errorText(e)));
  };
  const pick = (id: string) => onChange({ ...cloud, model: id, voice: models.find((m) => m.id === id)?.voices[0]?.[0] ?? "" });
  const saveKey = (value: string) => run(setSpeechKey(value).then(() => setKey(""))).then(refreshKey);

  return (
    <>
      <div className="field">
        <label htmlFor="cloud_model">Облачный голос</label>
        <select id="cloud_model" value={cloud.model} onChange={(e) => pick(e.target.value)}>
          <option value="">Выключен, говорит голос с этого компьютера</option>
          {models.map((m) => (
            <option key={m.id} value={m.id}>
              {m.title}
            </option>
          ))}
        </select>
        {model ? <small>{price(model)} Цены на декабрь 2026, точные показывает OpenRouter.</small> : <small>Платные голоса OpenRouter, живее локальных. Нужны интернет и ключ.</small>}
      </div>
      {model && (
        <div className="subform">
          {model.voices.length > 0 && (
            <div className="field">
              <label htmlFor="cloud_voice">Кто говорит</label>
              <select id="cloud_voice" value={listed ? cloud.voice : ""} onChange={(e) => onChange({ ...cloud, voice: e.target.value })}>
                {model.voices.map(([id, title]) => (
                  <option key={id} value={id}>
                    {title}
                  </option>
                ))}
                {model.custom && <option value="">Другой, по ID</option>}
              </select>
            </div>
          )}
          {model.custom && !listed && (
            <div className="field">
              <label htmlFor="cloud_custom">ID голоса</label>
              <input id="cloud_custom" value={cloud.voice} onChange={(e) => onChange({ ...cloud, voice: e.target.value.trim() })} />
              <small>
                {model.id.startsWith("fish-audio/") ? "Откройте голос на fish.audio и скопируйте ID из адреса страницы." : "ID голоса с сайта elevenlabs.io. Голоса из личного аккаунта OpenRouter может не принять."}
              </small>
            </div>
          )}
          <div className="field">
            <label htmlFor="speech_key">Ключ OpenRouter</label>
            <div className="row">
              <input
                id="speech_key"
                type="password"
                autoComplete="off"
                value={key}
                placeholder={source === "own" ? "Сохранён, введите новый для замены" : source === "chat" ? "Используется ключ из вкладки «Модель»" : "sk-or-…"}
                onChange={(e) => setKey(e.target.value)}
              />
              {key.trim() && <button onClick={() => saveKey(key)}>Сохранить ключ</button>}
              {!key.trim() && source === "own" && <button onClick={() => saveKey("")}>Удалить</button>}
            </div>
            <small className={source ? undefined : "lit"}>
              {source ? "Хранится в диспетчере учётных данных Windows." : "Без ключа облачный голос не заговорит."}{" "}
              <button className="link" onClick={() => openLink("https://openrouter.ai/keys").catch(() => {})}>
                Создать ключ
              </button>
            </small>
          </div>
          <label className="check">
            <input type="checkbox" checked={cloud.mood} onChange={(e) => onChange({ ...cloud, mood: e.target.checked })} />
            <span>
              Передавать голосу настроение
              <small>Радость, грусть или удивление персонажа будут слышны. MAI-Voice этого не умеет. Выключите, если голос читает метки вслух.</small>
            </span>
          </label>
          <div className="row">
            <button onClick={() => run(cloudVoiceTest(SAMPLE, cloud))} disabled={!source || !cloud.voice}>
              Послушать облачный голос
            </button>
            <button onClick={() => voiceStopSpeaking()}>Остановить</button>
          </div>
          <small className="muted">Текст ответов уходит в OpenRouter и компании, которой принадлежит голос. Если облако недоступно, ответ договорит голос с этого компьютера.</small>
        </div>
      )}
    </>
  );
}
