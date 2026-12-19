// Setter sammen worker/public for Workers static assets:
//   apps/host/dist  → /
//   apps/phone/dist → /m/
//   worker/spike    → /spike/ (W0-testsider, bare med SPIKE=1; se `pnpm build:spike`)
// Bygger ikke appene. Mangler en dist/, hopper vi over den og advarer.
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const worker = join(here, "..");
const root = join(worker, "..");
const out = join(worker, "public");
const withSpike = process.env.SPIKE === "1";

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });

for (const [from, to] of [
  [join(root, "apps/host/dist"), out],
  [join(root, "apps/phone/dist"), join(out, "m")],
  ...(withSpike ? [[join(worker, "spike"), join(out, "spike")]] : []),
]) {
  if (existsSync(from)) cpSync(from, to, { recursive: true });
  else console.warn(`assemble: fant ikke ${from} (bygg appen først), hopper over`);
}

// QR-bibliotek til testsiden (qrcode-generator, MIT). Lisensen ligger i spike/LICENSES.txt.
const qr = join(worker, "node_modules/qrcode-generator/dist/qrcode.js");
if (withSpike && existsSync(qr)) {
  mkdirSync(join(out, "spike"), { recursive: true });
  writeFileSync(join(out, "spike/qrcode.js"), readFileSync(qr));
}

// Sikkerhetsoverskrifter. Mikrofon er tillatt for oss selv, ingenting annet.
// CSP: bare egen opprinnelse. 'self' dekker wss:// til samme vert; domenet står med for eldre Safari.
// 'wasm-unsafe-eval' trengs for WebAssembly (poeng og tonehøyde).
// 'unsafe-eval' trengs bare fordi PixiJS lager shadere med new Function (testet: uten den feiler vertsappen ved
// oppstart). Fjern den når apps/host importerer `pixi.js/unsafe-eval`. Inline style trengs for style-attributter.
const csp = [
  "default-src 'none'",
  "script-src 'self' 'wasm-unsafe-eval' 'unsafe-eval'",
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self' data: blob:",
  "media-src 'self' blob:",
  "font-src 'self'",
  "connect-src 'self' wss://salmestar.sundaysuite.app",
  "worker-src 'self' blob:",
  "manifest-src 'self'",
  "base-uri 'none'",
  "form-action 'none'",
  "frame-ancestors 'none'",
].join("; ");
writeFileSync(
  join(out, "_headers"),
  [
    "/*",
    `  Content-Security-Policy: ${csp}`,
    "  X-Content-Type-Options: nosniff",
    "  Referrer-Policy: no-referrer",
    "  Permissions-Policy: microphone=(self), camera=(), geolocation=()",
    "",
  ].join("\n"),
);
console.log(`assemble: worker/public er klar${withSpike ? " (med /spike/)" : ""}`);
