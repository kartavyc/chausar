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
