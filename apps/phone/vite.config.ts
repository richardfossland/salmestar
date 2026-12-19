import preact from "@preact/preset-vite";
import { defineConfig } from "vite";

// Mobilklienten. Bygges til dist/ og serveres av axum-serveren i src-tauri.
export default defineConfig({
  plugins: [preact()],
  base: "./",
  server: { port: 1421, strictPort: true, host: true },
  build: { outDir: "dist", target: "es2020" },
});
