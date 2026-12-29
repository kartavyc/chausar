import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { Connection } from "@/contracts";
import { MailForm, mailDefaults, mailPreset } from "@/features/connections/mail-setup";
import { draftSenders, senderRevision } from "@/features/inbox/new-email";
import { prefs } from "@/kit/prefs";

const mailbox: Connection = {
  id: "mail-1",
  workspace_id: "desk",
  connector: "mail",
  label: "Desk",
  method: "password",
  state: "ready",
  scopes: [],
  account: { id: "office@fastmail.com", name: "Office", email: "office@fastmail.com" },
  config: {
    imap_host: "127.0.0.1",
    smtp_host: "127.0.0.1",
    imap_port: "4567",
    smtp_port: 5678,
    username: "office",
    extra: "never-show",
  },
  created_at: 1,
  updated_at: 2,
  orphaned: false,
};
afterEach(() => {
  prefs.set({ ...prefs.get(), language: "en" });
});

it("suggests known mail hosts locally only for an exact domain", () => {
  expect(mailPreset(" Office@FastMail.com ")).toEqual({
    imap_host: "imap.fastmail.com",
    smtp_host: "smtp.fastmail.com",
    imap_port: "993",
    smtp_port: "465",
  });
  expect(mailPreset("office@icloud.com")?.smtp_port).toBe("587");
  for (const address of [
    "x@office.example.test",
    "x@gmail.com.invalid",
    "x@custom.gmail.com",
    "x@y@icloud.com",
    "x@outlook.com",
    "x@localhost",
    "@gmail.com",
  ])
    expect(mailPreset(address)).toBeUndefined();
});

it("keeps the actual repair servers, locks the original mailbox and starts with an empty password", () => {
  expect(mailDefaults(mailbox)).toEqual({
    address: "office@fastmail.com",
    username: "office",
    imap_host: "127.0.0.1",
    smtp_host: "127.0.0.1",
    imap_port: "4567",
    smtp_port: "5678",
  });
  const html = renderToStaticMarkup(<MailForm account={mailbox} busy={false} />);
  expect(html).toContain("Use suggested servers for fastmail.com");
  expect(html).toContain('readOnly=""');
  expect(html).not.toContain("never-show");
  expect(html).not.toContain("smtp.fastmail.com");
  prefs.set({ ...prefs.get(), language: "hi" });
  const hi = renderToStaticMarkup(<MailForm account={mailbox} busy={false} />);
  expect(hi).toContain("fastmail.com के सुझाए गए सर्वर भरें");
  expect(hi).toContain("ऐप पासवर्ड");
});

it("limits new drafts to ready personal mailboxes in this workspace and invalidates stale selections", () => {
  const next = { ...mailbox, id: "mail-2" };
  const choices = draftSenders(
    [
      mailbox,
      next,
      { ...mailbox, state: "expired" },
      { ...mailbox, connector: "slack" },
      { ...mailbox, workspace_id: "other" },
      { ...mailbox, orphaned: true },
      { ...mailbox, account: null },
      { ...mailbox, belongs_to: { id: "id", type: "client", title: "Shop" } },
    ],
    "desk",
  );
  expect(choices).toEqual([mailbox, next]);
  for (const changed of [next, { ...mailbox, updated_at: 3 }, { ...mailbox, config: { username: "other" } }])
    expect(senderRevision(changed)).not.toBe(senderRevision(mailbox));
});
