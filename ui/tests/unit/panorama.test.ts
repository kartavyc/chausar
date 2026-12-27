import { expect, test } from "vitest";
import { projectSpot } from "../../../crates/content/src/panorama.js";

const home = { yaw: 0, pitch: 0, fov: 75 };

test("spot directions above and below the horizon, behind and outside the lens", () => {
  expect(projectSpot(home, home, 16 / 9)).toEqual([50, 50]);
  expect(projectSpot({ yaw: 0, pitch: 10 }, home, 16 / 9)?.[1]).toBeLessThan(50);
  expect(projectSpot({ yaw: 0, pitch: -10 }, home, 16 / 9)?.[1]).toBeGreaterThan(50);
  expect(projectSpot({ yaw: 180, pitch: 0 }, home, 16 / 9)).toBeNull();
  expect(projectSpot({ yaw: 0, pitch: 38 }, home, 16 / 9)).toBeNull();
  expect(projectSpot({ yaw: 30, pitch: 0 }, { ...home, fov: 35 }, 4 / 3)).toBeNull();
});
test("crossing the panorama seam and looking straight up preserve directions", () => {
  const near = projectSpot({ yaw: -179, pitch: 25 }, { ...home, yaw: 179, pitch: 25 }, 16 / 9);
  expect(near?.[0]).toBeGreaterThan(50);
  expect(near?.[0]).toBeLessThan(52);
  expect(near?.[1]).toBeCloseTo(50, 1);
  expect(projectSpot({ yaw: 131, pitch: 90 }, { ...home, pitch: 90 }, 4 / 3)?.[1]).toBeCloseTo(50);
});
