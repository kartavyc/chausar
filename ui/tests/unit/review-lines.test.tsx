import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { dispatch, Document } from "./fake-dom";
import { prefs } from "@/kit/prefs";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { linesAt, matchesSidecar, reviewLines, reviewStops } from "@/features/content/review-lines";
import { Moments, Wording } from "@/features/content/review-moments";
import type { Timeline } from "@/features/content/video-time";

const cues = [
  { start_ms: 250, end_ms: 500, text: "चाय & Coffee" },
  { start_ms: 500, end_ms: 1501, text: "₹५४९ <आज>" },
];
const timeline: Timeline = {
  width: 540,
  height: 960,
  tracks: [
    { id: "source", kind: "video", clips: [{ id: "shot", asset_id: "source-99", duration_ms: 1800 }] },
    { id: "overlay", kind: "text", clips: [{ id: "title", text: "Open 10 am", duration_ms: 750 }] },
  ],
  captions: { burn_in: false, cues },
};
const lines = reviewLines(timeline, new Map());

it("finds mixed-script numbers in titles and subtitles, never in a source id", () => {
  expect(reviewStops(lines, 1800)).toEqual({ first: 375, numbers: [375, 1000], ending: 1799 });
  expect(linesAt(lines, 499)).toMatchObject([
    { kind: "title", track: { id: "overlay" }, clip: { id: "title" } },
    { kind: "caption", index: 0 },
  ]);
  expect(linesAt(lines, 500)).toMatchObject([{ kind: "title" }, { kind: "caption", index: 1 }]);
  expect(linesAt(lines, 750)).toEqual([{ ...cues[1], kind: "caption", index: 1 }]);
  expect(linesAt(lines, 1501)).toEqual([]);
});

it("keeps the first spoken words in view under a long opening title", () => {
  const opening = reviewLines(
    {
      ...timeline,
      tracks: [{ id: "text", kind: "text", clips: [{ text: "Sunday tea", duration_ms: 2200 }] }],
    },
    new Map(),
  );
  const { first } = reviewStops(opening, 2200);
  expect(linesAt(opening, first!)).toMatchObject([{ kind: "title" }, { kind: "caption", index: 0 }]);
});

it("compares at shared times, including removed lines and the longer ending", () => {
  const previous = reviewLines(
    { ...timeline, captions: { burn_in: true, cues: [{ start_ms: 1900, end_ms: 2300, text: "₹499" }] } },
    new Map(),
  );
  expect(reviewStops([...lines, ...previous], 2300)).toMatchObject({
    numbers: [375, 1000, 2100],
    ending: 2299,
  });
  expect(linesAt(lines, 2100)).toEqual([]);
  expect(linesAt(previous, 2100)[0]?.text).toBe("₹499");
});

it("keeps jumps inside the measured file even with a partial final frame", () => {
  expect(reviewStops(lines, 501)).toEqual({ first: 250, numbers: [250, 500], ending: 500 });
  expect(reviewStops([], 1)).toEqual({ numbers: [], first: undefined, ending: 0 });
  expect(reviewStops(lines, 1).numbers).toEqual([0]);
});

it("compares the matching exported UTF-8 SRT including exact timings and escapes", () => {
  const file =
    "1\n00:00:00,250 --> 00:00:00,500\nचाय &amp; Coffee\n\n2\n00:00:00,500 --> 00:00:01,501\n₹५४९ &lt;आज&gt;\n";
  expect(matchesSidecar(cues, file)).toBe(true);
  for (const bad of [
    file.replace("५४९", "४९९"),
    file.replace("501", "500"),
    file.replace("&amp;", "&"),
    file.slice(0, 34),
    "",
  ]) {
    expect(matchesSidecar(cues, bad)).toBe(false);
  }
});

it("only offers corrections on the editable side, without doing work on display", () => {
  const edit = { title: vi.fn(), caption: vi.fn() };
  const before = renderToStaticMarkup(<Wording at={550} lines={lines} burn={false} />);
  expect(before).toContain("Separate SRT");
  expect(before).not.toContain("<button");
  const after = renderToStaticMarkup(<Wording at={550} lines={lines} burn edit={edit} />);
  expect(after).toContain("Fix this caption");
  expect(after).toContain("Edit title card");
  expect(after).not.toContain("Add opening title");
  const blank = renderToStaticMarkup(<Wording at={0} lines={[]} burn edit={edit} />);
  expect(blank).toContain("Add opening title");
  expect(renderToStaticMarkup(<Moments lines={[]} at={0} total={1000} seek={vi.fn()} />)).not.toContain(
    "Check numbers",
  );
  expect(edit.title).not.toHaveBeenCalled();
  expect(edit.caption).not.toHaveBeenCalled();
});

it("jumps between numbers and opens the exact title and caption using Hindi controls", async () => {
  const page = new Document();
  const language = prefs.get().language;
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  const root = createRoot(page.body as unknown as HTMLElement);
  const edit = { title: vi.fn(), caption: vi.fn() };
  function Review() {
    const [at, seek] = useState(0);
    return (
      <>
        <Moments lines={lines} at={at} total={1800} seek={seek} />
        <Wording lines={lines} at={at} burn={false} edit={edit} />
      </>
    );
  }
  async function click(name: string) {
    const button = page.body.find((e) => e.tagName === "BUTTON" && e.textContent.startsWith(name))[0];
    expect(button, name).toBeDefined();
    await act(() => {
      dispatch(page.body, button!, "click");
    });
  }
  try {
    prefs.set((p) => ({ ...p, language: "hi" }));
    await act(() => root.render(<Review />));
    await click("अंक जाँचें");
    expect(page.body.textContent).toContain(cues[0]!.text);
    await click("अगला अंक");
    expect(page.body.textContent).toContain(cues[1]!.text);
    await click("यह कैप्शन सुधारें");
    expect(edit.caption).toHaveBeenCalledWith(1);
    await click("अंत");
    expect(page.body.textContent).not.toContain(cues[1]!.text);
    await click("पहला फ़्रेम");
    expect(page.body.textContent).toContain("Open 10 am");
    await click("शीर्षक बदलें");
    expect(edit.title).toHaveBeenCalledWith(lines[0]);
  } finally {
    await act(() => root.unmount());
    prefs.set((p) => ({ ...p, language }));
    vi.unstubAllGlobals();
  }
});
