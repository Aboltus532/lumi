import React, { lazy, Suspense } from "react";
import ReactDOM from "react-dom/client";
import "@fontsource-variable/onest";
import { LITE } from "./lib/edition";
import { applyLook } from "./lib/look";
import "./styles.css";

// The avatar window loads 3D code; the main window never does, and the other way round.
const isAvatar = !LITE && location.hash === "#avatar";
const Root = !LITE && isAvatar ? lazy(() => import("./components/Avatar")) : lazy(() => import("./App"));
document.documentElement.classList.toggle("avatar-window", isAvatar);

applyLook();

async function start() {
  // `npm run dev` in an ordinary browser: show the interface with made-up data.
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) (await import("./dev/mock")).install();
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <Suspense>
        <Root />
      </Suspense>
    </React.StrictMode>,
  );
}
start();
