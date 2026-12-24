import { useEffect, useState } from "react";
import { errorText, JournalEntry, McpServerConfig, McpStatus, mcpStatus, Settings, toolJournal } from "../lib/api";
import { useEvent } from "../lib/useEvent";
import { toolTitle } from "./ToolCard";

const EXAMPLE = `{
  "mcpServers": {
    "files": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-filesystem", "C:\\\\Users\\\\me\\\\Documents"]
    }
  }
}`;
const STATUS = { running: "работает", starting: "запускается", disabled: "выключен", error: "ошибка" };
const RESULT: Record<string, string> = { done: "готово", failed: "ошибка", denied: "отклонено" };

/** Accepts the usual `{"mcpServers": {...}}` file or just its inner object. */
export function parseServers(text: string): Record<string, McpServerConfig> {
  if (!text.trim()) return {};
  const json = JSON.parse(text);
  const servers = json?.mcpServers ?? json;
  if (!servers || typeof servers !== "object" || Array.isArray(servers)) throw new Error("Нужен объект mcpServers");
  return Object.fromEntries(
    Object.entries(servers as Record<string, Partial<McpServerConfig> & { url?: string }>).map(([name, s]) => {
      if (typeof s?.command !== "string") throw new Error(s?.url ? `«${name}»: пока работают только локальные серверы с полем command` : `«${name}»: не указано поле command`);
      const env = Object.fromEntries(Object.entries(s.env ?? {}).map(([k, v]) => [k, String(v)]));
      return [name, { command: s.command, args: (s.args ?? []).map(String), env, disabled: s.disabled === true }];
    }),
  );
}

const format = (servers: Settings["mcp_servers"]) => (Object.keys(servers).length ? JSON.stringify({ mcpServers: servers }, null, 2) : "");

export default function ToolsSection({ settings, onChange }: { settings: Settings; onChange: (patch: Partial<Settings>) => void }) {
  const [text, setText] = useState(() => format(settings.mcp_servers));
  const [problem, setProblem] = useState<string | null>(null);
  const [servers, setServers] = useState<McpStatus[]>([]);
  const [journal, setJournal] = useState<JournalEntry[]>([]);

  const refresh = () => void mcpStatus().then(setServers).catch((e) => setProblem(errorText(e)));
  useEffect(() => {
    refresh();
    toolJournal().then(setJournal).catch(() => {});
  }, []);
  useEvent("mcp-changed", refresh);

  function edit(value: string) {
    setText(value);
    try {
      onChange({ mcp_servers: parseServers(value) });
      setProblem(null);
    } catch (e) {
      setProblem(e instanceof SyntaxError ? "Это пока не похоже на JSON: проверьте скобки и кавычки." : errorText(e));
    }
  }

  return (
    <>
      <label className="check">
        <input type="checkbox" checked={settings.tools_enabled} onChange={(e) => onChange({ tools_enabled: e.target.checked })} />
        <span>
          Разрешить модели пользоваться инструментами
          <small>Всё, что что-то открывает, запускает или ищет в файлах, сначала спросит вас. Модель должна поддерживать инструменты.</small>
        </span>
      </label>
      <div className="field">
        <label htmlFor="mcp">Серверы MCP</label>
        <textarea id="mcp" className="code" rows={10} spellCheck={false} value={text} placeholder={EXAMPLE} onChange={(e) => edit(e.target.value)} />
        {problem ? <small className="bad">{problem}</small> : <small>Тот же формат, что в других программах. Сервер — обычная программа с вашими правами, добавляйте только знакомые.</small>}
      </div>
      {servers.length > 0 && (
        <div className="components">
          {servers.map((s) => (
            <div key={s.name} className="component">
              <div>
                {s.name}
                <small className={s.error ? "bad" : undefined}>{s.error ?? (s.tools.map((t) => t.name).join(", ") || "Нет инструментов")}</small>
              </div>
              <span className={s.status === "running" ? "good" : s.status === "error" ? "bad" : "muted"}>{STATUS[s.status]}</span>
            </div>
          ))}
        </div>
      )}
      <details>
        <summary>Журнал вызовов</summary>
        {journal.length === 0 ? (
          <p className="muted">Инструменты ещё не вызывались.</p>
        ) : (
          <ul className="journal">
            {journal.map((j, i) => (
              <li key={i}>
                <time>{j.time}</time>
                <span>
                  {toolTitle(j.tool)} <small>{JSON.stringify(j.arguments)}</small>
                </span>
                <span className={j.status === "done" ? "good" : "muted"}>{RESULT[j.status] ?? j.status}</span>
              </li>
            ))}
          </ul>
        )}
      </details>
    </>
  );
}
