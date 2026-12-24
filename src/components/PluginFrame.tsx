import { useEffect, useRef, useState } from "react";
import { errorText, PluginPage, pluginUiCall } from "../lib/api";
import { useEvent } from "../lib/useEvent";

interface Push {
  plugin: string;
  event: string;
  payload: unknown;
}

/** A plugin's own page. It lives on a separate origin and can only talk to its own backend. */
export default function PluginFrame({ plugin, page, fill = false }: { plugin: string; page: PluginPage; fill?: boolean }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(page.height > 0 ? page.height : 420);
  const origin = new URL(page.url).origin;
  const post = (message: object) => frame.current?.contentWindow?.postMessage({ lumi: 1, ...message }, origin);

  useEffect(() => {
    async function onMessage(e: MessageEvent) {
      const m = e.data;
      if (e.source !== frame.current?.contentWindow || e.origin !== origin || m?.lumi !== 1) return;
      if (m.type === "size" && Number.isFinite(m.height)) setHeight(Math.min(Math.max(m.height, 80), 2000));
      if (m.type !== "call" || typeof m.method !== "string") return;
      try {
        post({ type: "result", id: m.id, result: await pluginUiCall(plugin, m.method, m.params ?? {}) });
      } catch (err) {
        post({ type: "result", id: m.id, error: errorText(err) || "Ошибка плагина" });
      }
    }
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [plugin, origin]);

  useEvent<Push>("plugin-push", (p) => {
    if (p.plugin === plugin) post({ type: "push", event: p.event, payload: p.payload });
  });

  return (
    <iframe
      ref={frame}
      className={fill ? "plugin-frame fill" : "plugin-frame"}
      style={fill ? undefined : { height }}
      src={page.url}
      title={page.label || plugin}
      sandbox="allow-scripts allow-same-origin allow-forms"
      referrerPolicy="no-referrer"
    />
  );
}
