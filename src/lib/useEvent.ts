import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef } from "react";

/** Subscribes to an app event for the component's lifetime; the latest handler is always used. */
export function useEvent<T>(name: string, handler: (payload: T) => void) {
  const latest = useRef(handler);
  latest.current = handler;
  useEffect(() => {
    const off = listen<T>(name, ({ payload }) => latest.current(payload));
    return () => void off.then((f) => f());
  }, [name]);
}
