import { describe, expect, it, vi } from "vitest";
import { passkeyAttempt, type PasskeyCall } from "@/features/account/passkey-attempt";

describe("desktop passkey requests", () => {
  const signIn = { mode: "sign_in", email: "fictional@example.test" } as const;

  it("settles email-backed removal without waiting for a browser", async () => {
    const request = vi
      .fn<PasskeyCall>()
      .mockResolvedValueOnce({ state: "started", attempt: "native", browser: false })
      .mockResolvedValueOnce({ state: "complete", mode: "remove" });
    const onBrowser = vi.fn();
    const intent = { mode: "remove", id: "key", account_id: "account", session: "session" } as const;
    const attempt = passkeyAttempt(request, intent, onBrowser);
    await expect(attempt.result).resolves.toEqual({ state: "complete", mode: "remove" });
    expect(request.mock.calls).toEqual([
      [{ action: "start", intent }],
      [{ action: "finish", attempt: "native" }],
    ]);
    expect(onBrowser).not.toHaveBeenCalled();
  });

  it("cancels even when the native request has yet to return its attempt ID", async () => {
    const signal = Promise.withResolvers<Awaited<ReturnType<PasskeyCall>>>();
    const request = vi
      .fn<PasskeyCall>()
      .mockReturnValueOnce(signal.promise)
      .mockResolvedValueOnce({ state: "cancelled" });
    const onBrowser = vi.fn();
    const attempt = passkeyAttempt(request, signIn, onBrowser);
    attempt.cancel();
    signal.resolve({ state: "started", attempt: "native", browser: true });
    await expect(attempt.result).resolves.toEqual({ state: "cancelled" });
    expect(request.mock.calls).toEqual([
      [{ action: "start", intent: signIn }],
      [{ action: "cancel", attempt: "native" }],
    ]);
    expect(onBrowser).not.toHaveBeenCalled();
  });

  it("polls only the attempt returned by the native window", async () => {
    vi.useFakeTimers();
    try {
      const request = vi
        .fn<PasskeyCall>()
        .mockResolvedValueOnce({ state: "started", attempt: "native", browser: true })
        .mockResolvedValueOnce({ state: "waiting" })
        .mockResolvedValueOnce({ state: "complete", mode: "sign_in" });
      const onBrowser = vi.fn();
      const attempt = passkeyAttempt(request, signIn, onBrowser);
      await vi.advanceTimersByTimeAsync(1500);
      await expect(attempt.result).resolves.toEqual({ state: "complete", mode: "sign_in" });
      expect(request.mock.calls.slice(1)).toEqual([
        [{ action: "finish", attempt: "native" }],
        [{ action: "finish", attempt: "native" }],
      ]);
      expect(onBrowser).toHaveBeenCalledOnce();
    } finally {
      vi.useRealTimers();
    }
  });
});
