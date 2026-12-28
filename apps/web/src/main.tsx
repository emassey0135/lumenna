import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { core } from "./core";
import { Drawn } from "./Drawn";
import "./styles.css";

// Installed, or opened with no network, the app comes from its service worker (public/sw.js).
// Not under Vite's dev server, whose modules change under it. Each build's worker has an address
// of its own, so a new build installs it again and it clears the caches of those before. Only once
// the page has the core's module: installing fetches every file of the build, the module too, and
// the two at once held each other up, or failed the page's own ("Failed to fetch").
if (import.meta.env.PROD && "serviceWorker" in navigator) {
  const register = () => void navigator.serviceWorker.register(`/sw.js?build=${encodeURIComponent(__BUILD__)}`).catch(() => undefined);
  void core.words().then(register, register);
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Drawn>
      <App />
    </Drawn>
  </StrictMode>,
);
