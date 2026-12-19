import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { HOST_EVENT, PROTOCOL_VERSION, type ClientMessage } from "./index";

describe("protokoll", () => {
  it("har samme versjon som Rust-craten", () => {
    const rust = readFileSync(new URL("../../../crates/salmestar-protocol/src/lib.rs", import.meta.url), "utf8");
    const m = rust.match(/PROTOCOL_VERSION: u32 = (\d+);/);
    expect(Number(m?.[1])).toBe(PROTOCOL_VERSION);
  });

  it("har samme hendelsesnavn som Rust-craten", () => {
    const rust = readFileSync(new URL("../../../crates/salmestar-protocol/src/lib.rs", import.meta.url), "utf8");
    expect(rust).toContain(`HOST_EVENT: &str = "${HOST_EVENT}";`);
  });

  it("ping har samme JSON-form som Rust-testen", () => {
    const msg: ClientMessage = { type: "ping", id: 3, clientSent: 10 };
    expect(JSON.parse(JSON.stringify(msg))).toEqual({ type: "ping", id: 3, clientSent: 10 });
  });
});
