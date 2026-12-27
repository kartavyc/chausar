import { expect, test } from "vitest";
import { recordedStep, site } from "../../src/features/browser/lesson";

test("lessons extract categories, never typed values, selectors or action payloads", () => {
  const url = "https://private:password@sample.invalid:6590/private?q=secret#person";
  const input = {
    target: { name: "Private", selector: "real" },
    text: "password",
    file: "candidate.pdf",
    url,
  };
  for (const [op, action] of Object.entries({
    type: "input",
    click: "click",
    select: "choose",
    upload: "upload",
    press: "key",
    send: "stop",
    publish: "stop",
    pay: "stop",
    other: "stop",
  })) {
    expect(recordedStep({ action: { op: "browser." + op, input }, url })).toEqual({ action });
  }
  expect(recordedStep({ action: { op: "browser.open", input }, url })).toEqual({
    action: "open",
    site: "sample.invalid",
  });
  expect(site("javascript:alert(1)")).toBeUndefined();
  expect(site("not a url")).toBeUndefined();
});

test("recording summaries hide typed text even inside a submit action", async () => {
  const { stepWords } = await import("../../src/features/browser/words");
  for (const op of ["browser.send", "browser.publish", "browser.pay"]) {
    const input = { target: { name: "Coupon" }, text: "PRIVATE", key: "HIDDEN" };
    expect(stepWords({ op, input: { ...input, do: "type" } })).not.toContain("PRIVATE");
    expect(stepWords({ op, input: { ...input, do: "press" } })).not.toContain("HIDDEN");
  }
});
