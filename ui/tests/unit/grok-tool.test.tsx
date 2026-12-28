import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test } from "vitest";
import type { ToolPart } from "@/engine";
import { GrokMediaResult, grokProgress } from "@/features/chat/grok-tool";
import { Parts } from "@/features/chat/parts";
import { told } from "@/features/chat/steps";
import { prefs } from "@/kit/prefs";

const image: ToolPart = {
  type: "tool",
  call: "fixture-image",
  name: "grok.image_gen",
  title: "Generate an image",
  state: "done",
  output: { file_name: "रूप.png" },
};

afterEach(() => prefs.set((previous) => ({ ...previous, language: "en" })));

test("the chat shows the filename with the activity collapsed and preserves search progress as a note", () => {
  const html = renderToStaticMarkup(
    <Parts visual messageId="fixture" parts={[{ type: "note", text: "Grok is searching X." }, image]} />,
  );
  expect(html).toContain("Grok is searching X.");
  expect(html).toContain('aria-expanded="false"');
  expect(html).toContain("File reported by Grok");
  expect(html).toContain("<bdi>रूप.png</bdi>");
  expect(html).not.toMatch(/<(a|img|video|source)\b|\b(?:href|src)=/i);
});

test("media display treats missing, mismatched and unsafe result values as unavailable", () => {
  for (const output of [
    { path: "private.png" },
    { file_name: null },
    { file_name: "../../private.png" },
    { file_name: "file:///private.png" },
    { file_name: "https://example.invalid/private.png" },
    { file_name: "<img src=x>.png" },
    { file_name: "private\u202e.png" },
    { file_name: "private.png?token=fixture" },
    { file_name: "private.mp4" },
  ]) {
    const html = renderToStaticMarkup(<GrokMediaResult step={{ ...image, output }} />);
    expect(html).toContain("Grok did not report a file that can be shown here.");
    expect(html).not.toMatch(/private|fixture|<(a|img|video|source)\b|\b(?:href|src)=/i);
  }
  for (const state of ["failed", "running", "interrupted"] as const) {
    expect(renderToStaticMarkup(<GrokMediaResult step={{ ...image, state }} />)).toBe("");
  }
  expect(renderToStaticMarkup(<GrokMediaResult step={{ ...image, name: "files.read" }} />)).toBe("");
  const video = renderToStaticMarkup(
    <GrokMediaResult step={{ ...image, name: "grok.image_to_video", output: { file_name: "clip.webm" } }} />,
  );
  expect(video).toContain("<bdi>clip.webm</bdi>");
  expect(video).not.toMatch(/<video\b|\bsrc=/);
});

test("localizes Grok activity without treating other notes as search progress", () => {
  prefs.set((previous) => ({ ...previous, language: "hi" }));
  expect(grokProgress("Grok is searching the web.")).toBe("Grok वेब पर खोज रहा है।");
  expect(grokProgress("Grok is searching the web. Additional detail")).toBeUndefined();
  expect(told(image)).toBe("तस्वीर बनाएँ");
  expect(renderToStaticMarkup(<GrokMediaResult step={image} />)).toContain("Grok की बताई फ़ाइल");
});
