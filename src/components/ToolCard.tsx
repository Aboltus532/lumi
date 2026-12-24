import { Ban, Check, ChevronRight, LoaderCircle, TriangleAlert, Wrench } from "lucide-react";
import { Decision, ToolStatus } from "../lib/api";

export interface ToolCall {
  id: number;
  name: string;
  source: string;
  args: unknown;
  status: ToolStatus;
  result: string;
}

const TITLES: Record<string, string> = {
  get_time: "Посмотреть время",
  get_weather: "Узнать погоду",
  set_timer: "Поставить таймер",
  open_url: "Открыть сайт",
  find_files: "Найти файлы",
  open_path: "Открыть файл или папку",
  steam_games: "Посмотреть игры в Steam",
  steam_launch: "Запустить игру",
};
export const toolTitle = (name: string) => TITLES[name] ?? name.split("__").pop() ?? name;

const STATUS: Record<ToolStatus, string> = {
  waiting: "ждёт разрешения",
  running: "выполняется",
  done: "готово",
  failed: "не получилось",
  denied: "отклонено",
  stopped: "остановлено",
};

function Icon({ status }: { status: ToolStatus }) {
  if (status === "running") return <LoaderCircle size={16} className="spin" />;
  if (status === "done") return <Check size={16} className="good" />;
  if (status === "failed") return <TriangleAlert size={16} className="bad" />;
  if (status === "waiting") return <Wrench size={16} className="lit" />;
  return <Ban size={16} />;
}

function Arguments({ value }: { value: unknown }) {
  const entries = value && typeof value === "object" ? Object.entries(value) : [];
  if (entries.length === 0) return null;
  return (
    <dl className="tool-args">
      {entries.map(([k, v]) => (
        <div key={k}>
          <dt>{k}</dt>
          <dd>{typeof v === "string" ? v : JSON.stringify(v)}</dd>
        </div>
      ))}
    </dl>
  );
}

export default function ToolCard({ call, onDecide }: { call: ToolCall; onDecide: (d: Decision) => void }) {
  const head = (
    <>
      <Icon status={call.status} />
      <span className="tool-title">{toolTitle(call.name)}</span>
      <span className="muted small">
        {call.source === "Lumi" ? "" : `${call.source}, `}
        {STATUS[call.status]}
      </span>
    </>
  );
  if (call.status === "waiting") {
    return (
      <div className="tool waiting" role="group" aria-label={`Разрешить: ${toolTitle(call.name)}`}>
        <div className="tool-head">{head}</div>
        <Arguments value={call.args} />
        <div className="buttons">
          <button className="primary" onClick={() => onDecide("allow")}>
            Разрешить
          </button>
          <button onClick={() => onDecide("always")} title="Не спрашивать об этом инструменте, пока Lumi не закрыта">
            Разрешать до закрытия
          </button>
          <button onClick={() => onDecide("deny")}>Отклонить</button>
        </div>
      </div>
    );
  }
  return (
    <details className="tool">
      <summary className="tool-head">
        {head}
        <ChevronRight size={14} className="chevron" />
      </summary>
      <Arguments value={call.args} />
      {call.result && <pre>{call.result}</pre>}
    </details>
  );
}
