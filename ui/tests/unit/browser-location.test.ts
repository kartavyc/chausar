import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { describe, expect, it, vi } from "vitest";
import { devicePosition } from "@/features/browser/device-location";

describe("The live page asks this device for location", () => {
  it("requests a fresh fix and sends only the coordinates and accuracy", async () => {
    const fix = { latitude: 1.5, longitude: -2, accuracy: 40 };
    const getCurrentPosition = vi.fn((ok: PositionCallback) =>
      ok({ coords: { ...fix, altitude: 13 }, timestamp: 1000 } as GeolocationPosition),
    );
    const device = { getCurrentPosition } as unknown as Geolocation;
    await expect(devicePosition(device, new AbortController().signal)).resolves.toEqual(fix);
    expect(getCurrentPosition).toHaveBeenCalledWith(expect.any(Function), expect.any(Function), {
      maximumAge: 0,
      timeout: 15000,
    });
  });
  it("never substitutes another position after denial, cancellation or missing support", async () => {
    const controller = new AbortController();
    const { signal } = controller;
    const deny = { getCurrentPosition: (_: PositionCallback, fail: () => void) => fail() };
    await expect(devicePosition(undefined, signal)).rejects.toBeUndefined();
    await expect(devicePosition(deny as unknown as Geolocation, signal)).rejects.toBeUndefined();
    let reply: PositionCallback | undefined;
    const device = {
      getCurrentPosition: (ok: PositionCallback) => {
        reply = ok;
      },
    } as Geolocation;
    const pending = devicePosition(device, signal);
    controller.abort();
    reply?.({ coords: { latitude: 0, longitude: 0, accuracy: 1 } } as GeolocationPosition);
    await expect(pending).rejects.toBeUndefined();
  });
});

it("ties a callback to its visit even when a history entry keeps the same address", () => {
  const source = readFileSync(new URL("../../../crates/browser/src/location.js", import.meta.url), "utf8");
  const report = vi.fn<(message: string) => void>();
  const native = vi.fn();
  const navigation = Object.assign(new EventTarget(), { currentEntry: { id: "first" } });
  const page = new EventTarget();
  const globals = {
    __chausarLocationRequest: report,
    addEventListener: page.addEventListener.bind(page),
    navigation,
    location: new URL("http://127.0.0.1:8000/sample"),
    navigator: { geolocation: { getCurrentPosition: native } },
    isSecureContext: true,
    document: { featurePolicy: { allowsFeature: () => true } },
    crypto,
    setTimeout: vi.fn(),
  };
  const bridge = globals as typeof globals & {
    __chausarLocationAnswer: (visit: string, id: string, origin: string, coords: object) => boolean;
  };
  runInNewContext(source, { ...bridge, window: bridge, self: bridge, top: bridge });

  const first = vi.fn();
  bridge.navigator.geolocation.getCurrentPosition(first);
  const [oldVisit = "", oldId = ""] = report.mock.lastCall![0].split(":");
  navigation.currentEntry = { id: "second" };
  const position = { latitude: 1, longitude: 2, accuracy: 30 };
  expect(bridge.__chausarLocationAnswer(oldVisit, oldId, bridge.location.origin, position)).toBe(false);
  expect(first).not.toHaveBeenCalled();

  const next = vi.fn();
  bridge.navigator.geolocation.getCurrentPosition(next);
  const [visit = "", id = ""] = report.mock.lastCall![0].split(":");
  expect(visit).not.toBe(oldVisit);
  expect(bridge.__chausarLocationAnswer(oldVisit, id, bridge.location.origin, position)).toBe(false);
  expect(bridge.__chausarLocationAnswer(visit, id, bridge.location.origin, position)).toBe(true);
  expect(next).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({ coords: expect.objectContaining(position) }),
  );
  expect(native).not.toHaveBeenCalled();
});
