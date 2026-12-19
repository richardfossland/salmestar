// Setter sammen worker/public for Workers static assets:
//   apps/host/dist  → /
//   apps/phone/dist → /m/
//   worker/spike    → /spike/ (W0-testsider)
// Bygger ikke appene. Mangler en dist/, hopper vi over den og advarer.
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const worker = join(here, "..");
const root = join(worker, "..");
const out = join(worker, "public");

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });

for (const [from, to] of [
  [join(root, "apps/host/dist"), out],
  [join(root, "apps/phone/dist"), join(out, "m")],
  [join(worker, "spike"), join(out, "spike")],
]) {
  if (existsSync(from)) cpSync(from, to, { recursive: true });
  else console.warn(`assemble: fant ikke ${from} (bygg appen først), hopper over`);
}

// QR-bibliotek til testsiden (qrcode-generator, MIT). Lisensen ligger i spike/LICENSES.txt.
const qr = join(worker, "node_modules/qrcode-generator/dist/qrcode.js");
if (existsSync(qr)) {
  mkdirSync(join(out, "spike"), { recursive: true });
  writeFileSync(join(out, "spike/qrcode.js"), readFileSync(qr));
}

// Sikkerhetsoverskrifter. Mikrofon er tillatt for oss selv, ingenting annet.
writeFileSync(
  join(out, "_headers"),
  [
    "/*",
    "  X-Content-Type-Options: nosniff",
    "  Referrer-Policy: no-referrer",
    "  Permissions-Policy: microphone=(self), camera=(), geolocation=()",
    "",
  ].join("\n"),
);
console.log("assemble: worker/public er klar");
