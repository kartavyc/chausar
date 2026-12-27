import { describe, expect, it, vi } from "vitest";
import { passkeyAttempt, type PasskeyCall } from "@/features/account/passkey-attempt";

describe("desktop passkey requests", () => {
  const signIn = { mode: "sign_in", email: "fictional@example.test" } as const;
  const connected = async () => true;

  it("settles email-backed removal without waiting for a browser", async () => {
    const request = vi
      .fn<PasskeyCall>()
      .mockResolvedValueOnce({ state: "started", attempt: "native", browser: false })
      .mockResolvedValueOnce({ state: "complete", mode: "remove" });
    const onBrowser = vi.fn();
    const intent = { mode: "remove", id: "key", account_id: "account", session: "session" } as const;
    const attempt = passkeyAttempt(request, intent, connected, onBrowser);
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
    const attempt = passkeyAttempt(request, signIn, connected, onBrowser);
    await Promise.resolve();
    expect(request).toHaveBeenCalledOnce();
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
      const attempt = passkeyAttempt(request, signIn, connected, onBrowser);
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

  it("does not start without confirmation of the live connection", async () => {
    const request = vi.fn<PasskeyCall>();
    const attempt = passkeyAttempt(request, signIn, async () => false, vi.fn());
    await expect(attempt.result).resolves.toEqual({ state: "cancelled" });
    expect(request).not.toHaveBeenCalled();
  });

  it("cancels instead of finishing when the connection can no longer be confirmed", async () => {
    const request = vi
      .fn<PasskeyCall>()
      .mockResolvedValueOnce({ state: "started", attempt: "native", browser: false })
      .mockResolvedValueOnce({ state: "cancelled" });
    const verifyConnection = vi.fn().mockResolvedValueOnce(true).mockResolvedValueOnce(false);
    const attempt = passkeyAttempt(request, signIn, verifyConnection, vi.fn());
    await expect(attempt.result).resolves.toEqual({ state: "cancelled" });
    expect(request.mock.calls).toEqual([
      [{ action: "start", intent: signIn }],
      [{ action: "cancel", attempt: "native" }],
    ]);
  });

  it("requests cancellation while a native finish is in flight", async () => {
    const finish = Promise.withResolvers<Awaited<ReturnType<PasskeyCall>>>();
    const requested = Promise.withResolvers<void>();
    const request = vi
      .fn<PasskeyCall>()
      .mockResolvedValueOnce({ state: "started", attempt: "native", browser: false })
      .mockImplementationOnce(() => {
        requested.resolve();
        return finish.promise;
      })
      .mockResolvedValueOnce({ state: "cancelled" });
    const attempt = passkeyAttempt(request, signIn, connected, vi.fn());
    await requested.promise;
    attempt.cancel();
    expect(request).toHaveBeenLastCalledWith({ action: "cancel", attempt: "native" });
    finish.resolve({ state: "waiting" });
    await expect(attempt.result).resolves.toEqual({ state: "cancelled" });
    expect(request).toHaveBeenCalledTimes(3);
  });
});
