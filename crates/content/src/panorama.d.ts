type Direction = { yaw: number; pitch: number };
type View = Direction & { fov: number };
export function projectSpot(
  spot: Direction,
  camera: View,
  aspect: number,
): [number, number] | null;
export function panorama(
  host: HTMLElement,
  image: HTMLImageElement,
  options?: {
    tile?: boolean;
    initial?: Direction;
    onMove?: (view: View, aspect: number) => void;
  },
): {
  command(key: string): boolean;
  face(spot: Direction): void;
  destroy(): void;
};
