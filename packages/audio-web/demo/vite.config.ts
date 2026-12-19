import { defineConfig } from "vite";

// Testside for strøm F. `pnpm --filter @salmestar/audio-web dev` bygger WASM og starter denne.
export default defineConfig({
  root: import.meta.dirname,
  clearScreen: false,
  // mikrofon krever https eller localhost; localhost holder
  server: { port: 5180, strictPort: false, fs: { allow: ["../../.."] } },
  build: { outDir: "dist", emptyOutDir: true, target: "es2022", assetsInlineLimit: 0 },
});
