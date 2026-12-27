import { afterEach, expect, it, vi } from "vitest";
import { useFiles } from "@/engine/files";
import { setPrivateOnly } from "@/engine/network";

const server = { url: "https://192.168.1.40", token: "example" };
vi.mock("@/engine/react", () => ({
  useCurrentServer: () => server,
  useWorkspace: () => ({ id: "example-room" }),
}));

afterEach(() => vi.unstubAllGlobals());

it("keeps the upload receipt and workspace but never uses a redirect-following upload in private mode", async () => {
  let choice: string | null = null;
  vi.stubGlobal("window", { __CHAUSAR__: {} });
  vi.stubGlobal("localStorage", {
    getItem: () => choice,
    setItem: (_key: string, value: string) => {
      choice = value;
    },
  });
  const request = vi.fn<typeof fetch>().mockResolvedValueOnce(Response.json({ ok: [{ id: "example" }] }));
  const xhr = vi.fn();
  vi.stubGlobal("fetch", request);
  vi.stubGlobal("XMLHttpRequest", xhr);
  const files = useFiles();
  const file = new File(["example"], "sample.txt");
  const tracking = { attempt: { id: "first" }, signal: new AbortController().signal, report: vi.fn() };
  setPrivateOnly(true);
  await files.upload(file, "Attachments", true, tracking);
  expect(xhr).not.toHaveBeenCalled();
  const [url, options] = request.mock.calls[0]!;
  expect(String(url)).toBe(
    server.url + "/files?expect_version=0&path=Attachments%2Fsample.txt&owner_draft=true&upload_id=first",
  );
  expect(options).toMatchObject({
    redirect: "error",
    headers: { authorization: "Bearer example", "x-chausar-workspace": "example-room" },
    signal: tracking.signal,
    body: file,
  });
  expect(tracking.report).toHaveBeenLastCalledWith(file.size);
  server.url = "https://outside.invalid";
  await expect(files.upload(file, "Attachments", true, tracking)).rejects.toThrow("route");
  await expect(files.fetch("example")).rejects.toThrow("route");
  expect(xhr).not.toHaveBeenCalled();
  expect(request).toHaveBeenCalledTimes(1);
});
