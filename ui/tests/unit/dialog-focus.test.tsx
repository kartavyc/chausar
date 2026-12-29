import { Fragment } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { Dialog } from "@/kit/overlay";
import { Document } from "./fake-dom";

// Capture the callback so we can deliver Radix's unmount event after focus has moved.
let close: (event: Event) => void;
vi.mock("radix-ui", async (original) => {
  const radix = await original<typeof import("radix-ui")>();
  return {
    ...radix,
    Dialog: {
      ...radix.Dialog,
      Portal: Fragment,
      Overlay: () => null,
      Content: ({ onCloseAutoFocus }: { onCloseAutoFocus: typeof close }) => {
        close = onCloseAutoFocus;
        return null;
      },
    },
  };
});

afterEach(() => vi.unstubAllGlobals());

function closeDialog() {
  const doc = new Document();
  const opener = Object.assign(doc.createElement("button"), { isConnected: true });
  doc.body.appendChild(opener);
  renderToStaticMarkup(
    <Dialog
      open
      title="Palette"
      onOpenChange={vi.fn()}
      returnTo={{ current: opener as unknown as HTMLElement }}
    />,
  );
  vi.stubGlobal("document", doc);
  const content = doc.createElement("div");
  const event = new Event("unmount", { cancelable: true });
  Object.defineProperty(event, "currentTarget", { value: content });
  return { doc, opener, restore: () => close(event) };
}

it("leaves focus on Advanced when the palette's deferred close runs before Tab", () => {
  const { doc, restore } = closeDialog();
  const advanced = Object.assign(doc.createElement("button"), { closest: () => null });
  doc.body.appendChild(advanced);
  advanced.focus();
  restore();
  expect(doc.activeElement).toBe(advanced);
});

it("returns focus to the opener in a parent dialog when the child leaves focus on the body", () => {
  const { doc, opener, restore } = closeDialog();
  const parent = doc.createElement("div");
  parent.setAttribute("role", "dialog");
  doc.body.appendChild(parent);
  parent.appendChild(opener);
  restore();
  expect(doc.activeElement).toBe(opener);
});

it("returns to the message box when Discard and the lesson are closing together", () => {
  const { doc, opener, restore } = closeDialog();
  const confirmation = doc.createElement("div");
  const discard = Object.assign(doc.createElement("button"), {
    closest: (selector: string) =>
      selector === '[role="dialog"][data-state="closed"]' ? confirmation : null,
  });
  doc.body.appendChild(confirmation);
  confirmation.appendChild(discard);
  discard.focus();
  restore();
  expect(doc.activeElement).toBe(opener);
});
