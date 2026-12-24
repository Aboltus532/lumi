import { ArrowUp, Mic, Square, SquarePen } from "lucide-react";
import { memo, useEffect, useRef, useState } from "react";
import Markdown from "react-markdown";
import {
  chat,
  Decision,
  errorText,
  EVENT_SPEECH_ERROR,
  EVENT_VOICE_STATE,
  EVENT_VOICE_TRANSCRIPT,
  Message,
  openLink,
  stopChat,
  StreamEvent,
  toolDecide,
  VoicePhase,
  VoiceStateEvent,
  voiceToggle,
} from "../lib/api";
import { useEvent } from "../lib/useEvent";
import ToolCard, { ToolCall } from "./ToolCard";

type Part = { type: "text"; text: string } | ({ type: "tool" } & ToolCall);
type Entry = { role: "user"; content: string } | { role: "assistant"; parts: Part[] };

function greeting() {
  const h = new Date().getHours();
  return h < 5 ? "Не спится?" : h < 12 ? "Доброе утро" : h < 18 ? "Добрый день" : "Добрый вечер";
}

const STORAGE_KEY = "lumi.conversation";
const SUGGESTIONS = ["Какая погода в Токио?", "Во что я давно не играл?", "Поставь таймер на 10 минут"];

function loadConversation(): Entry[] {
  try {
    const saved = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "[]");
    if (!Array.isArray(saved)) return [];
    return saved.map((m) => {
      // Conversations saved by 0.2 kept a reply as one string.
      if (m.role === "user") return m;
      const parts: Part[] = m.parts ?? [{ type: "text", text: m.content ?? "" }];
      return { role: "assistant", parts: settle(parts) };
    });
  } catch {
    return [];
  }
}

/** Calls that will never finish: the reply was stopped or the app was closed. */
const settle = (parts: Part[]): Part[] =>
  parts.map((p) => (p.type === "tool" && (p.status === "waiting" || p.status === "running") ? { ...p, status: "stopped" } : p));

const textOf = (parts: Part[]) =>
  parts
    .flatMap((p) => (p.type === "text" ? [p.text] : []))
    .join("\n\n")
    .trim();

function toMessages(entries: Entry[]): Message[] {
  return entries
    .map((e): Message => ({ role: e.role, content: e.role === "user" ? e.content : textOf(e.parts) }))
    .filter((m) => m.content);
}

function addEvent(parts: Part[], e: StreamEvent): Part[] {
  const last = parts[parts.length - 1];
  switch (e.type) {
    case "delta":
      return last?.type === "text" ? [...parts.slice(0, -1), { type: "text", text: last.text + e.text }] : [...parts, { type: "text", text: e.text }];
    case "mood":
      return parts;
    case "tool_start":
      return [
        ...parts,
        { type: "tool", id: e.id, name: e.name, source: e.source, args: e.arguments, status: e.needs_confirmation ? "waiting" : "running", result: "" },
      ];
    case "tool_end":
      return parts.map((p) => (p.type === "tool" && p.id === e.id ? { ...p, status: e.status, result: e.result } : p));
    default:
      return settle(parts);
  }
}

const Reply = memo(({ text }: { text: string }) => (
  <div className="markdown">
    <Markdown
      components={{
        // Links open in the system browser, pictures from the network are never loaded.
        a: ({ href, children }) => (
          <a href={href} title={href} onClick={(e) => (e.preventDefault(), href && openLink(href).catch(() => {}))}>
            {children}
          </a>
        ),
        img: ({ alt }) => <em>[картинка{alt ? `: ${alt}` : ""}]</em>,
      }}
    >
      {text}
    </Markdown>
  </div>
));

export default function Chat() {
  const [entries, setEntries] = useState<Entry[]>(loadConversation);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [phase, setPhase] = useState<VoicePhase>("idle");
  const listRef = useRef<HTMLDivElement>(null);
  const boxRef = useRef<HTMLTextAreaElement>(null);
  const following = useRef(true);

  useEffect(() => {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(entries));
    // Follow new text only while the reader is at the end.
    if (following.current) listRef.current?.scrollTo({ top: listRef.current.scrollHeight });
  }, [entries]);

  useEffect(() => {
    const box = boxRef.current;
    if (!box) return;
    box.style.height = "auto";
    box.style.height = `${Math.min(box.scrollHeight, 200)}px`;
  }, [input]);

  const patchReply = (change: (parts: Part[]) => Part[]) =>
    setEntries((prev) => {
      const last = prev[prev.length - 1];
      return last?.role === "assistant" ? [...prev.slice(0, -1), { ...last, parts: change(last.parts) }] : prev;
    });

  function finish() {
    setBusy(false);
    patchReply(settle);
    setEntries((prev) => {
      const last = prev[prev.length - 1];
      return last?.role === "assistant" && last.parts.length === 0 ? prev.slice(0, -1) : prev;
    });
  }

  async function send(spoken?: string) {
    const text = (spoken ?? input).trim();
    if (!text) return;
    if (busy) {
      // Lumi is still answering: keep the spoken phrase in the box instead of losing it.
      if (spoken) setInput((prev) => (prev ? `${prev} ${text}` : text));
      return;
    }
    const history: Entry[] = [...entries, { role: "user", content: text }];
    following.current = true;
    setEntries([...history, { role: "assistant", parts: [] }]);
    if (!spoken) setInput("");
    setError(null);
    setNotice(null);
    setBusy(true);
    try {
      await chat(toMessages(history), (event) => {
        if (event.type === "done" || event.type === "error") {
          if (event.type === "error") setError(event.message);
          finish();
        } else patchReply((parts) => addEvent(parts, event));
      });
    } catch (e) {
      setError(errorText(e));
      finish();
    }
  }

  useEvent<VoiceStateEvent>(EVENT_VOICE_STATE, (e) => {
    setPhase(e.phase);
    if (e.error) setError(e.error);
  });
  useEvent<{ text: string }>(EVENT_VOICE_TRANSCRIPT, (e) => void send(e.text));
  useEvent<string>(EVENT_SPEECH_ERROR, setError);
  useEvent<string>("timer", (label) => setNotice(`Время вышло: ${label}`));

  async function decide(id: number, decision: Decision) {
    if (decision !== "deny") patchReply((parts) => parts.map((p) => (p.type === "tool" && p.id === id ? { ...p, status: "running" } : p)));
    await toolDecide(id, decision).catch((e) => setError(errorText(e)));
  }

  async function toggleMic() {
    setError(null);
    await voiceToggle().catch((e) => setError(errorText(e)));
  }

  async function stop() {
    await stopChat().catch((e) => setError(errorText(e)));
    finish();
  }

  function clear() {
    setEntries([]);
    setError(null);
    boxRef.current?.focus();
  }

  return (
    <div className="chat">
      {entries.length > 0 && (
        <button className="new-chat" onClick={clear} disabled={busy} title="Стереть этот разговор и начать новый">
          <SquarePen size={16} /> Новый разговор
        </button>
      )}
      <div
        className="messages"
        ref={listRef}
        onScroll={(e) => {
          const el = e.currentTarget;
          following.current = el.scrollHeight - el.scrollTop - el.clientHeight < 60;
        }}
      >
        {entries.length === 0 ? (
          <div className="empty">
            <h1>{greeting()}</h1>
            <p>Спросите о чём угодно, попросите открыть игру или файл. С локальной моделью разговор остаётся на этом компьютере.</p>
            <div className="suggestions">
              {SUGGESTIONS.map((s) => (
                <button key={s} onClick={() => (setInput(s), boxRef.current?.focus())}>
                  {s}
                </button>
              ))}
            </div>
          </div>
        ) : (
          <div className="column">
            {entries.map((e, i) =>
              e.role === "user" ? (
                <div key={i} className="said">
                  {e.content}
                </div>
              ) : (
                <div key={i} className="reply">
                  {e.parts.map((p, j) =>
                    p.type === "text" ? <Reply key={j} text={p.text} /> : <ToolCard key={j} call={p} onDecide={(d) => decide(p.id, d)} />,
                  )}
                  {busy && i === entries.length - 1 && e.parts.length === 0 && (
                    <div className="thinking" aria-label="Lumi думает">
                      <i />
                      <i />
                      <i />
                    </div>
                  )}
                </div>
              ),
            )}
          </div>
        )}
      </div>
      <div className="dock">
        {phase !== "idle" && (
          <div className="banner listening" role="status">
            {phase === "listening" ? "Слушаю. Отпустите клавишу или нажмите на микрофон, чтобы закончить." : "Распознаю речь…"}
          </div>
        )}
        {notice && (
          <div className="banner notice" role="status">
            {notice}
            <button className="link" onClick={() => setNotice(null)}>
              Понятно
            </button>
          </div>
        )}
        {error && (
          <div className="banner error" role="alert">
            {error}
          </div>
        )}
        <div className="composer">
          <textarea
            ref={boxRef}
            value={input}
            placeholder="Напишите Lumi"
            aria-label="Сообщение"
            title="Enter отправляет, Shift+Enter переносит строку"
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                send();
              }
            }}
            rows={1}
          />
          <button
            className={`round ${phase}`}
            onClick={toggleMic}
            disabled={phase === "transcribing"}
            title="Сказать голосом (или удерживайте горячую клавишу из настроек)"
            aria-label="Сказать голосом"
          >
            <Mic size={18} />
          </button>
          {busy ? (
            <button className="round primary" onClick={stop} title="Остановить" aria-label="Остановить">
              <Square size={14} fill="currentColor" />
            </button>
          ) : (
            <button className="round primary" onClick={() => send()} disabled={!input.trim()} title="Отправить" aria-label="Отправить">
              <ArrowUp size={18} />
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
