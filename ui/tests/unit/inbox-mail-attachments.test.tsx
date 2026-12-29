import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import {
  AttachmentChoices,
  MailAttachments,
  mailAttachmentBlob,
  mailPdfPage,
} from "@/features/inbox/mail-attachments";

const { call } = vi.hoisted(() => ({ call: vi.fn() }));
vi.mock("@/engine", () => ({
  useCall: () => call,
  useWorkspace: () => ({ id: "workspace" }),
  useHasAll: () => true,
}));

const first = { section: "2", name: "plan.pdf", reference: "first", available: true };
const second = { ...first, section: "3", reference: "second" };

it("renders a lookup button without requesting data when a message opens", () => {
  const html = renderToStaticMarkup(
    <MailAttachments
      threadId="thread"
      message={{
        id: "message",
        meta: { approval_mailbox: "original-login", message_id: "<original@example.test>" },
        attachments: [{ name: "plan.pdf", mime: "application/pdf", size: 20 }],
      }}
    />,
  );
  expect(html).toContain("Look up downloadable attachments");
  expect(call).not.toHaveBeenCalled();
});

it("offers two distinct choices for identical filenames", () => {
  const html = renderToStaticMarkup(<AttachmentChoices choices={[first, second]} choose={() => {}} />);
  expect(html).toContain('aria-label="Download plan.pdf, MIME part 2"');
  expect(html).toContain('aria-label="Download plan.pdf, MIME part 3"');
  expect(html).not.toContain("href=");
});

it("saves the chosen PDF as opaque bytes and rejects a reply for the other section", async () => {
  const pdf = "%PDF-1.4\nsecond\n%%EOF";
  const data = { ...second, base64: btoa(pdf) };
  expect(() => mailAttachmentBlob(first, data)).toThrow("could not be verified");
  const blob = mailAttachmentBlob(second, data);
  expect(blob.type).toBe("application/octet-stream");
  expect(await blob.text()).toBe(pdf);
});

it("offers a sandboxed page only on capable engines and rejects changed bytes and page mismatches", () => {
  const pdf = { ...second, pdf_preview: true, wire_bytes: 42 };
  const page = { page: 1, pages: 2, png: "iVBORw0KGgoAAAA=" };
  const result = { ...second, base64: btoa("%PDF-1.4\nsecond\n%%EOF"), pdf_preview: page };
  const html = renderToStaticMarkup(
    <AttachmentChoices choices={[first, pdf]} choose={() => {}} preview={() => {}} />,
  );
  expect(html).toContain("Preview plan.pdf, MIME part 3");
  expect(html).not.toContain("Preview plan.pdf, MIME part 2");
  expect(mailPdfPage(pdf, result, 1)).toEqual(page);
  expect(() => mailPdfPage(pdf, result, 2)).toThrow();
  expect(() => mailPdfPage(pdf, { ...result, base64: btoa("different") }, 1, result)).toThrow();
  expect(() =>
    mailPdfPage(pdf, { ...result, pdf_preview: { ...page, png: "data:text/html,content" } }, 1),
  ).toThrow();
  expect(() => mailPdfPage({ ...pdf, reference: "changed" }, result, 1)).toThrow();
});
