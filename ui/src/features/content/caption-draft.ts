import type { CaptionStyle } from "@/contracts";
import { type CaptionLine } from "./caption-edit";
import { MAX_LINES } from "./word-sequence";

export type CaptionDraft = {
  version: number;
  index: number;
  lines: CaptionLine[];
  burn: boolean;
  style: CaptionStyle;
};

// Recovery data is local to the editor's tab. Never accept project IDs, assets,
// tracks, unknown styling fields or permission claims from browser storage.
export function captionDraft(value: unknown): CaptionDraft | null {
  if (!value || typeof value !== "object") return null;
  const { version, index, lines, burn, style } = value as CaptionDraft;
  if (
    !Number.isSafeInteger(version) ||
    version < 1 ||
    !Number.isSafeInteger(index) ||
    index < 0 ||
    !Array.isArray(lines) ||
    index >= Math.max(1, lines.length) ||
    lines.length > MAX_LINES ||
    !lines.every(
      (l) => l && typeof l.start === "string" && typeof l.end === "string" && typeof l.text === "string",
    ) ||
    typeof burn !== "boolean" ||
    !style ||
    typeof style !== "object" ||
    Array.isArray(style) ||
    (style.look !== undefined && !["outline", "boxed", "bold", "brand"].includes(style.look)) ||
    (style.font != null && typeof style.font !== "string") ||
    (style.size != null && (!Number.isFinite(style.size) || style.size < 8 || style.size > 240)) ||
    (style.position != null && !["bottom", "middle", "top"].includes(style.position)) ||
    (style.uppercase !== undefined && typeof style.uppercase !== "boolean")
  )
    return null;
  const { look, size, position, font, uppercase } = style;
  return {
    version,
    index,
    burn,
    style: { look, size, position, font, uppercase },
    lines: lines.map(({ start, end, text }) => ({ start, end, text })),
  };
}
