import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { AttachmentChoices, MailAttachments, mailAttachmentBlob } from "@/features/inbox/mail-attachments";

const { call } = vi.hoisted(() => ({ call: vi.fn() }));
vi.mock("@/engine", () => ({
  useCall: () => call,
  useWorkspace: () => ({ id: "workspace" }),
  useOperations: () => ({
    data: new Map([
      ["inbox.mail_attachments", {}],
      ["inbox.download_mail_attachment", {}],
    ]),
  }),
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
