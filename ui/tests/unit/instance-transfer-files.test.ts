import { afterEach, expect, it, vi } from "vitest";
import { useInstanceTransferFiles } from "@/features/settings/instance-transfer-files";

const origin = "http://127.0.0.1:4567";
const path = "/transfer/out/" + "a".repeat(64);
const zip = new File(["example"], "chausar-transfer.zip", { type: "application/zip" });

vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCurrentServer: () => ({ url: origin, token: "fixture-owner" }),
  useWorkspace: () => ({ id: "fixture-workspace" }),
}));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

it("sends a ZIP directly to the selected server and requires a complete receipt", async () => {
  const fetch = vi
    .fn()
    .mockResolvedValueOnce(Response.json({ ok: { id: "fixture-upload", received: zip.size - 1 } }))
    .mockResolvedValueOnce(Response.json({ ok: { id: "fixture-upload", received: zip.size } }));
  vi.stubGlobal("fetch", fetch);
  vi.stubGlobal("window", { __CHAUSAR__: {} });
  const transfer = useInstanceTransferFiles();
  const { signal } = new AbortController();
  await expect(transfer.upload(zip, signal)).rejects.toThrow("The ZIP could not be uploaded");
  await expect(transfer.upload(zip, signal)).resolves.toBe("fixture-upload");
  expect(fetch).toHaveBeenLastCalledWith(origin + "/transfer/in", {
    method: "POST",
    headers: {
      authorization: "Bearer fixture-owner",
      "x-chausar-workspace": "fixture-workspace",
      "x-chausar-size": String(zip.size),
    },
    body: zip,
    signal,
    credentials: "omit",
    referrerPolicy: "no-referrer",
    redirect: "error",
  });
});

it("saves a joined server ZIP from a local blob and discards bytes after cancellation", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("window", { __CHAUSAR__: {} });
  const link = { click: vi.fn(), href: "", download: "" };
  vi.stubGlobal("document", { createElement: () => link });
  const blob = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:local-fixture");
  const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
  const payload = Promise.withResolvers<Uint8Array>();
  const body = new ReadableStream({
    async start(stream) {
      stream.enqueue(await payload.promise);
      stream.close();
    },
  });
  const headers = { "content-type": "application/zip" };
  const fetch = vi
    .fn()
    .mockResolvedValueOnce(new Response("larger than ZIP", { headers }))
    .mockResolvedValueOnce(new Response(zip, { headers }))
    .mockResolvedValueOnce(new Response(body, { headers }));
  vi.stubGlobal("fetch", fetch);
  const transfer = useInstanceTransferFiles();
  const request = new AbortController();
  await expect(
    transfer.download("/transfer/out/../elsewhere", zip.name, zip.size, request.signal),
  ).rejects.toThrow("Prepare a new ZIP");
  expect(fetch).not.toHaveBeenCalled();
  await expect(transfer.download(path, zip.name, zip.size, request.signal)).rejects.toThrow(
    "Prepare a new ZIP",
  );
  expect(link.click).not.toHaveBeenCalled();
  await transfer.download(path, zip.name, zip.size, request.signal);
  expect(fetch).toHaveBeenCalledWith(origin + path, {
    signal: request.signal,
    cache: "no-store",
    credentials: "omit",
    redirect: "error",
    referrerPolicy: "no-referrer",
  });
  expect(link).toMatchObject({ href: "blob:local-fixture", download: zip.name });
  expect(link.click).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(10_000);
  expect(revoke).toHaveBeenCalledWith(link.href);

  const late = transfer.download(path, zip.name, zip.size, request.signal);
  request.abort();
  payload.resolve(new Uint8Array(await zip.arrayBuffer()));
  await late;
  expect(blob).toHaveBeenCalledTimes(1);
  expect(link.click).toHaveBeenCalledTimes(1);
});
