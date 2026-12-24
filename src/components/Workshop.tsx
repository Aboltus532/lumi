import { BadgeCheck, Puzzle, RefreshCw, Search, TriangleAlert } from "lucide-react";
import { useEffect, useState } from "react";
import {
  Catalog,
  errorText,
  formatMB,
  InstallProgress,
  openLink,
  Plugin,
  pluginInstall,
  pluginLogs,
  pluginSaveSettings,
  pluginSetEnabled,
  pluginSettings,
  pluginUninstall,
} from "../lib/api";
import Dialog from "./Dialog";
import PluginFrame from "./PluginFrame";
import SchemaForm from "./SchemaForm";

/** What each permission means, and whether it is ticked from the start. */
const PERMISSIONS: Record<string, { label: string; risky?: boolean }> = {
  push_to_ui: { label: "Обновлять свои страницы" },
  set_variable: { label: "Хранить свои переменные" },
  fire_trigger: { label: "Сообщать о своих событиях" },
  speak: { label: "Говорить голосом Lumi", risky: true },
  send_chat_message: { label: "Отправлять запросы вашей модели (в облаке это тратит ваши деньги)", risky: true },
  read_ai_settings: { label: "Видеть, какая модель выбрана (без ключа)" },
  read_user_identity: { label: "Узнать, кто вы", risky: true },
};
const PHASES: Record<string, string> = { download: "Скачиваю", prepare: "Готовлю окружение" };
const STATUS = { running: "Работает", starting: "Запускается", stopped: "Выключен", error: "Не запустился" };

type Filter = "works" | "installed" | "all";

export default function Workshop({
  catalog,
  error,
  onRefresh,
  onOpenPage,
}: {
  catalog: Catalog | null;
  error: string | null;
  onRefresh: (force?: boolean) => Promise<unknown>;
  onOpenPage: (key: string) => void;
}) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("works");
  const [selected, setSelected] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  async function reload() {
    setLoading(true);
    await onRefresh(true);
    setLoading(false);
  }

  const all = catalog?.plugins ?? [];
  const q = query.trim().toLowerCase();
  const plugins = all.filter(
    (p) =>
      (filter === "all" || (filter === "installed" ? p.installed : p.compat !== "none" || p.installed)) &&
      `${p.name} ${p.description} ${p.author} ${p.id}`.toLowerCase().includes(q),
  );
  const current = all.find((p) => p.id === selected);

  return (
    <div className="page wide">
      <header className="page-head">
        <h1>Мастерская</h1>
        <label className="search">
          <Search size={16} />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Найти плагин" aria-label="Найти плагин" />
        </label>
        <div className="segments" role="group" aria-label="Показать">
          {(
            [
              ["works", "Подходят"],
              ["installed", "Установлены"],
              ["all", "Все"],
            ] as [Filter, string][]
          ).map(([id, label]) => (
            <button key={id} aria-pressed={filter === id} onClick={() => setFilter(id)}>
              {label}
            </button>
          ))}
        </div>
        <button className="icon-button" onClick={reload} disabled={loading} title="Обновить каталог" aria-label="Обновить каталог">
          <RefreshCw size={16} className={loading ? "spin" : ""} />
        </button>
      </header>
      <p className="muted lead">
        Открытый каталог плагинов Astra. Их пишут разные авторы, Lumi проверяет подпись каталога и целостность файлов.
        {catalog?.offline && " Сейчас показана сохранённая копия: каталог недоступен."}
      </p>
      {error && <div className="banner error">{error}</div>}
      {!catalog && !error && <p className="muted">Загружаю каталог…</p>}
      {catalog && plugins.length === 0 && (
        <p className="muted">{filter === "installed" && !q ? "Вы ещё ничего не установили. Загляните в «Подходят»." : "Ничего не нашлось."}</p>
      )}
      <div className="plugins">
        {plugins.map((p) => (
          <button key={p.id} className="plugin" onClick={() => setSelected(p.id)}>
            <PluginIcon plugin={p} />
            <div className="plugin-text">
              <strong>{p.name}</strong>
              <span className="muted small">{p.author}</span>
              <p>{p.description}</p>
              <Badges plugin={p} />
            </div>
          </button>
        ))}
      </div>
      {current && <Details key={current.id} plugin={current} onClose={() => setSelected(null)} onRefresh={onRefresh} onOpenPage={onOpenPage} />}
    </div>
  );
}

const PluginIcon = ({ plugin }: { plugin: Plugin }) => <div className="plugin-icon">{plugin.icon ? <img src={plugin.icon} alt="" /> : <Puzzle size={22} />}</div>;

function Badges({ plugin: p }: { plugin: Plugin }) {
  return (
    <div className="badges">
      {p.installed && <span className={`badge ${p.installed.status}`}>{STATUS[p.installed.status]}</span>}
      {p.revoked && <span className="badge error">Отозван</span>}
      {p.compat === "partial" && <span className="badge">Работает частично</span>}
      {p.compat === "none" && <span className="badge">Не для Lumi</span>}
      {p.reviewed && (
        <span className="badge" title="Авторы каталога просмотрели эту версию">
          <BadgeCheck size={13} /> Просмотрен
        </span>
      )}
    </div>
  );
}

function Details({ plugin: p, onClose, onRefresh, onOpenPage }: { plugin: Plugin; onClose: () => void; onRefresh: () => Promise<unknown>; onOpenPage: (key: string) => void }) {
  const [granted, setGranted] = useState(
    () => new Set(p.permissions.map((x) => x.id).filter((id) => (p.installed ? p.installed.granted.includes(id) : PERMISSIONS[id] && !PERMISSIONS[id].risky))),
  );
  const [progress, setProgress] = useState<InstallProgress | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [config, setConfig] = useState<{ schema: unknown; values: Record<string, unknown> } | null>(null);
  const [saved, setSaved] = useState(false);
  const [logs, setLogs] = useState<string[] | null>(null);
  const inst = p.installed;

  useEffect(() => {
    if (inst?.has_settings)
      pluginSettings(p.id)
        .then((c) => setConfig({ schema: c.schema, values: c.values ?? {} }))
        .catch((e) => setError(errorText(e)));
    else setConfig(null);
  }, [p.id, inst?.version, inst?.has_settings]);

  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(errorText(e));
    }
    await onRefresh();
    setBusy(false);
    setProgress(null);
  }

  const install = () => run(() => pluginInstall(p.id, [...granted], setProgress));
  const known = p.permissions.filter((x) => PERMISSIONS[x.id]);
  const unsupported = p.permissions.length - known.length;
  const outdated = inst && inst.version !== p.version;
  const blocked = p.compat === "none" || !!p.revoked;
  const page = inst?.pages.find((x) => x.slot === "page.custom");
  const embedded = inst?.pages.filter((x) => x.slot === "settings.custom") ?? [];

  return (
    <Dialog title={p.name} onClose={onClose}>
      <div className="detail-head">
        <PluginIcon plugin={p} />
        <div>
          <div>
            {p.author && `${p.author}, `}версия {inst?.version ?? p.version}
          </div>
          <div className="muted small">
            {p.size > 0 && `${formatMB(p.size)}, лицензия ${p.license || "не указана"}. `}
            {p.repository && (
              <button className="link" onClick={() => openLink(p.repository).catch((e) => setError(errorText(e)))}>
                Исходный код
              </button>
            )}
          </div>
          <Badges plugin={p} />
        </div>
      </div>
      <p>{p.description}</p>
      {p.missing.length > 0 && <p className="muted small">В Lumi не заработает: {p.missing.join(", ")}.</p>}
      {p.revoked && <div className="banner error">Каталог отозвал эту версию: {p.revoked}</div>}
      {inst?.error && <div className="banner error">{inst.error}</div>}

      {(!inst || outdated) && !blocked && (
        <>
          {known.length > 0 && (
            <fieldset disabled={busy}>
              <legend>Плагин просит разрешить</legend>
              {known.map((x) => (
                <label key={x.id} className="check">
                  <input
                    type="checkbox"
                    checked={granted.has(x.id)}
                    onChange={(e) => {
                      const next = new Set(granted);
                      if (e.target.checked) next.add(x.id);
                      else next.delete(x.id);
                      setGranted(next);
                    }}
                  />
                  <span>
                    {PERMISSIONS[x.id].label}
                    {x.reason && <small>Автор: {x.reason}</small>}
                  </span>
                </label>
              ))}
            </fieldset>
          )}
          {unsupported > 0 && <p className="muted small">Ещё {unsupported} разрешений относятся к функциям, которых в Lumi нет.</p>}
          <div className="banner warn">
            <TriangleAlert size={18} />
            <span>Плагин — это обычная программа с доступом к вашим файлам и сети. Галочки выше ограничивают только то, что он может делать через Lumi. Ставьте его, если доверяете автору.</span>
          </div>
        </>
      )}

      {progress && (
        <div className="progress" role="status">
          <div className="bar" style={{ width: `${progress.phase === "download" && progress.total ? (progress.done / progress.total) * 100 : 100}%` }} />
          <span>
            {PHASES[progress.phase] ?? progress.phase}
            {progress.phase === "download" && ` ${formatMB(progress.done)} из ${formatMB(progress.total)}`}
          </span>
        </div>
      )}
      {error && (
        <div className="banner error" role="alert">
          {error}
        </div>
      )}

      <div className="buttons">
        {(!inst || outdated) && !blocked && (
          <button className="primary" onClick={install} disabled={busy}>
            {inst ? `Обновить до ${p.version}` : "Установить"}
          </button>
        )}
        {inst && page && (
          <button className="primary" onClick={() => onOpenPage(`page:${p.id}:${page.id}`)}>
            Открыть
          </button>
        )}
        {inst && (
          <button onClick={() => run(() => pluginSetEnabled(p.id, !inst.enabled))} disabled={busy}>
            {inst.enabled ? "Выключить" : "Включить"}
          </button>
        )}
        {inst &&
          (confirming ? (
            <button className="danger" onClick={() => run(() => pluginUninstall(p.id)).then(() => setConfirming(false))} disabled={busy}>
              Удалить вместе с данными
            </button>
          ) : (
            <button onClick={() => setConfirming(true)} disabled={busy}>
              Удалить
            </button>
          ))}
      </div>

      {inst && inst.tools.length > 0 && (
        <section>
          <h3>Что умеет в чате</h3>
          <ul className="tool-list">
            {inst.tools.map((t) => (
              <li key={t.name}>
                <strong>{t.name}</strong> {t.description}
              </li>
            ))}
          </ul>
        </section>
      )}
      {config && (
        <section>
          <h3>Настройки</h3>
          <SchemaForm schema={config.schema} values={config.values} onChange={(values) => (setConfig({ ...config, values }), setSaved(false))} />
          <div className="buttons">
            <button onClick={() => run(() => pluginSaveSettings(p.id, config.values).then(() => setSaved(true)))} disabled={busy}>
              Сохранить настройки
            </button>
            {saved && <span className="good">Сохранено</span>}
          </div>
        </section>
      )}
      {embedded.map((x) => (
        <section key={x.id}>
          <h3>{x.label}</h3>
          <PluginFrame plugin={p.id} page={x} />
        </section>
      ))}
      {inst && (
        <details onToggle={(e) => e.currentTarget.open && pluginLogs(p.id).then(setLogs).catch((err) => setError(errorText(err)))}>
          <summary>Журнал плагина</summary>
          <pre>{logs?.length ? logs.join("\n") : "Пока пусто"}</pre>
        </details>
      )}
    </Dialog>
  );
}
