import { afterEach, expect, it, vi } from "vitest";
import { observeReview } from "@/features/approvals/watching";

vi.mock("@/features/approvals/card", () => ({ ApprovalCard: () => null }));

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function review(detail: boolean) {
  vi.useFakeTimers();
  const page = { visibilityState: "visible", hasFocus: () => true };
  vi.stubGlobal("document", page);
  let intersect!: (entries: Partial<IntersectionObserverEntry>[]) => void;
  const disconnect = vi.fn();
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(callback: typeof intersect) {
        intersect = callback;
      }
      observe() {}
      disconnect = disconnect;
    },
  );
  const card = new EventTarget();
  const renew = vi.fn();
  const stop = observeReview(card as HTMLElement, detail, renew);
  const visible = (on: boolean) => intersect([{ isIntersecting: on, intersectionRatio: Number(on) }]);
  const activity = (type: string) => card.dispatchEvent(new Event(type));
  return { page, renew, stop, visible, activity, disconnect };
}

it("counts only activity on a focused visible list card and stops when it leaves", () => {
  const { page, renew, stop, visible, activity, disconnect } = review(false);
  activity("keydown");
  visible(true);
  expect(renew).not.toHaveBeenCalled();
  activity("focusin");
  activity("pointermove");
  expect(renew).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(30_000);
  page.visibilityState = "hidden";
  activity("pointerdown");
  page.visibilityState = "visible";
  page.hasFocus = () => false;
  activity("keydown");
  page.hasFocus = () => true;
  visible(false);
  activity("wheel");
  expect(renew).toHaveBeenCalledTimes(1);
  visible(true);
  activity("keydown");
  expect(renew).toHaveBeenCalledTimes(2);
  stop();
  expect(disconnect).toHaveBeenCalledOnce();
  vi.advanceTimersByTime(60_000);
  activity("wheel");
  expect(renew).toHaveBeenCalledTimes(2);
});

it("opening a visible detail counts once, leaving it open unattended cannot renew forever", () => {
  const { visible, renew, stop } = review(true);
  visible(true);
  vi.advanceTimersByTime(31 * 60_000);
  visible(true);
  expect(renew).toHaveBeenCalledOnce();
  stop();
});

it("ignores queued visibility callbacks from a previous reader", () => {
  const { stop, visible, renew } = review(true);
  stop();
  visible(true);
  expect(renew).not.toHaveBeenCalled();
});
