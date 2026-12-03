/// <reference types="vitest/config" />
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";
import { PRODUCT_NAME } from "./src/product.ts";

// The window title is the product's name, from the one place it is kept (ADR 0041).
const productName = (): Plugin => ({
  name: "product-name",
  transformIndexHtml: (html) => html.replaceAll("__PRODUCT_NAME__", PRODUCT_NAME),
});

// The engine's API. `scripts/console --dev` sets DJ_API to the engine it started.
const api = process.env.DJ_API ?? "http://127.0.0.1:7878";

export default defineConfig({
  plugins: [react(), productName()],
  server: {
    // The page and the API share an origin: Vite proxies /v1 (HTTP and WebSocket) to the
    // engine. `changeOrigin` makes the engine see its own Host, which its Host check needs
    // (ADR 0019); the page's Origin is allowed with `dj serve --allow-origin`.
    proxy: {
      "/v1": { target: api, changeOrigin: true, ws: true },
    },
  },
  build: {
    target: "es2023",
    sourcemap: true,
  },
  test: {
    environment: "jsdom",
    globals: true,
    setupFiles: ["./src/test/setup.ts"],
    restoreMocks: true,
    include: ["src/**/*.test.{ts,tsx}"],
  },
});
