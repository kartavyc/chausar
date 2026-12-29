import type { PaletteTool } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";

/** Descriptions are written for agents too. The first sentence is the part for people. */
export const brief = (about: string) => about.split(/(?<=[.!?])\s/)[0] ?? about;

// Only translate built-in operation names. Connected tools may have user-supplied titles.
export const toolTitle = (tool: PaletteTool) =>
  tool.name.startsWith("content.") ? said(tool.title) : tool.title;

export function toolSummary(tool: PaletteTool) {
  if (tool.name === "content.generate") return t("Make a picture, video, voiceover or 3D model.");
  if (tool.name === "content.transcribe") return t("Turn speech in a recording into captions.");
  return brief(tool.about);
}
