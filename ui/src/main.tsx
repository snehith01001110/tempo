import "./design/tokens.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App.tsx";

const root = document.getElementById("root");

async function start(el: HTMLElement) {
  // The component kit: development builds, or production builds made with VITE_KIT=1. The
  // condition is static, so other production builds leave the kit out entirely.
  if (
    (import.meta.env.DEV || import.meta.env.VITE_KIT === "1") &&
    window.location.hash === "#/kit"
  ) {
    const { Kit } = await import("./design/Kit.tsx");
    createRoot(el).render(
      <StrictMode>
        <Kit />
      </StrictMode>,
    );
    return;
  }
  createRoot(el).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}

if (root) void start(root);
