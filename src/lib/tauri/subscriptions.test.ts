import { describe, expect, it, vi } from "vitest";
import { subscribeAll } from "./subscriptions";

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

/** A registration the test resolves or rejects when it wants. */
function registration() {
  let resolve!: (unlisten: () => void) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<() => void>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject, unlisten: vi.fn() };
}

describe("subscribeAll", () => {
  it("removes every listener registered before stopping, once", async () => {
    const first = registration();
    const second = registration();
    const stop = subscribeAll([first.promise, second.promise]);
    first.resolve(first.unlisten);
    second.resolve(second.unlisten);
    await tick();
    expect(first.unlisten).not.toHaveBeenCalled();

    stop();
    stop();

    expect(first.unlisten).toHaveBeenCalledOnce();
    expect(second.unlisten).toHaveBeenCalledOnce();
  });

  it("removes a listener at once whose registration finishes after stopping", async () => {
    const late = registration();
    const stop = subscribeAll([late.promise]);

    stop();
    late.resolve(late.unlisten);
    await tick();

    expect(late.unlisten).toHaveBeenCalledOnce();
  });

  it("skips a registration that fails and still stops the others", async () => {
    const failing = registration();
    const working = registration();
    const stop = subscribeAll([failing.promise, working.promise]);
    failing.reject(new Error("no event bridge"));
    working.resolve(working.unlisten);
    await tick();

    stop();

    expect(working.unlisten).toHaveBeenCalledOnce();
  });

  it("stops nothing when there is nothing to follow", () => {
    expect(() => subscribeAll([])()).not.toThrow();
  });
});
