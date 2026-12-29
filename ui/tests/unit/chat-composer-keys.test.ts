import { expect, it } from "vitest";
import { sendKey } from "@/features/chat/composer-keys";

const enter = {
  key: "Enter",
  keyCode: 13,
  isComposing: false,
  defaultPrevented: false,
  repeat: false,
  shiftKey: false,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
};

it("honours Enter preferences and preserves the alternate delivery shortcut", () => {
  expect(sendKey(enter, true)).toBe("send");
  expect(sendKey(enter, false)).toBeUndefined();
  for (const key of ["ctrlKey", "metaKey"]) {
    expect(sendKey({ ...enter, [key]: true }, false)).toBe("send");
    expect(sendKey({ ...enter, [key]: true }, true)).toBe("alternate");
  }
});

it("leaves IME confirmation, line breaks and consumed keys alone, and absorbs repeated submits", () => {
  for (const extra of [
    { keyCode: 229 },
    { isComposing: true },
    { shiftKey: true },
    { altKey: true },
    { defaultPrevented: true },
    { key: "Tab" },
  ]) {
    expect(sendKey({ ...enter, ...extra, metaKey: true }, true)).toBeUndefined();
  }
  expect(sendKey({ ...enter, repeat: true }, true)).toBe("ignore");
  expect(sendKey({ ...enter, repeat: true, ctrlKey: true }, false)).toBe("ignore");
  expect(sendKey({ ...enter, repeat: true }, false)).toBeUndefined();
});
