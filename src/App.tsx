import { ArrowUpCircle, Blocks, Gamepad2, LucideIcon, MessageCircle, Puzzle, SlidersHorizontal, UserRound } from "lucide-react";
import { lazy, Suspense, useEffect, useState } from "react";
import Games from "./components/Games";
import Home from "./components/Home";
import Lamp from "./components/Lamp";
import PluginFrame from "./components/PluginFrame";
import SettingsPanel from "./components/SettingsPanel";
import Sky from "./components/Sky";
import Workshop from "./components/Workshop";
import { Catalog, errorText, getSettings, pluginsBrowse } from "./lib/api";
import { LITE } from "./lib/edition";
import { checkUpdates, useUpdates } from "./lib/updates";
import { useEvent } from "./lib/useEvent";

const Characters = LITE ? () => null : lazy(() => import("./components/Characters"));

const ALL_VIEWS: [string, string, LucideIcon][] = [
  ["chat", "Чат", MessageCircle],
  ["characters", "Персонажи", UserRound],
  ["games", "Игры", Gamepad2],
  ["workshop", "Мастерская", Blocks],
  ["settings", "Настройки", SlidersHorizontal],
];
const VIEWS = ALL_VIEWS.filter(([id]) => !LITE || id !== "characters");

export default function App() {
  const [view, setView] = useState("chat");
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  const [catalogError, setCatalogError] = useState<string | null>(null);

  const refresh = (force = false) =>
    pluginsBrowse(force)
      .then((c) => (setCatalog(c), setCatalogError(null)))
      .catch((e) => setCatalogError(errorText(e)));
  useEffect(() => void refresh(), []);
  const updates = useUpdates();
  useEffect(() => {
    getSettings()
      .then((s) => (s.check_updates ? checkUpdates(true) : undefined))
      .catch(() => {});
  }, []);
  useEvent("plugins-changed", () => refresh());

  const pages = (catalog?.plugins ?? []).flatMap((plugin) =>
    (plugin.installed?.pages ?? []).filter((p) => p.slot === "page.custom").map((page) => ({ key: `page:${plugin.id}:${page.id}`, plugin, page })),
  );
  const open = pages.find((p) => p.key === view);
  // The page's plugin was switched off or removed while its page was open.
  const shown = view.startsWith("page:") && !open ? "workshop" : view;

  const item = (id: string, label: string, icon: React.ReactNode) => (
    <button key={id} className={shown === id || (id === "settings" && shown === "about") ? "nav-item active" : "nav-item"} aria-current={shown === id ? "page" : undefined} title={label} onClick={() => setView(id)}>
      {icon}
      <span>{label}</span>
    </button>
  );

  return (
    <div className="app">
      <Sky />
      <aside className="sidebar">
        <div className="brand">
          <Lamp size={30} />
        </div>
        <nav>{VIEWS.map(([id, label, Icon]) => item(id, label, <Icon size={21} />))}</nav>
        {pages.length > 0 && (
          <nav className="plugin-pages" aria-label="Страницы плагинов">
            {pages.map((p) => item(p.key, p.page.label || p.plugin.name, p.plugin.icon ? <img src={p.plugin.icon} alt="" /> : <Puzzle size={21} />))}
          </nav>
        )}
        {updates.info && (
          <button className="nav-item update-ready" title={`Вышла версия ${updates.info.version}`} onClick={() => setView("about")}>
            <ArrowUpCircle size={21} />
            <span>Обновить</span>
          </button>
        )}
      </aside>
      {/* Home stays mounted so a reply keeps streaming while another section is open. */}
      <main className={shown === "chat" ? "view" : "view hidden"}>
        <Home visible={shown === "chat"} onCharacters={() => setView("characters")} />
      </main>
      {shown !== "chat" && (
        <main className="view" key={shown}>
          {shown === "characters" && (
            <Suspense>
              <Characters />
            </Suspense>
          )}
          {shown === "games" && <Games />}
          {shown === "workshop" && <Workshop catalog={catalog} error={catalogError} onRefresh={refresh} onOpenPage={setView} />}
          {(shown === "settings" || shown === "about") && <SettingsPanel first={shown === "about" ? "about" : "model"} />}
          {open && <PluginFrame plugin={open.plugin.id} page={open.page} fill />}
        </main>
      )}
    </div>
  );
}
