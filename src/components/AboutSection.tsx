import { RefreshCw } from "lucide-react";
import { getVersion } from "@tauri-apps/api/app";
import { useEffect, useState } from "react";
import { openLink } from "../lib/api";
import { LITE, NAME } from "../lib/edition";
import { checkUpdates, installUpdate, useUpdates } from "../lib/updates";

export default function AboutSection({ auto, onAuto }: { auto: boolean; onAuto: (on: boolean) => void }) {
  const [version, setVersion] = useState("");
  const { phase, info, percent, error } = useUpdates();
  useEffect(() => void getVersion().then(setVersion).catch(() => {}), []);

  return (
    <>
      <div className="field">
        <span className="label">{NAME} {version}</span>
        {info && (phase === "available" || phase === "installing") ? (
          <div className="update">
            <strong>Вышла версия {info.version}</strong>
            {info.notes && <p>{info.notes}</p>}
            <button className="primary fit" onClick={installUpdate} disabled={phase === "installing"}>
              {phase === "installing" ? (percent < 100 ? `Скачиваю, ${percent}%` : "Устанавливаю…") : "Обновить"}
            </button>
            <small>Lumi закроется, обновится и откроется снова. {LITE ? "Настройки и голоса останутся." : "Настройки, голоса и персонажи останутся."}</small>
          </div>
        ) : (
          <>
            <button className="fit" onClick={() => checkUpdates()} disabled={phase === "checking"}>
              <RefreshCw size={16} /> {phase === "checking" ? "Проверяю…" : "Проверить обновления"}
            </button>
            {phase === "latest" && <small role="status">У вас последняя версия.</small>}
          </>
        )}
      </div>
      <label className="check">
        <input type="checkbox" checked={auto} onChange={(e) => onAuto(e.target.checked)} />
        <span>
          Проверять обновления при запуске
          <small>Lumi спросит у GitHub номер последней версии. Без вашего согласия ничего не установится.</small>
        </span>
      </label>
      <p className="muted">
        Исходный код и все версии:{" "}
        <button className="link" onClick={() => openLink("https://github.com/Aboltus532/lumi").catch(() => {})}>
          github.com/Aboltus532/lumi
        </button>
      </p>
      {error && (
        <div className="banner error" role="alert">
          {error}
        </div>
      )}
    </>
  );
}
