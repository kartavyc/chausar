import { store } from "@/kit/store";

// Only proportions by group count are saved. Tab addresses and drafts stay in their own scope.
export const panelSplitSizes = store<Partial<Record<number, number[]>>>("chausar.panel-split-sizes", {});

function savedShares(count: number, value: unknown): number[] {
  return Array.isArray(value) &&
    value.length === count &&
    value.every((share: unknown) => typeof share === "number" && share > 0 && share <= 1)
    ? value
    : Array<number>(count).fill(1);
}

export function fitPanelGroups(count: number, height: number, saved?: unknown) {
  const shares = savedShares(count, saved);
  const preferredMinimum = 160 + 120 * (count - 1);
  const minimums = shares.map((_, i) => (i === 0 ? 160 : 120) * Math.min(1, height / preferredMinimum));
  if (height <= preferredMinimum) return { heights: minimums, minimums };

  // Reserve space for groups at their minimum before sharing the remaining height.
  const heights = [...minimums];
  let pending = shares.map((_, i) => i);
  let free = height;
  while (pending.length) {
    const total = pending.reduce((sum, i) => sum + shares[i]!, 0);
    const proposed = (i: number) => free * (shares[i]! / total);
    const fits = pending.filter((i) => proposed(i) >= minimums[i]!);
    if (fits.length === pending.length) {
      for (const i of fits) heights[i] = proposed(i);
      break;
    }
    for (const i of pending) if (!fits.includes(i)) free -= minimums[i]!;
    pending = fits;
  }

  // Round to whole pixels without taking space from a later group's minimum.
  let remaining = height;
  let restMinimum = preferredMinimum;
  const pixels = heights.map((target, i) => {
    restMinimum -= minimums[i]!;
    const size = i === count - 1 ? remaining : Math.min(Math.round(target), remaining - restMinimum);
    remaining -= size;
    return size;
  });
  return { heights: pixels, minimums };
}

type GroupSizes = ReturnType<typeof fitPanelGroups>;

export function panelGroupRange({ heights, minimums }: GroupSizes, index: number) {
  const value = heights[index]!;
  const min = minimums[index]!;
  const max = Math.max(min, value + heights[index + 1]! - minimums[index + 1]!);
  return { value, min, max };
}

export function resizePanelGroups(sizes: GroupSizes, index: number, value: number) {
  const range = panelGroupRange(sizes, index);
  const target = Math.max(range.min, Math.min(range.max, Math.round(value)));
  if (target === range.value) return;
  const heights = [...sizes.heights];
  heights[index] = target;
  heights[index + 1] = range.value + heights[index + 1]! - target;
  return heights;
}
