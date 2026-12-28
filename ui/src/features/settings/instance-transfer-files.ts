import { EngineError, useCurrentServer, useWorkspace } from "@/engine";
import { engineFetch } from "@/engine/network";
import { t } from "@/i18n";

export const maxZipSize = 8 * 1024 * 1024;

export function useInstanceTransferFiles() {
  const server = useCurrentServer();
  const workspace = useWorkspace().id;

  return {
    async upload(file: File, signal: AbortSignal): Promise<string> {
      const response = await engineFetch(server.url, "/transfer/in", {
        method: "POST",
        headers: {
          authorization: `Bearer ${server.token}`,
          "x-chausar-workspace": workspace,
          "x-chausar-size": String(file.size),
        },
        body: file,
        signal,
        redirect: "error",
      });
      const body = (await response.json().catch(() => null)) as {
        ok?: { id: string; received: number };
        error?: ConstructorParameters<typeof EngineError>[0];
      } | null;
      if (body?.error) throw new EngineError(body.error);
      if (!response.ok || !body?.ok?.id || body.ok.received !== file.size)
        throw new EngineError({
          code: "unavailable",
          message: t("The ZIP could not be uploaded. Choose it again."),
        });
      return body.ok.id;
    },
    async download(path: string, name: string, size: number, signal: AbortSignal) {
      try {
        if (
          !/^\/transfer\/out\/[a-f0-9]{64}$/.test(path) ||
          !Number.isInteger(size) ||
          size <= 0 ||
          size > maxZipSize
        )
          throw new Error("route");
        // Fetch the one-use ZIP from the selected server and save locally. A
        // cross-origin link can navigate the desktop or follow a redirect.
        const response = await engineFetch(server.url, path, {
          signal,
          cache: "no-store",
          credentials: "omit",
          redirect: "error",
          referrerPolicy: "no-referrer",
        });
        const type = "application/zip";
        if (!response.ok || !response.body || response.headers.get("content-type") !== type)
          throw new Error("archive response");
        let received = 0;
        const body = response.body.pipeThrough(
          new TransformStream<Uint8Array, Uint8Array>({
            transform(chunk, stream) {
              received += chunk.byteLength;
              if (received > size) throw new Error("archive size");
              stream.enqueue(chunk);
            },
          }),
        );
        const zip = await new Response(body, { headers: { "content-type": type } }).blob();
        if (zip.size !== size) throw new Error("archive size");
        if (signal.aborted) return;
        const href = URL.createObjectURL(zip);
        setTimeout(() => URL.revokeObjectURL(href), 10_000);
        Object.assign(document.createElement("a"), { href, download: name }).click();
      } catch {
        throw new EngineError({
          code: "unavailable",
          message: t("The download failed. Prepare a new ZIP and try again."),
        });
      }
    },
  };
}
