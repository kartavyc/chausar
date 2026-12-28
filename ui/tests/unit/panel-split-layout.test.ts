import { describe, expect, it } from "vitest";
import { fitPanelGroups, panelGroupRange, resizePanelGroups } from "@/shell/panel-split-layout";

describe("side-panel split heights", () => {
  it("uses equal heights without a valid saved layout", () => {
    for (const invalid of [undefined, null, [0.5], [0, 1], [-0.1, 1.1], ["0.5", 0.5], [NaN, 0.5]]) {
      expect(fitPanelGroups(2, 600, invalid).heights).toEqual([300, 300]);
    }
    expect(fitPanelGroups(3, 600, [0.5, 0.5]).heights).toEqual([200, 200, 200]);
  });

  it("restores proportions as space returns after a minimum-size clamp", () => {
    const saved = [0.5, 0.3, 0.2];
    expect(fitPanelGroups(3, 800, saved).heights).toEqual([400, 240, 160]);
    expect(fitPanelGroups(3, 440, saved).heights).toEqual([200, 120, 120]);
    expect(fitPanelGroups(3, 800, saved).heights).toEqual([400, 240, 160]);
  });

  it("moves only the two adjacent groups and stops at either minimum", () => {
    const sizes = fitPanelGroups(3, 720);
    expect(panelGroupRange(sizes, 0)).toEqual({ value: 240, min: 160, max: 360 });
    expect(resizePanelGroups(sizes, 0, 100)).toEqual([160, 320, 240]);
    expect(resizePanelGroups(sizes, 0, 900)).toEqual([360, 120, 240]);
    expect(resizePanelGroups(sizes, 1, 100)).toEqual([240, 120, 360]);
    expect(resizePanelGroups(sizes, 1, 900)).toEqual([240, 360, 120]);
    expect(resizePanelGroups(sizes, 1, 240)).toBeUndefined();
  });

  it("preserves the total in an odd-height window and restores a one-pixel move", () => {
    const sizes = fitPanelGroups(3, 721, [0.3, 0.3, 0.4]);
    const changed = resizePanelGroups(sizes, 0, sizes.heights[0]! + 1)!;
    expect(changed.reduce((sum, height) => sum + height, 0)).toBe(721);
    expect(changed[2]).toBe(sizes.heights[2]);
    expect(
      fitPanelGroups(
        3,
        721,
        changed.map((height) => height / 721),
      ).heights,
    ).toEqual(changed);
  });

  it("fits a short desktop window without an inverted resize range", () => {
    const short = fitPanelGroups(3, 200, [0.7, 0.2, 0.1]);
    expect(short.heights).toEqual([80, 60, 60]);
    expect(panelGroupRange(short, 0)).toEqual({ value: 80, min: 80, max: 80 });
    expect(panelGroupRange(short, 1)).toEqual({ value: 60, min: 60, max: 60 });
    expect(resizePanelGroups(short, 1, 100)).toBeUndefined();
  });
});
