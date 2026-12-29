import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { MailForm } from "@/features/connections/mail-setup";
import { MailPreview, outsideDomain, usableSuggestion } from "@/features/connections/mail-lookup";
import type { Connection } from "@/contracts";
import { prefs } from "@/kit/prefs";

const row: Connection = {
  id: "desk",
  workspace_id: "shop",
  connector: "mail",
  method: "password",
  state: "signing_in",
  label: "Office",
  orphaned: false,
  scopes: [],
  created_at: 1,
  updated_at: 2,
  config: { address: "letters@shop.example", imap_host: "current.shop.example" },
};
afterEach(() => {
  prefs.set({ ...prefs.get(), language: "en" });
});

it("offers lookup only on request with access and keeps manual entry available", () => {
  const lookup = vi.fn();
  const form = (address: string) =>
    renderToStaticMarkup(<MailForm account={{ ...row, config: { address } }} busy={false} lookup={lookup} />);
  for (const address of [
    "office@fastmail.com",
    "mail@outlook.com",
    "x@y@shop.example",
    "x@127.0.0.1",
    "x@localhost",
    "x@home.arpa",
    "x@mail.local",
  ]) {
    expect(form(address)).not.toContain("Find mail servers");
  }
  expect(form("letters@shop.example")).toContain("Mozilla and Google Public DNS");
  expect(form("letters@shop.example")).toContain("Only the domain is shared");
  expect(form("letters@shop.example")).toContain("Find mail servers");
  const manual = renderToStaticMarkup(<MailForm account={row} busy={false} />);
  expect(manual).not.toContain("Find mail servers");
  expect(manual).toContain("current.shop.example");
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(form("letters@shop.example")).toContain("मेल सर्वर खोजें");
  expect(form("letters@shop.example")).toContain("Mozilla और Google Public DNS");
  expect(lookup).not.toHaveBeenCalled();
});

it("reviews the actual servers, source, encryption and third-party warning before applying", () => {
  const result = {
    source: "autoconfig.shop.example",
    imap_host: "imap.shop.example",
    imap_port: 993,
    smtp_host: "notshop.example",
    smtp_port: 587,
  };
  const apply = vi.fn();
  const preview = () =>
    renderToStaticMarkup(<MailPreview domain="shop.example" result={result} apply={apply} />);
  expect(outsideDomain("shop.example", "Shop.Example", "Imap.shop.example")).toBe(false);
  expect(outsideDomain("shop.example", "shop.example.other.example")).toBe(true);
  const html = preview();
  for (const text of [
    "Suggested by autoconfig.shop.example",
    "imap.shop.example · 993 · TLS",
    "notshop.example · 587 · STARTTLS",
    "A server is outside shop.example",
    "Use these servers",
  ])
    expect(html).toContain(text);
  expect(html).not.toContain('type="submit"');
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(preview()).toContain("एक सर्वर shop.example के बाहर है");
  expect(preview()).toContain("ये सर्वर भरें");
  expect(apply).not.toHaveBeenCalled();
});

it("explains the difference between service and delivery records in both languages", () => {
  const domain = "shop.example";
  const incoming = { imap_host: "in.host.example", imap_port: 143 };
  const outgoing = { smtp_host: "out.host.example", smtp_port: 465 };
  const result = (source: string) => ({ source, ...incoming, ...outgoing });
  const preview = (source: string) =>
    renderToStaticMarkup(
      <MailPreview domain={domain} result={result(source)} apply={vi.fn()} dismiss={vi.fn()} />,
    );
  const srv = "srv:shop.example";
  const mx = "mx:provider.example";
  for (const source of [srv, mx]) {
    expect(usableSuggestion(domain, result(source))).toBe(true);
    expect(preview(source)).toContain("Keep my settings");
    expect(preview(source)).toContain("143 · STARTTLS");
    expect(preview(source)).toContain("465 · TLS");
    expect(preview(source)).not.toContain('type="submit"');
  }
  for (const source of [
    "srv:elsewhere.example",
    "mx:",
    "mx:shop.example",
    "mx:host.local",
    "mx:127.1",
    "mx:a@b.example",
    "mx:https://host.example",
  ]) {
    expect(usableSuggestion(domain, result(source))).toBe(false);
  }
  expect(preview(srv)).toContain("public mail records for shop.example");
  expect(preview(mx)).toContain("suggest provider.example");
  expect(preview(mx)).toContain("only filter mail");
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(preview(srv)).toContain("shop.example के सार्वजनिक मेल रिकॉर्ड");
  expect(preview(mx)).toContain("provider.example का संकेत");
  expect(preview(mx)).toContain("मेरी सेटिंग रहने दें");
  expect(preview(mx)).toContain("सिर्फ़ मेल फ़िल्टर");
});
