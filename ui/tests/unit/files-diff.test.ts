import { describe, expect, it } from "vitest";
import { lineDiff, parseDiff } from "@/features/files/diff";
import { stepWords } from "@/features/browser/words";

describe("reading what git prints", () => {
  const raw = [
    "diff --git a/index.html b/index.html",
    "index 1..2 100644",
    "--- a/index.html",
    "+++ b/index.html",
    "@@ -1,2 +1,3 @@",
    " <h1>Shop</h1>",
    "-<p>Closed</p>",
    "+<p>Open</p>",
    "+<p>Monday</p>",
    "\\ No newline at end of file",
    "diff --git a/logo.png b/logo.png",
    "Binary files a/logo.png and b/logo.png differ",
  ].join("\n");
  it("splits files and places, and keeps the signs", () => {
    const [a, b] = parseDiff(raw);
    expect(a!.name).toBe("index.html");
    expect(a!.hunks[0]!.lines.map((l) => l.kind)).toEqual(["same", "del", "add", "add"]);
    expect(a!.hunks[0]!.title).toBe("From line 1");
    expect(b!.note).toMatch(/not a text file/);
  });
  it("says nothing for an empty diff", () => expect(parseDiff("")).toEqual([]));
});

describe("comparing two versions of a text", () => {
  it("shows added and removed lines with context", () => {
    const h = lineDiff("a\nb\nc\nd\ne\nf\ng\nh", "a\nb\nc\nd\nE\nf\ng\nh")!;
    expect(h).toHaveLength(1);
    expect(h[0]!.lines.filter((l) => l.kind !== "same").map((l) => `${l.kind}:${l.text}`)).toEqual([
      "del:e",
      "add:E",
    ]);
  });
  it("finds no change in equal texts and refuses huge ones", () => {
    expect(lineDiff("x\ny", "x\ny")).toEqual([]);
    const big = Array.from({ length: 3000 }, (_, i) => String(i)).join("\n");
    expect(lineDiff(big, `${big}\nmore`)).toBeNull();
  });
});

describe("a recorded step in words", () => {
  it("names what was done", () => {
    expect(stepWords({ op: "browser.open", input: { url: "https://shop.example/cart" } })).toBe(
      "Opened shop.example",
    );
    expect(stepWords({ op: "browser.type", input: { target: { name: "Coupon" }, text: "DIWALI" } })).toBe(
      "Filled Coupon",
    );
    for (const op of ["type", "press", "select", "upload"]) {
      const input = {
        do: op,
        target: { name: "Coupon" },
        text: "DIWALI",
        key: "DIWALI",
        value: "DIWALI",
        file: "DIWALI",
      };
      for (const action of [op, "send", "publish", "pay"]) {
        expect(stepWords({ op: "browser." + action, input })).not.toContain("DIWALI");
      }
    }
    expect(stepWords({ op: "browser.send", input: { do: "click", target: { name: "Place order" } } })).toBe(
      "Sent: Clicked Place order",
    );
    expect(stepWords({ op: "browser.nonsense", input: {} })).toBe("Did something on the page");
  });
});
