import { describe, expect, it, vi } from "vitest";
import { HOST_EVENT, type HostEvent } from "@salmestar/protocol";
import { createTauriFeed } from "./tauriFeed";

function fakeListen() {
  let cb: ((e: { payload: HostEvent }) => void) | null = null;
  const unlisten = vi.fn();
  const listen = vi.fn(async (name: string, handler: unknown) => {
    expect(name).toBe(HOST_EVENT);
    cb = handler as typeof cb;
    return unlisten;
  });
  return { listen, unlisten, emit: (payload: HostEvent) => cb?.({ payload }) };
}

describe("tauriFeed", () => {
  it("leverer payload fra HOST_EVENT til lytteren", async () => {
    const f = fakeListen();
    const got: HostEvent[] = [];
    createTauriFeed(f.listen as never).subscribe((e) => got.push(e));
    await Promise.resolve();
    f.emit({ type: "tick", songMs: 42 });
    expect(got).toEqual([{ type: "tick", songMs: 42 }]);
  });
  it("avmelding stopper levering og kaller unlisten", async () => {
    const f = fakeListen();
    const got: HostEvent[] = [];
    const stop = createTauriFeed(f.listen as never).subscribe((e) => got.push(e));
    await Promise.resolve();
    stop();
    f.emit({ type: "tick", songMs: 1 });
    expect(got).toHaveLength(0);
    expect(f.unlisten).toHaveBeenCalledOnce();
  });
  it("avmelding før lytteren er klar rydder opp likevel", async () => {
    const f = fakeListen();
    const stop = createTauriFeed(f.listen as never).subscribe(() => {});
    stop();
    await Promise.resolve();
    await Promise.resolve();
    expect(f.unlisten).toHaveBeenCalledOnce();
  });
});
