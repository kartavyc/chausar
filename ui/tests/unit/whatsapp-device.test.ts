import { afterEach, describe, expect, it, vi } from "vitest";
import type { WhatsAppPairing } from "@/contracts";
import { type PairingState, watchPairing } from "@/features/connections/whatsapp-pair";

afterEach(() => {
  vi.useRealTimers();
});

describe("WhatsApp pairing", () => {
  it("refreshes the QR without treating the first response as a link", async () => {
    vi.useFakeTimers();
    const check = vi
      .fn<() => Promise<WhatsAppPairing>>()
      .mockResolvedValueOnce({ state: "pending", png: null, remaining_ms: 120000 })
      .mockResolvedValueOnce({ state: "pending", png: "first", remaining_ms: 117000 })
      .mockResolvedValueOnce({ state: "pending", png: "second", remaining_ms: 114000 })
      .mockResolvedValueOnce({ state: "linked", number: "+12025550101" });
    const show = vi.fn();
    const stop = watchPairing(check, show, vi.fn());
    await vi.advanceTimersByTimeAsync(20000);
    expect(check).toHaveBeenCalledTimes(4);
    expect(show.mock.calls.map(([item]) => item.png ?? item.state)).toEqual([
      "pending",
      "first",
      "second",
      "linked",
    ]);
    stop();
  });
  it("hides a code at the deadline even when the next check hangs", async () => {
    vi.useFakeTimers();
    const check = vi
      .fn<() => Promise<WhatsAppPairing>>()
      .mockResolvedValueOnce({ state: "pending", png: "code", remaining_ms: 1500 })
      .mockReturnValue(new Promise(() => {}));
    const show = vi.fn();
    const stop = watchPairing(check, show, vi.fn());
    await vi.advanceTimersByTimeAsync(1501);
    expect(show).toHaveBeenLastCalledWith(null);
    stop();
    expect(vi.getTimerCount()).toBe(0);
  });
  it("stops QR polling when the owner needs to clear an interrupted attempt", async () => {
    vi.useFakeTimers();
    const recovery = { state: "recovery", attempt: "pair_fixture", session: "chausar_fixture" } as const;
    const check = vi
      .fn<() => Promise<PairingState>>()
      .mockResolvedValueOnce({ state: "pending", png: "old-code", remaining_ms: 120000 })
      .mockResolvedValueOnce(recovery);
    const show = vi.fn();
    const stop = watchPairing(check, show, vi.fn());
    await vi.advanceTimersByTimeAsync(20000);
    expect(check).toHaveBeenCalledTimes(2);
    expect(show).toHaveBeenLastCalledWith(recovery);
    expect(vi.getTimerCount()).toBe(0);
    stop();
  });
  it("ignores late results after cancellation or a workspace switch", async () => {
    vi.useFakeTimers();
    const show = vi.fn();
    const check = vi.fn(async (_signal: AbortSignal): Promise<WhatsAppPairing> => ({
      state: "pending",
      png: "late",
      remaining_ms: 10000,
    }));
    const stop = watchPairing(check, show, vi.fn());
    stop();
    await vi.advanceTimersByTimeAsync(10000);
    expect(check.mock.calls[0]![0].aborted).toBe(true);
    expect(show).not.toHaveBeenCalled();
  });
});
