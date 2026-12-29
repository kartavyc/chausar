import { afterEach, expect, it, vi } from "vitest";
import { historyDestination, historyLayout } from "@/features/chat/history-layout";
import { focusList } from "@/features/chat/shortcuts";

afterEach(() => vi.unstubAllGlobals());

it("offers a drawer at compact sizes and never puts history beside two open panes", () => {
  expect(historyLayout(740, 300, false, false).inline).toBe(false);
  expect(historyLayout(1200, 300, true, false).inline).toBe(false);
  expect(historyLayout(1200, 300, false, true).inline).toBe(false);
  expect(historyLayout(780, 380, false, false)).toMatchObject({ inline: true, width: 279, max: 279 });
  expect(historyLayout(1200, 380, false, false)).toMatchObject({ inline: true, width: 380 });
});

it("keyboard focus opens closed history, uses the active row once visible and leaves inspectors alone", () => {
  const visible = () => [{}];
  const button = { click: vi.fn(), getClientRects: visible };
  const row = { focus: vi.fn(), getClientRects: visible };
  let shown = false;
  const location = { search: "" };
  vi.stubGlobal("location", location);
  vi.stubGlobal("document", {
    querySelector: (selector: string) => {
      if (selector.includes("data-chat-history") && !shown) return button;
      if (selector.includes("aria-current") && shown) return row;
      return null;
    },
  });
  expect(focusList()).toBe(true);
  expect(button.click).toHaveBeenCalledTimes(1);
  shown = true;
  expect(focusList()).toBe(true);
  expect(row.focus).toHaveBeenCalledTimes(1);
  location.search = "?panel=run:one";
  expect(focusList()).toBe(false);
  expect(row.focus).toHaveBeenCalledTimes(1);
});

it("starts with the desktop draft except for an explicit history request, preserving web navigation", () => {
  expect(historyDestination("/chat", null, true)).toBe(false);
  expect(historyDestination("/chat", "  ", true)).toBe(false);
  expect(historyDestination("/chat", "sales", true)).toBe(true);
  expect(historyDestination("/chat/new", "sales", true)).toBe(false);
  expect(historyDestination("/chat/one", "sales", true)).toBe(false);
  expect(historyDestination("/chat", null, false)).toBe(true);
});
