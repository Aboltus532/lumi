// Injected into plugin pages: the subset of `window.astra` that Lumi supports.
(() => {
  if (window.astra) return;
  let next = 0;
  const pending = new Map();
  const listeners = new Map();
  const anyListeners = new Set();
  const themeListeners = new Set();
  const post = (m) => parent.postMessage({ lumi: 1, ...m }, "*");
  const sub = (set, cb) => (set.add(cb), () => set.delete(cb));
  addEventListener("message", (e) => {
    const m = e.data;
    if (e.source !== parent || !m || m.lumi !== 1) return;
    if (m.type === "result") {
      const p = pending.get(m.id);
      pending.delete(m.id);
      if (p) m.error ? p.reject(new Error(m.error)) : p.resolve(m.result);
    } else if (m.type === "push") {
      for (const cb of anyListeners) cb({ event: m.event, payload: m.payload });
      for (const cb of listeners.get(m.event) ?? []) cb(m.payload);
    }
  });
  const callBackend = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = ++next;
      pending.set(id, { resolve, reject });
      post({ type: "call", id, method: String(method), params });
    });
  const on = (event, cb) => {
    if (!listeners.has(event)) listeners.set(event, new Set());
    return sub(listeners.get(event), cb);
  };
  const key = (k) => "astra-data:" + k;
  window.astra = {
    host: "lumi",
    callBackend,
    call: callBackend,
    on,
    onBackendMessage: (cb) => sub(anyListeners, cb),
    onThemeChange: (cb) => sub(themeListeners, cb),
    getData: async (k) => JSON.parse(localStorage.getItem(key(k)) ?? "null"),
    setData: async (k, v) => localStorage.setItem(key(k), JSON.stringify(v)),
    loadUi: () => Promise.reject(new Error("Набор элементов Astra UI Kit недоступен в Lumi")),
  };
  const report = () => post({ type: "size", height: document.documentElement.scrollHeight });
  addEventListener("load", report);
  post({ type: "ready" });
})();
