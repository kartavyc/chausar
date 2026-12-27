import { expect, it } from "vitest";
import { googleMeetLink, meetRoom } from "@/features/chat/meeting-link";

const url = "https://meet.google.com/abc-defg-hij";

it("recognises a single complete Meet invitation and preserves its query for review", () => {
  const query = url + "?authuser=3&hs=122";
  expect(googleMeetLink("Please join (" + query + ").")).toBe(query);
  expect(googleMeetLink("आमंत्रण " + url + "।")).toBe(url);
  expect(googleMeetLink("[room](" + url + ")\n" + url)).toBe(url);
  expect(googleMeetLink(url + " https://meet.google.com/abc-defg-xyz")).toBeUndefined();
});

it("rejects misleading, partial, nested and overlong invitations", () => {
  for (const candidate of [
    url.replace("https:", "http:"),
    url.replace("google.com", "google.com.invalid"),
    url.replace("meet.", "example@meet."),
    url.replace("google.com", "google.com:443"),
    url.slice(0, -1),
    url + "z",
    url + "/other",
    url + "#fragment",
    url + "?x=one#two",
    url + "\\more",
    url + "?x=" + "x".repeat(4096),
    "https://redirect.invalid/?dest=" + url,
  ])
    expect(googleMeetLink(candidate)).toBeUndefined();
});

it("shows aliases of the room together, scoped to this workspace", async () => {
  const original = await meetRoom("one", url);
  expect(await meetRoom("one", url + "/?authuser=2")).toBe(original);
  expect(await meetRoom("two", url)).not.toBe(original);
  expect(await meetRoom("one", url.replace("hij", "abc"))).not.toBe(original);
});
