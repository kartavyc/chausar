import { expect, it } from "vitest";
import { align, lineDiff, parseDiff } from "@/features/files/diff";

it("preserves distinct old and new offsets in Git hunks without a phantom last line", () => {
  const patch = "diff --git a/hours b/hours\n@@ -5,4 +6,3 @@\n start\n-old\n-removed\n+new\n end\n";
  const h = parseDiff(patch)[0]!.hunks[0]!;
  expect(align(h).map((p) => [p.left?.number, p.right?.number])).toEqual([
    [5, 6],
    [6, 7],
    [7, undefined],
    [8, 8],
  ]);
});

it("numbers separated version edits independently even with omitted unchanged context", () => {
  const hunks = lineDiff("a\nb\nc\nd\ne\nf\ng\nh", "a\nx\ny\nb\nc\nd\ne\nf\ng\nH")!;
  expect(hunks).toHaveLength(2);
  const rows = hunks.flatMap(align);
  expect(rows[1]?.left).toBeUndefined();
  expect(rows.at(-1)?.left?.number).toBe(8);
  expect(rows.at(-1)?.right?.number).toBe(10);
});
