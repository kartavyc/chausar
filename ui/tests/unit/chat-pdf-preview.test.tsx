import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { File } from "@/contracts";
import type { FilePart } from "@/engine";
import { PdfPreview, pdfPageImage } from "@/features/chat/pdf-preview";

const file: FilePart = {
  type: "file",
  file_id: "file_scan",
  name: "Scan.pdf",
  version: 1,
  sha256: "old-hash",
  mime: "application/pdf",
  size: 100,
};
const latest: File = {
  id: file.file_id,
  workspace_id: "ws_test",
  path: "Scan.pdf",
  name: file.name,
  mime: file.mime,
  size: file.size,
  version: 2,
  sha256: "new-hash",
  by: "owner",
  state: "live",
  created_at: 0,
  updated_at: 0,
};
const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==";
const reply = {
  kind: "pdf",
  file: latest,
  pages: 2,
  pdf_png: png,
  url: "https://preview.invalid/document.pdf",
} as const;

describe("PDF previews in chat", () => {
  it("only uses a PNG data URL from a response for the same file and workspace", () => {
    expect(pdfPageImage(reply, file, latest.workspace_id, 2)).toEqual({
      src: `data:image/png;base64,${png}`,
      pages: 2,
    });
    for (const pdf_png of [reply.url, "data:image/svg+xml,<svg>", 'iVBORw0KGgo" onclick="test', ""]) {
      expect(pdfPageImage({ ...reply, pdf_png }, file, latest.workspace_id, 1)).toBeNull();
    }
    expect(pdfPageImage(reply, file, "ws_other", 1)).toBeNull();
    expect(pdfPageImage(reply, { ...file, file_id: "file_other" }, latest.workspace_id, 1)).toBeNull();
    expect(pdfPageImage(reply, { ...file, version: 2 }, latest.workspace_id, 1)).toBeNull();
    expect(pdfPageImage(reply, file, latest.workspace_id, 3)).toBeNull();
  });

  it("offers readable page text on older engines and keeps markup, links and the source file inert", () => {
    const preview = {
      ...reply,
      pdf_png: undefined,
      text: "--- Page 1 ---\nText with <script>alert(1)</script> and https://preview.invalid/link",
      truncated: true,
    };
    const html = renderToStaticMarkup(<PdfPreview file={file} preview={preview} />);
    expect(html).toContain("Page images are unavailable on this server.");
    expect(html).toContain("Only the start of the PDF text is shown.");
    expect(html).toContain("Page 1");
    expect(html).toContain("&lt;script&gt;");
    expect(html).not.toMatch(/<(a|iframe|object|embed|script|img)\b|document\.pdf/);
    expect(renderToStaticMarkup(<PdfPreview file={file} preview={{ ...preview, text: "" }} />)).toContain(
      "There’s no text to preview in this PDF.",
    );
  });
});
