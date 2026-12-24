import { useEffect, useState } from "react";
import { errorText, updateCheck, UpdateInfo, updateInstall } from "./api";

export interface UpdateState {
  phase: "idle" | "checking" | "latest" | "available" | "installing";
  info: UpdateInfo | null;
  percent: number;
  error: string | null;
}

let state: UpdateState = { phase: "idle", info: null, percent: 0, error: null };
const listeners = new Set<(s: UpdateState) => void>();
const set = (patch: Partial<UpdateState>) => {
  state = { ...state, ...patch };
  listeners.forEach((l) => l(state));
};

/** The sidebar button and the settings page show the same state. */
export function useUpdates() {
  const [current, update] = useState(state);
  useEffect(() => {
    update(state);
    listeners.add(update);
    return () => void listeners.delete(update);
  }, []);
  return current;
}

/** `quiet` keeps a failed background check to itself: being offline is normal. */
export async function checkUpdates(quiet = false) {
  if (state.phase === "checking" || state.phase === "installing") return;
  set({ phase: "checking", error: null });
  try {
    const info = await updateCheck();
    set({ phase: info ? "available" : "latest", info });
  } catch (e) {
    set({ phase: "idle", error: quiet ? null : errorText(e) });
  }
}

export async function installUpdate() {
  if (state.phase !== "available") return;
  set({ phase: "installing", percent: 0, error: null });
  try {
    await updateInstall(({ done, total }) => set({ percent: total ? Math.floor((done / total) * 100) : 0 }));
  } catch (e) {
    set({ phase: "available", error: errorText(e) });
  }
}
