import { createElement, useMemo, useRef, useState, type ReactNode } from "react";
import type { Preview } from "@/contracts";
import type { FilePart } from "@/engine";
import { useFileUrl } from "@/engine/files";
import { t } from "@/i18n";
import { Button, Code, FileMarkdown, Waiting } from "@/kit";
import { PdfPreview, type ReadPdfPage } from "./pdf-preview";

export function FilePreview({
  file,
  preview,
  result,
}: {
  file: FilePart;
  preview: Preview;
  result?: { mediaLink: string; readPage: ReadPdfPage };
}) {
  const [source, showSource] = useState(false);
  const { kind, text } = preview;
  switch (kind) {
    case "image":
    case "video":
    case "audio":
      return <Media file={file} kind={kind} link={result?.mediaLink} />;
    case "pdf":
      return <PdfPreview file={file} preview={preview} readPage={result?.readPage} />;
    case "html":
    case "markdown":
      if (text == null) break;
      // A small file can still contain thousands of nested quotes or emphasis nodes.
      // Keep pathological input out of the recursive Markdown parser and show the exact text.
      if (
        kind === "markdown" &&
        (text.length > 64 * 1024 || (text.match(/[>*_~[\]]/g)?.length ?? 0) > 2000)
      ) {
        return (
          <>
            <p className="mb-3 text-sm text-fg2">{t("This Markdown file is shown as plain text.")}</p>
            <Code value={text} tall />
          </>
        );
      }
      return (
        <div className="space-y-3">
          <Button size="sm" onClick={() => showSource(!source)}>
            {source ? t("Show preview") : t("Show source")}
          </Button>
          {source ? (
            <Code value={text} tall />
          ) : kind === "html" ? (
            <PageReader html={text} />
          ) : (
            <FileMarkdown text={text} />
          )}
        </div>
      );
    case "code":
      if (text != null) return <Code value={text} tall />;
  }
  return text != null ? (
    <pre className="whitespace-pre-wrap wrap-anywhere text-sm">{text}</pre>
  ) : (
    <p>{t("Open the file to see its contents.")}</p>
  );
}

const rates = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2];

function Media({ file, kind, link }: { file: FilePart; kind: "image" | "video" | "audio"; link?: string }) {
  const { url, error } = useFileUrl(file.file_id, file.version, link);
  const [broken, fail] = useState(false);
  const video = useRef<HTMLVideoElement>(null);
  const [rate, setRate] = useState(1);
  if (error) return <p role="alert">{t("This version is unavailable.")}</p>;
  if (!url) return <Waiting />;
  if (broken) return <p role="alert">{t("This device can’t show this media file.")}</p>;
  const media = { src: url, onError: () => fail(true) };
  if (kind === "image")
    return <img {...media} alt={file.name} className="mx-auto max-h-[55dvh] max-w-full object-contain" />;
  // The user's own media attachments do not come with captions.
  if (kind === "audio")
    // oxlint-disable-next-line jsx-a11y/media-has-caption
    return <audio {...media} aria-label={file.name} controls className="w-full" />;
  return (
    <>
      {/* oxlint-disable-next-line jsx-a11y/media-has-caption */}
      <video
        {...media}
        aria-label={file.name}
        ref={video}
        controls
        playsInline
        className="max-h-[50dvh] w-full rounded-md"
        onRateChange={(e) => setRate(e.currentTarget.playbackRate)}
      />
      <label className="mt-3 flex flex-wrap items-center justify-end gap-2 text-sm text-fg2">
        {t("Playback speed")}
        <select
          aria-label={t("Playback speed")}
          className="h-8 rounded-md border border-line bg-surface px-2 text-fg touch:h-11"
          value={rate}
          onChange={(e) => {
            if (video.current) video.current.playbackRate = Number(e.target.value);
          }}
        >
          {(rates.includes(rate) ? rates : [...rates, rate]).map((speed) => (
            <option key={speed} value={speed}>
              {speed}×
            </option>
          ))}
        </select>
      </label>
    </>
  );
}

const allowed = new Set([
  "h1",
  "h2",
  "h3",
  "h4",
  "p",
  "ul",
  "ol",
  "li",
  "strong",
  "em",
  "b",
  "i",
  "code",
  "pre",
  "table",
  "thead",
  "tbody",
  "tr",
  "td",
  "th",
  "section",
  "article",
  "blockquote",
  "details",
  "summary",
  "div",
  "span",
]);
const hidden = new Set([
  "style",
  "script",
  "svg",
  "iframe",
  "object",
  "head",
  "title",
  "template",
  "noscript",
  "form",
  "video",
  "audio",
]);
/** Template contents stay detached and inert, including their resource URLs. */
export function inertPage(html: string) {
  const template = document.createElement("template");
  template.innerHTML = html;
  return template.content;
}

/** Render only our own elements, with no source attributes or styles. */
export function PageReader({
  html,
  page,
}: { html: string; page?: never } | { html?: never; page: DocumentFragment }) {
  const body = useMemo(() => {
    let count = 0;
    const read = (n: Node, depth = 0): ReactNode => {
      if (++count > 8000 || depth > 32) return null;
      if (n.nodeType === Node.TEXT_NODE) return n.textContent;
      if (n.nodeType !== Node.ELEMENT_NODE) return null;
      const tag = (n as Element).localName.toLowerCase();
      if (hidden.has(tag)) return null;
      if (tag === "br") return <br key={count} />;
      const key = count;
      const children = Array.from(n.childNodes, (c) => read(c, depth + 1));
      return allowed.has(tag) ? createElement(tag, { key }, children) : children;
    };
    return Array.from((page ?? inertPage(html ?? "")).childNodes, (n) => read(n));
  }, [html, page]);
  return (
    <>
      <p className="mb-3 text-sm text-fg2">{t("Reading mode hides scripts, forms and outside content.")}</p>
      <div className="space-y-3 wrap-anywhere [&_h1]:text-xl [&_h1]:font-semibold [&_h2]:text-lg [&_summary]:cursor-pointer [&_td]:border [&_td]:border-line [&_td]:p-2 [&_th]:p-2 [&_ul]:list-inside [&_ul]:list-disc">
        {body}
      </div>
    </>
  );
}
