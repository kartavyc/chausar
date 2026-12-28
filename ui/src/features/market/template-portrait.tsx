import { useMemo } from "react";
import { pictureUrl, side } from "@/features/agents/portrait-pixels";
import { t } from "@/i18n";

export const portraitFile = "portrait.rgba";

// Use the immutable package bytes at each review, never a live agent or an image URL.
// No picture is a normal legacy template. A picture we cannot display blocks consent.
export function useTemplatePortrait(kind: string | undefined, files: unknown, expected = false) {
  const pixels =
    kind === "agent" ? (files as Record<string, unknown> | undefined)?.[portraitFile] : undefined;
  return useMemo(() => {
    if (pixels === undefined && !expected) return undefined;
    if (typeof pixels !== "string" || pixels.length !== side * side * 8) return null;
    let visible = false;
    for (let i = 6; i < pixels.length; i += 8) {
      if (pixels.slice(i, i + 2) !== "00") {
        visible = true;
        break;
      }
    }
    if (!visible) return null;
    try {
      return pictureUrl(pixels);
    } catch {
      return null;
    }
  }, [pixels, expected]);
}

export function TemplatePortrait({ src }: { src: string | null | undefined }) {
  if (src === undefined) return null;
  if (!src) return <p role="alert">{t("Could not show the agent picture. Review the files again.")}</p>;
  return (
    <figure className="flex items-center gap-3">
      <img src={src} width={side} height={side} alt={t("Agent picture")} className="shrink-0 bg-wash" />
      <figcaption className="text-sm text-fg2">{t("This picture is included with the agent.")}</figcaption>
    </figure>
  );
}
