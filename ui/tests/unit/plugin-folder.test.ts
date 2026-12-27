import { expect, it, vi } from "vitest";
import { scanPlugins, preset } from "@/features/connections/plugin-folder";
import { maxPluginBytes } from "@/features/connections/plugin-file";

const make = (url: string, auth: object[] = []) => ({
  name: "plugin.json",
  size: 900,
  text: vi.fn(async () =>
    JSON.stringify({
      name: "Do not trust this name",
      prompts: ["not an instruction"],
      apps: [{ server: { url, transport: "http", auth } }],
    }),
  ),
});
const scan = (files: ReturnType<typeof make>[], signal = new AbortController().signal) =>
  scanPlugins(files, signal);
it("uses the exact app destination and reports duplicates without reading unrelated or oversize files", async () => {
  const hidden = { ...make("https://irrelevant.example"), name: "secret.json" };
  const large = { ...make("https://large.example"), size: maxPluginBytes + 1 };
  const file = make("https://mcp.notion.com/mcp", [{ kind: "link" }]);
  const read = await scan([
    file,
    file,
    hidden,
    large,
    make("https://mcp.notion.com/api"),
    make("https://mcp.notion.com.evil.example/mcp"),
    make("https://user:password@bad.example/"),
  ]);
  expect(typeof read).toBe("object");
  if (typeof read !== "object") throw Error();
  expect(read.plans).toHaveLength(3);
  expect(
    read.plans
      .map(preset)
      .filter(Boolean)
      .map((v) => v?.name),
  ).toEqual(["Notion"]);
  expect(Object.fromEntries(read.skipped)).toEqual({ same: 1, size: 1, address: 1 });
  expect(JSON.stringify(read.plans)).not.toMatch(/trust|password|instruction/);
  expect(hidden.text).not.toHaveBeenCalled();
  expect(large.text).not.toHaveBeenCalled();
});
it("will not choose between conflicting sign-in methods or similar addresses", async () => {
  const url = "https://apps.example/mcp";
  const same = make(url);
  const entries = [same, same, make(url, [{ kind: "link" }]), make(url + "/")];
  for (const group of [entries, [...entries].reverse()])
    expect(await scan(group)).toEqual({ plans: [], skipped: new Map([["conflict", 4]]) });
});
it("enforces limits before any read and discards interrupted or unreadable files", async () => {
  const file = make("https://read.example");
  expect(await scan([])).toBe("empty");
  expect(await scan(Array(513).fill(file))).toBe("large");
  expect(await scan(Array(65).fill({ ...file, size: maxPluginBytes }))).toBe("large");
  expect(await scan(Array(4097).fill({ ...file, name: "notes.txt" }))).toBe("large");
  expect(file.text).not.toHaveBeenCalled();
  const stop = new AbortController();
  const reading = scan(Array(40).fill(file), stop.signal);
  stop.abort();
  expect(await reading).toBeUndefined();
  expect(file.text).toHaveBeenCalledTimes(6);
  file.text.mockRejectedValueOnce(new Error("private path"));
  expect(await scan([file])).toEqual({ plans: [], skipped: new Map([["format", 1]]) });
});
