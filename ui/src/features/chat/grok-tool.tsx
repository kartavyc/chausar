import type { ToolPart } from "@/engine";
import { t } from "@/i18n";

export function grokToolLabel(name?: string) {
  switch (name) {
    case "grok.web_search":
      return t("Search the web");
    case "grok.x_search":
      return t("Search X");
    case "grok.image_gen":
      return t("Generate an image");
    case "grok.image_edit":
      return t("Edit an image");
    case "grok.image_to_video":
    case "grok.reference_to_video":
      return t("Generate a video");
  }
}

export function grokProgress(text: string) {
  switch (text) {
    case "Grok is searching the web.":
      return t("Grok is searching the web.");
    case "Grok is searching X.":
      return t("Grok is searching X.");
  }
}

const isVideo = (name: string) => name === "grok.image_to_video" || name === "grok.reference_to_video";

export const isGrokMedia = (name: string) =>
  name === "grok.image_gen" || name === "grok.image_edit" || isVideo(name);

export function GrokMediaResult({ step }: { step: ToolPart }) {
  if (step.state !== "done" || !isGrokMedia(step.name)) return null;
  const file =
    step.output && typeof step.output === "object" && "file_name" in step.output && step.output.file_name;
  const extension = isVideo(step.name) ? /\.(mp4|webm|mov)$/i : /\.(png|jpe?g|webp|gif|avif)$/i;
  const name =
    typeof file === "string" &&
    file.length <= 160 &&
    file === file.trim() &&
    !/[/\\:%?#<>"|*\p{Cc}\p{Cf}]/u.test(file) &&
    extension.test(file)
      ? file
      : undefined;
  return (
    <p className="my-2 text-sm text-fg2 wrap-anywhere">
      {name ? (
        <>
          {t("File reported by Grok")} · <bdi>{name}</bdi>
        </>
      ) : (
        t("Grok did not report a file that can be shown here.")
      )}
    </p>
  );
}
