import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  organizationAttempt,
  type SignInRequest,
  type SignInResult,
} from "../../src/features/account/organization-attempt";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const domain = "office.example.test";
const opened = { state: "started", attempt: "fixture-attempt" } as const;

function deferred() {
  let respond!: (result: SignInResult) => void;
  const reply = new Promise<SignInResult>((resolve) => (respond = resolve));
  return { reply, respond };
}

describe("organization browser sign-in", () => {
  it("waits for the verified native result after opening the browser and receiving its return", async () => {
    const request = vi.fn<SignInRequest>();
    request.mockResolvedValueOnce(opened).mockResolvedValueOnce({ state: "checking" });
    request.mockResolvedValueOnce({ state: "signed_in" });
    const progress = vi.fn();
    const signIn = organizationAttempt(request, domain, progress);
    const complete = vi.fn();
    void signIn.result.then(complete);
    await vi.advanceTimersByTimeAsync(800);
    expect(progress.mock.calls).toEqual([["waiting"], ["checking"]]);
    expect(request).toHaveBeenNthCalledWith(1, { action: "start", domain });
    expect(request).toHaveBeenNthCalledWith(2, { action: "finish", attempt: opened.attempt });
    expect(complete).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(800);
    await expect(signIn.result).resolves.toBe("signed_in");
  });

  it("cancels even when leaving before the browser command finishes", async () => {
    const open = deferred();
    const request = vi.fn<SignInRequest>();
    request.mockReturnValueOnce(open.reply).mockResolvedValueOnce({ state: "cancelled" });
    const progress = vi.fn();
    const signIn = organizationAttempt(request, domain, progress);
    signIn.cancel();
    open.respond(opened);
    await expect(signIn.result).resolves.toBe("cancelled");
    expect(request).toHaveBeenNthCalledWith(2, { action: "cancel", attempt: opened.attempt });
    expect(progress).not.toHaveBeenCalled();
  });

  it("cancels during verification and stops polling", async () => {
    const exchange = deferred();
    const request = vi.fn<SignInRequest>();
    request.mockResolvedValueOnce(opened).mockReturnValueOnce(exchange.reply);
    request.mockResolvedValueOnce({ state: "cancelled" });
    const signIn = organizationAttempt(request, domain, vi.fn());
    await vi.advanceTimersByTimeAsync(800);
    signIn.cancel();
    exchange.respond({ state: "checking" });
    await expect(signIn.result).resolves.toBe("cancelled");
    await vi.advanceTimersByTimeAsync(5000);
    expect(request).toHaveBeenCalledTimes(3);
    expect(request).toHaveBeenLastCalledWith({ action: "cancel", attempt: opened.attempt });
  });

  it.each(["expired", "rejected", "failed"] as const)(
    "returns %s without treating it as a sign-in",
    async (state) => {
      const request = vi.fn<SignInRequest>();
      request.mockResolvedValueOnce(opened).mockResolvedValueOnce({ state });
      const signIn = organizationAttempt(request, domain, vi.fn());
      await vi.advanceTimersByTimeAsync(800);
      await expect(signIn.result).resolves.toBe(state);
      expect(request).toHaveBeenCalledTimes(2);
    },
  );

  it("cancels the opened attempt after losing contact with the engine", async () => {
    const request = vi.fn<SignInRequest>();
    request.mockResolvedValueOnce(opened).mockRejectedValueOnce("engine");
    request.mockResolvedValueOnce({ state: "cancelled" });
    const signIn = organizationAttempt(request, domain, vi.fn());
    const failure = expect(signIn.result).rejects.toBe("engine");
    await vi.advanceTimersByTimeAsync(800);
    await failure;
    expect(request).toHaveBeenLastCalledWith({ action: "cancel", attempt: opened.attempt });
  });
});
