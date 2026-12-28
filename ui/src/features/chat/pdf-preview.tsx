import { useEffect, useState } from "react";
import type { Preview } from "@/contracts";
import { type FilePart, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, Waiting } from "@/kit";

// Older engines only return extracted text. Never open the preview link as a PDF document.
type PdfPreviewData = Preview & { pdf_layout?: boolean | null; pdf_png?: string | null };
export type ReadPdfPage = (page: number, signal: AbortSignal) => Promise<Preview>;

export function PdfPreview({
  file,
  preview,
  readPage,
}: {
  file: FilePart;
  preview: PdfPreviewData;
  readPage?: ReadPdfPage;
}) {
  const text = preview.text?.trim();
  const [showImages, setShowImages] = useState(!text);
  const canShowImages = preview.pdf_layout === true && file.version != null;

  return (
    <div className="space-y-3">
      {canShowImages ? (
        <div className="flex flex-wrap gap-2">
          <Button size="sm" aria-pressed={showImages} onClick={() => setShowImages(true)}>
            {t("Page images")}
          </Button>
          <Button size="sm" aria-pressed={!showImages} onClick={() => setShowImages(false)}>
            {t("PDF text")}
          </Button>
        </div>
      ) : (
        <p className="text-sm text-mute">{t("Page images are unavailable on this server.")}</p>
      )}
      {canShowImages && showImages ? (
        <>
          <PageImages file={file} preview={preview} readPage={readPage} />
          {!text && <p className="text-sm text-fg2">{t("There’s no text to preview in this PDF.")}</p>}
        </>
      ) : (
        <PdfText text={text ? preview.text : undefined} truncated={preview.truncated} />
      )}
    </div>
  );
}

function PdfText({ text, truncated }: { text?: string | null; truncated?: boolean }) {
  if (!text) return <p>{t("There’s no text to preview in this PDF.")}</p>;
  return (
    <section>
      <h3 className="mb-3 text-sm text-fg2">{t("Text from the PDF")}</h3>
      {truncated && <p className="mb-2 text-sm text-mute">{t("Only the start of the PDF text is shown.")}</p>}
      <div className="whitespace-pre-wrap wrap-anywhere">
        {text.replace(/^--- Page (\d+) ---$/gm, (_, n: string) => t("Page {n}", { n }))}
      </div>
    </section>
  );
}

export function pdfPageImage(reply: PdfPreviewData, file: FilePart, workspace: string, page: number) {
  const { pdf_png: png, pages } = reply;
  if (
    reply.kind !== "pdf" ||
    reply.file.state !== "live" ||
    reply.file.workspace_id !== workspace ||
    reply.file.id !== file.file_id ||
    file.version == null ||
    file.version > reply.file.version ||
    (file.version === reply.file.version && file.sha256 && file.sha256 !== reply.file.sha256) ||
    typeof pages !== "number" ||
    !Number.isSafeInteger(pages) ||
    pages < page ||
    typeof png !== "string" ||
    png.length > 6 * 1024 * 1024 ||
    !/^iVBORw0KGgo[A-Za-z0-9+/]*={0,2}$/.test(png)
  )
    return null;
  return { src: `data:image/png;base64,${png}`, pages };
}

function PageImages({
  file,
  preview,
  readPage,
}: {
  file: FilePart;
  preview: PdfPreviewData;
  readPage?: ReadPdfPage;
}) {
  const call = useCall();
  const [page, go] = useState(1);
  const [attempt, setAttempt] = useState(0);
  const [total, setTotal] = useState(preview.pages ?? null);
  const [result, setResult] = useState<{
    call: typeof call;
    page: number;
    attempt: number;
    image: ReturnType<typeof pdfPageImage>;
  }>();
  const workspace = preview.file.workspace_id;

  useEffect(() => {
    const cancel = new AbortController();
    const request = {
      id: file.file_id,
      version: file.version,
      pdf_page: page,
      reviewed_sha256: file.sha256,
    };
    const show = (image: ReturnType<typeof pdfPageImage>) => {
      if (cancel.signal.aborted) return;
      if (image) setTotal(image.pages);
      setResult({ call, page, attempt, image });
    };
    const pending = readPage ? readPage(page, cancel.signal) : call("files.preview", request, cancel.signal);
    void pending.then(
      (reply) => show(pdfPageImage(reply, file, workspace, page)),
      () => show(null),
    );
    return () => cancel.abort();
  }, [attempt, call, file, page, readPage, workspace]);

  const current =
    result?.call === call && result.page === page && result.attempt === attempt ? result : undefined;
  const label = total ? t("Page {n} of {total}", { n: page, total }) : t("Page {n}", { n: page });
  return (
    <section className="space-y-3" aria-label={t("Page images")}>
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" disabled={page <= 1} onClick={() => go(page - 1)}>
          {t("Previous page")}
        </Button>
        <p className="text-sm tabular-nums text-fg2" role="status">
          {label}
        </p>
        <Button size="sm" disabled={total == null || page >= total} onClick={() => go(page + 1)}>
          {t("Next page")}
        </Button>
      </div>
      {current === undefined ? (
        <Waiting />
      ) : current.image ? (
        <img
          alt={label}
          src={current.image.src}
          className="mx-auto max-h-[65dvh] max-w-full bg-white object-contain"
          onError={() => setResult({ call, page, attempt, image: null })}
        />
      ) : (
        <div className="space-y-2">
          <p role="alert">{t("This page image is unavailable.")}</p>
          <Button size="sm" onClick={() => setAttempt(attempt + 1)}>
            {t("Try again")}
          </Button>
        </div>
      )}
    </section>
  );
}
