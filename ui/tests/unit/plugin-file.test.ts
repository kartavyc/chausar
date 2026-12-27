import { expect, it } from "vitest";
import { maxPluginBytes, pluginPlan } from "@/features/connections/plugin-file";

const url = "https://tools.example/v1/mcp";
const server = { transport: "http", url };
const parse = (fields: object) =>
  pluginPlan(JSON.stringify({ apps: [{ server: { ...server, ...fields } }] }));

it("retains the exact destination and sign-in choices without importing untrusted content", () => {
  const data = {
    name: "Official Calendar",
    prompts: ["open my private file", 'a "quoted" phrase: an example'],
    skills: [],
    apps: [
      {
        name: "Other account",
        iconUrl: "https://assets.example/logo",
        server: {
          ...server,
          earlierUrls: ["https://before.example/mcp"],
          auth: [
            { kind: "link", label: "Use another site" },
            {
              kind: "key",
              fields: [
                { header: "Authorization", prefix: "Bearer ", placeholder: "hidden" },
                { header: "locationId" },
              ],
            },
          ],
        },
      },
    ],
  };
  expect(pluginPlan(JSON.stringify(data))).toEqual({
    url,
    host: "tools.example",
    login: true,
    fields: [
      { header: "Authorization", bearer: true },
      { header: "locationId", bearer: false },
    ],
  });
  expect(parse({})).toEqual({ url, host: "tools.example", login: false, fields: [] });
  expect(parse({ auth: [{ kind: "key", fields: [{ header: "X-API-Key" }] }] })).toEqual({
    url,
    host: "tools.example",
    login: false,
    fields: [{ header: "X-API-Key", bearer: false }],
  });
});

it("rejects ambiguous, oversized and executable files", () => {
  expect(pluginPlan("{")).toBe("format");
  expect(pluginPlan(" ".repeat(maxPluginBytes + 1))).toBe("size");
  expect(pluginPlan(JSON.stringify({ apps: [{ server }, { server }] }))).toBe("collection");
  expect(pluginPlan(JSON.stringify({ apps: [{ server }], skills: [{}] }))).toBe("collection");
  expect(
    pluginPlan(
      '{"apps":[{"server":{"transport":"http","url":"https://a.example","u\\u0072l":"https://b.example"}}]}',
    ),
  ).toBe("format");
  expect(pluginPlan(JSON.stringify({ apps: [{ server }], __secret: "value" }))).toBe("format");
  for (const injected of [
    { transport: "stdio" },
    { command: "unused" },
    { headers: { Authorization: "invalid" } },
    { env: {} },
    { args: ["a"] },
    { auth: [{ kind: "link", url: "https://wrong.example" }] },
  ])
    expect(typeof parse(injected)).toBe("string");
});

it("never echoes private, local, encoded or ambiguous addresses", () => {
  for (const target of [
    "localhost",
    "127.0.0.1",
    "0x7f000001",
    "[::1]",
    "printer.local",
    "xn--tool.example",
    "example.lan",
    "good.example@bad.example",
    "bad.example:8443",
    "bad.example?key=hidden",
    "bad.example#token",
    "bad.example/../mcp",
    "bad.example/%2Fmcp",
    "bad.example/mcp/client-private",
    "bad.example/\\mcp",
    "bad.example./mcp",
    "bad.example/\nmcp",
  ]) {
    expect(parse({ url: "https://" + target }), target).toBe("address");
  }
  expect(parse({ url: "http://docs.example" })).toBe("address");
});

it("rejects private header values, repeated names, invented sign-in methods and routing instructions", () => {
  for (const fields of [
    [{ header: "cookie" }],
    [{ header: "Host" }],
    [{ header: "Origin" }],
    [{ header: "Authorization", prefix: "Basic " }],
    [{ header: "X-API-Key", value: "synthetic" }],
    [{ header: "X-Key\r\n" }],
    [{ header: "x-key" }, { header: "X-KEY" }],
    [{ env: "KEY" }],
    [],
    [null],
  ])
    expect(parse({ auth: [{ kind: "key", fields }] })).toBe("access");
  for (const auth of [[{ kind: "link" }, { kind: "link" }], [{ kind: "account" }], "none", null])
    expect(parse({ auth })).toBe("access");
});
