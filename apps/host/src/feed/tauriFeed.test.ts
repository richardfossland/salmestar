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
    createTauriFeed(f.listen as never, async () => {}).subscribe((e) => got.push(e));
    await Promise.resolve();
    f.emit({ type: "tick", songMs: 42 });
    expect(got).toEqual([{ type: "tick", songMs: 42 }]);
  });
  it("avmelding stopper levering og kaller unlisten", async () => {
    const f = fakeListen();
    const got: HostEvent[] = [];
    const stop = createTauriFeed(f.listen as never, async () => {}).subscribe((e) => got.push(e));
    await Promise.resolve();
    stop();
    f.emit({ type: "tick", songMs: 1 });
    expect(got).toHaveLength(0);
    expect(f.unlisten).toHaveBeenCalledOnce();
  });
  it("avmelding før lytteren er klar rydder opp likevel", async () => {
    const f = fakeListen();
    const stop = createTauriFeed(f.listen as never, async () => {}).subscribe(() => {});
    stop();
    await Promise.resolve();
    await Promise.resolve();
    expect(f.unlisten).toHaveBeenCalledOnce();
  });
  it("sier fra til Rust (host_ready) først etter at listen() er klar", async () => {
    const order: string[] = [];
    const listen = vi.fn(async () => {
      order.push("listen");
      return () => {};
    });
    const ready = vi.fn(async () => {
      order.push("ready");
    });
    createTauriFeed(listen as never, ready).subscribe(() => {});
    expect(ready).not.toHaveBeenCalled();
    await new Promise((r) => setTimeout(r, 0));
    expect(order).toEqual(["listen", "ready"]);
  });
  it("kaller ikke host_ready når det er avmeldt før lytteren er klar", async () => {
    const f = fakeListen();
    const ready = vi.fn(async () => {});
    createTauriFeed(f.listen as never, ready).subscribe(() => {})();
    await new Promise((r) => setTimeout(r, 0));
    expect(ready).not.toHaveBeenCalled();
  });
  it("host_ready som feiler gir bare en advarsel og lytteren virker videre", async () => {
    const f = fakeListen();
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const got: HostEvent[] = [];
    createTauriFeed(f.listen as never, async () => {
      throw new Error("ukjent kommando");
    }).subscribe((e) => got.push(e));
    await new Promise((r) => setTimeout(r, 0));
    expect(warn).toHaveBeenCalledOnce();
    f.emit({ type: "tick", songMs: 7 });
    expect(got).toHaveLength(1);
    warn.mockRestore();
  });
});
