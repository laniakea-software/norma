/// <reference types="vitest/config" />
import { fileURLToPath, URL } from "node:url";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { inlineSplashCss } from "./vite/inline-splash-css.ts";

const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(async () => ({
  // The frontend lives in `app/`; the config file sits at the repo root.
  root: "app",
  plugins: [react(), tailwindcss(), inlineSplashCss()],

  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./app", import.meta.url)),
    },
  },

  test: {
    // Tests live at the repo root under `tests/`, not under the Vite `root`
    // (`app/`), so point Vitest at the repo root.
    root: ".",
    environment: "jsdom",
    globals: true,
    setupFiles: ["./tests/app/setup.ts"],
    include: ["tests/app/**/*.test.{ts,tsx}"],
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `core`
      ignored: ["**/core/**"],
    },
  },
}));
