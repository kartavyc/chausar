import { expect, test } from "vitest";
import { chatLinkDestination } from "@/features/chat/link-destination";

test("trust matches the canonical HTTPS origin and leaves the full destination intact", () => {
  expect(chatLinkDestination("HTTPS://Notes.Example:443/brief?part=2#draft")).toEqual({
    href: "https://notes.example/brief?part=2#draft",
    origin: "https://notes.example",
    review: null,
  });
  for (const host of ["notes.example.other.example", "docs.notes.example", "other.example"]) {
    expect(chatLinkDestination("https://" + host)?.origin).toBe("https://" + host);
  }
});

test.each([
  ["http://notes.example", "http://notes.example", "http"],
  ["https://notes.example:8443", "https://notes.example:8443", "port"],
  ["https://नोट.example", new URL("https://नोट.example").origin, "idn"],
  ["https://" + encodeURI("नोट.example"), new URL("https://नोट.example").origin, "idn"],
  ["https://xn--bcher-kva.example", "https://xn--bcher-kva.example", "idn"],
  ["https://ｎotes.example", "https://notes.example", "idn"],
])("requires a fresh review for %s", (href, origin, review) => {
  expect(chatLinkDestination(href)).toMatchObject({ origin, review });
});

test.each([
  "",
  "javascript:alert(1)",
  "data:text/plain,hello",
  "mailto:desk@notes.example",
  "tel:5550123",
  "file:///tmp/example",
  "blob:https://notes.example/blob",
  "ftp://notes.example",
  "/settings/privacy",
  "//notes.example",
  "/\\notes.example",
  "https:/notes.example",
  "https:///notes.example",
  "https://localhost:444",
  "https://lab.localhost.",
  "https://desk.local",
  "https://git.office.internal",
  "https://intranet",
  "https://127.1",
  "https://0x7f000001",
  "https://2130706433",
  "https://169.254.169.254",
  "https://[::ffff:127.0.0.1]",
  "https://[fd00::1]",
  "https://notes.example@other.example",
  "https://reader:sample@notes.example",
  "https://@notes.example",
  "https://%6eotes.example",
  "https://notes.example\\@other.example",
  "https://notes.\texample",
  "https://notes.example/\u202ehello",
  "https://notes.example.",
  "https://notes.example:65536",
])("blocks %s", (href) => {
  expect(chatLinkDestination(href)).toBeNull();
});

test("blocks the app and engine hosts across port and scheme", () => {
  const appHosts = ["app.example", "workspace.example"];
  expect(chatLinkDestination("https://app.example:444", appHosts)).toBeNull();
  expect(chatLinkDestination("http://workspace.example/pair", appHosts)).toBeNull();
  expect(chatLinkDestination("https://public.example", appHosts)?.review).toBeNull();
});
