import { cloudflareTest } from "@cloudflare/vitest-plugin";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [
    cloudflareTest({
      main: "./src/index.ts",
      wrangler: { configPath: "./wrangler.jsonc" },
      miniflare: {
        // Kort frist (50 ms), så stenging kan testes uten å vente i ti minutter.
        bindings: { HOST_GRACE_MS_OVERRIDE: "50" },
      },
    }),
  ],
  test: { include: ["test/**/*.test.ts"] },
});
