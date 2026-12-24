import { useEffect, useState } from "react";
import { ComponentStatus, errorText, EVENT_SPEECH_ERROR, VoiceInfo, voiceComponents, voiceListVoices, VoiceSettings, voiceStopSpeaking, voiceTest, voiceVolume } from "../lib/api";
import { useEvent } from "../lib/useEvent";
import CloudVoiceField from "./CloudVoiceField";
import Downloads from "./Downloads";

const LANGUAGES: [string, string][] = [
  ["auto", "Определять автоматически"],
  ["ru", "Русский"],
  ["uk", "Українська"],
  ["en", "English"],
];

/** Windows language ids (hex LCID) for the voice list. */
const LCID: Record<string, string> = { "419": "русский", "409": "английский (США)", "809": "английский (Великобритания)", "422": "украинский", c0a: "испанский", "407": "немецкий" };
const languageName = (lcid: string) => LCID[lcid.toLowerCase().split(";")[0]] ?? lcid;
const isNeural = (v: VoiceInfo) => v.name.startsWith("neural:");

export default function VoiceSection({ voice, onChange }: { voice: VoiceSettings; onChange: (patch: Partial<VoiceSettings>) => void }) {
  const [items, setItems] = useState<ComponentStatus[]>([]);
  const [voices, setVoices] = useState<VoiceInfo[]>([]);
  const [error, setError] = useState<string | null>(null);

  const refresh = () => {
    voiceComponents().then(setItems).catch((e) => setError(errorText(e)));
    voiceListVoices().then(setVoices).catch((e) => setError(errorText(e)));
  };
  useEffect(refresh, []);
  // The slider works on speech that is already playing; leaving without saving brings the old volume back.
  useEffect(() => void voiceVolume(voice.volume).catch(() => {}), [voice.volume]);
  useEffect(() => () => void voiceVolume(null).catch(() => {}), []);
  useEvent<string>(EVENT_SPEECH_ERROR, setError);

  const has = (id: string) => items.some((c) => c.id === id && c.installed);
  const sttReady = has("whisper-cli") && has(voice.stt_model);
  const tts = items.filter((c) => c.id.startsWith("tts-"));
  const voiceWithoutEngine = !has("tts-engine") && tts.some((c) => c.id !== "tts-engine" && c.installed);
  const group = (list: VoiceInfo[]) =>
    list.map((v) => (
      <option key={v.name} value={v.name}>
        {v.title}, {languageName(v.language)}
      </option>
    ));

  return (
    <>
      <h2>Как Lumi говорит</h2>
      <label className="check">
        <input type="checkbox" checked={voice.speak_replies} onChange={(e) => onChange({ speak_replies: e.target.checked })} />
        <span>Озвучивать ответы</span>
      </label>
      <div className="field">
        <label htmlFor="volume">Громкость голоса: {Math.round(voice.volume * 100)}%</label>
        <input id="volume" type="range" min={0} max={1} step={0.05} value={voice.volume} onChange={(e) => onChange({ volume: Number(e.target.value) })} />
      </div>
      {error && (
        <div className="banner error" role="alert">
          {error}
        </div>
      )}
      <CloudVoiceField cloud={voice.cloud} onChange={(cloud) => onChange({ cloud })} onError={setError} />
      <div className="field">
        <label htmlFor="tts_voice">{voice.cloud.model ? "Запасной голос на этом компьютере" : "Голос на этом компьютере"}</label>
        <div className="row">
          <select id="tts_voice" value={voice.tts_voice} onChange={(e) => onChange({ tts_voice: e.target.value })}>
            <option value="">Как в Windows</option>
            {voices.some(isNeural) && <optgroup label="Нейронные">{group(voices.filter(isNeural))}</optgroup>}
            <optgroup label="Windows">{group(voices.filter((v) => !isNeural(v)))}</optgroup>
          </select>
          <button onClick={() => voiceTest("Привет! Я Люми. Так звучит мой голос.", voice.tts_voice).catch((e) => setError(errorText(e)))}>Послушать</button>
          <button onClick={() => voiceStopSpeaking()}>Остановить</button>
        </div>
      </div>
      <div className="field">
        <span className="label">Нейронные голоса</span>
        <Downloads items={tts} onChanged={refresh} />
        <small className={voiceWithoutEngine ? "lit" : undefined}>Звучат естественнее голосов Windows и работают без интернета. Нужны движок и хотя бы один голос.</small>
      </div>

      <h2>Как Lumi слушает</h2>
      <div className="field">
        <span className="label">Распознавание речи</span>
        <Downloads items={items.filter((c) => c.id === "whisper-cli" || c.id.startsWith("stt-"))} onChanged={refresh} />
        {!sttReady && items.length > 0 && <small className="lit">Для голосового ввода скачайте whisper.cpp и выбранную ниже модель.</small>}
      </div>
      <div className="field">
        <label htmlFor="stt_model">Модель распознавания</label>
        <select id="stt_model" value={voice.stt_model} onChange={(e) => onChange({ stt_model: e.target.value })}>
          <option value="stt-base">base: быстрая</option>
          <option value="stt-small">small: точнее для русского</option>
        </select>
      </div>
      <div className="field">
        <label htmlFor="language">Язык речи</label>
        <select id="language" value={voice.language} onChange={(e) => onChange({ language: e.target.value })}>
          {LANGUAGES.map(([code, name]) => (
            <option key={code} value={code}>
              {name}
            </option>
          ))}
        </select>
      </div>
      <div className="field">
        <label htmlFor="ptt">Клавиша «нажми и говори»</label>
        <input id="ptt" value={voice.push_to_talk} placeholder="Ctrl+Shift+Space или F9" onChange={(e) => onChange({ push_to_talk: e.target.value })} />
        <small>Удерживайте, пока говорите. Пустое поле выключает клавишу.</small>
      </div>
    </>
  );
}
