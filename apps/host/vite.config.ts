import preact from "@preact/preset-vite";
import { defineConfig } from "vite";

// Storskjermen. Tauri åpner denne i webview (port 1420 i utvikling).
export default defineConfig({
  plugins: [preact()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { outDir: "dist", target: "es2022" },
});
