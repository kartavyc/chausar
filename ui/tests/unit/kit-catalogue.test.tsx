import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { Catalogue } from "../stories/catalogue";
import { dispatch, Document, type Element } from "./fake-dom";

afterEach(() => vi.unstubAllGlobals());

it("composes labelled controls and states with their accessible text", () => {
  const html = renderToStaticMarkup(<Catalogue />);
  const id = html.match(/<label for="([^"]+)"[^>]*>Sample name/)?.[1];
  expect(id).toBeTruthy();
  expect(html).toContain(`id="${id}" aria-describedby="${id}-note"`);
  expect(html).toContain(`id="${id}-note"`);
  expect(html).toContain('aria-label="Open sample dialog"');
  expect(html).toContain('aria-label="Sample steps"');
  expect(html).toMatch(/aria-disabled="true"[^>]*>Continue/);
  expect(html).toMatch(/aria-disabled="true" aria-busy="true"/);
  expect(html).toContain('aria-valuenow="40"');
  for (const words of ["In line", "Working", "Needs you", "Please check", "Done", "Did not work"])
    expect(html).toContain(words);
});

it("updates and resets the local progress fixture", async () => {
  const doc = new Document();
  const view = Object.assign(new EventTarget(), {
    document: doc,
    HTMLIFrameElement: class {},
    setTimeout,
    clearTimeout,
  });
  doc.defaultView = view;
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", view);
  const host = doc.createElement("div");
  doc.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const click = async (name: string) => {
    const button = host.find((el: Element) => el.tagName === "BUTTON" && el.textContent === name)[0]!;
    await act(() => void dispatch(host, button, "click", { button: 0 }));
  };
  try {
    await act(() => root.render(<Catalogue />));
    await click("Add step");
    expect(host.textContent).toContain("3 of 5 sample steps");
    expect(
      host.find((el: Element) => el.getAttribute("role") === "progressbar")[0]?.getAttribute("aria-valuenow"),
    ).toBe("60");
    await click("Reset");
    expect(host.textContent).toContain("2 of 5 sample steps");
  } finally {
    await act(() => root.unmount());
  }
});
