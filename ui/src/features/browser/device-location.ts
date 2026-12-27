import type { Input } from "@/engine";

type Position = NonNullable<Input<"browser.location_answer">["position"]>;

// Read only this device. Discard a late fix after cancellation or navigation.
// Keep both the browser's position object and the reading out of React's caches.
export function devicePosition(device: Geolocation | undefined, signal: AbortSignal): Promise<Position> {
  return new Promise((resolve, reject) => {
    if (!device || signal.aborted) return reject();
    const cancel = () => reject();
    signal.addEventListener("abort", cancel, { once: true });
    device.getCurrentPosition(
      ({ coords: { latitude, longitude, accuracy } }) => {
        signal.removeEventListener("abort", cancel);
        resolve({ latitude, longitude, accuracy });
      },
      () => {
        signal.removeEventListener("abort", cancel);
        reject();
      },
      { maximumAge: 0, timeout: 15000 },
    );
  });
}
