import { Play, Search } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { errorText, Game, SteamLibrary, steamCover, steamLaunch, steamLibrary, steamRunning } from "../lib/api";

const covers = new Map<number, Promise<string | null>>();
function loadCover(id: number) {
  let cover = covers.get(id);
  if (!cover) {
    cover = steamCover(id)
      .then((b) => (b.byteLength ? URL.createObjectURL(new Blob([b])) : null))
      .catch(() => null);
    covers.set(id, cover);
  }
  return cover;
}

/** Artwork is read from disk only once the tile scrolls into view. */
function Cover({ game }: { game: Game }) {
  const ref = useRef<HTMLDivElement>(null);
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    const watcher = new IntersectionObserver(
      ([e]) => {
        if (!e.isIntersecting) return;
        watcher.disconnect();
        loadCover(game.id).then((url) => alive && setSrc(url));
      },
      { rootMargin: "300px" },
    );
    if (ref.current) watcher.observe(ref.current);
    return () => {
      alive = false;
      watcher.disconnect();
    };
  }, [game.id]);
  return (
    <div className="cover" ref={ref}>
      {src ? <img src={src} alt="" /> : <span>{game.name}</span>}
    </div>
  );
}

const hours = (m: number) => (m === 0 ? "не запускалась" : m < 60 ? `${m} мин` : `${Math.round(m / 60).toLocaleString("ru")} ч`);
type Sort = "recent" | "time" | "name";
const SORTS: Record<Sort, (a: Game, b: Game) => number> = {
  recent: (a, b) => b.last_played - a.last_played,
  time: (a, b) => b.playtime_minutes - a.playtime_minutes,
  name: (a, b) => a.name.localeCompare(b.name, "ru"),
};

export default function Games() {
  const [library, setLibrary] = useState<SteamLibrary | null>(null);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<Sort>("recent");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    steamLibrary().then(setLibrary).catch((e) => setError(errorText(e)));
    const timer = setInterval(() => {
      steamRunning()
        .then((running) => setLibrary((l) => l && (l.running === running ? l : { ...l, running })))
        .catch(() => {});
    }, 5000);
    return () => clearInterval(timer);
  }, []);

  if (!library) return <div className="page">{error ? <div className="banner error">{error}</div> : <p className="muted">Читаю библиотеку…</p>}</div>;
  if (!library.installed)
    return (
      <div className="page">
        <h1>Игры</h1>
        <p className="muted">Steam на этом компьютере не найден. Установите его, и ваши игры появятся здесь.</p>
      </div>
    );

  const q = query.trim().toLowerCase();
  const games = library.games.filter((g) => g.name.toLowerCase().includes(q)).sort(SORTS[sort]);
  return (
    <div className="page wide">
      <header className="page-head">
        <h1>Игры</h1>
        <span className="muted">{library.games.length} установлено</span>
        <label className="search">
          <Search size={16} />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Найти игру" aria-label="Найти игру" />
        </label>
        <select value={sort} onChange={(e) => setSort(e.target.value as Sort)} aria-label="Порядок">
          <option value="recent">Недавние</option>
          <option value="time">По времени в игре</option>
          <option value="name">По названию</option>
        </select>
      </header>
      {error && <div className="banner error">{error}</div>}
      {games.length === 0 && <p className="muted">Ничего не нашлось.</p>}
      <div className="games">
        {games.map((g) => (
          <button key={g.id} className={g.id === library.running ? "game running" : "game"} title={`Запустить ${g.name}`} onClick={() => steamLaunch(g.id).catch((e) => setError(errorText(e)))}>
            <Cover game={g} />
            <span className="play">
              <Play size={20} fill="currentColor" />
            </span>
            <strong>{g.name}</strong>
            <span className="muted small">{g.id === library.running ? "сейчас запущена" : hours(g.playtime_minutes)}</span>
          </button>
        ))}
      </div>
    </div>
  );
}
