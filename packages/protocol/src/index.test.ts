import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  HOST_EVENT,
  HOST_GRACE_MS,
  MAX_MESSAGE_BYTES,
  MAX_PLAYERS_PER_ROOM,
  PROTOCOL_VERSION,
  ROOM_CODE_ALPHABET,
  ROOM_CODE_LEN,
  type ClientMessage,
} from "./index";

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

  it("har samme rom-konstanter som Rust-craten", () => {
    const rust = readFileSync(new URL("../../../crates/salmestar-protocol/src/room.rs", import.meta.url), "utf8");
    expect(rust).toContain(`ROOM_CODE_LEN: usize = ${ROOM_CODE_LEN};`);
    expect(rust).toContain(`ROOM_CODE_ALPHABET: &str = "${ROOM_CODE_ALPHABET}";`);
    expect(rust).toContain(`MAX_PLAYERS_PER_ROOM: usize = ${MAX_PLAYERS_PER_ROOM};`);
    expect(MAX_MESSAGE_BYTES).toBe(16 * 1024);
    expect(rust).toContain("MAX_MESSAGE_BYTES: usize = 16 * 1024;");
    expect(HOST_GRACE_MS).toBe(600_000);
    expect(rust).toContain("HOST_GRACE_MS: f64 = 10.0 * 60.0 * 1000.0;");
  });
});
