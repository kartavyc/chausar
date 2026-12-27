import { engineFetch, privateOnly } from "@/engine/network";
/** A workspace file goes to the engine in pieces, and a broken connection goes on from what arrived. */
import { EngineError, useCurrentServer, useWorkspace } from "@/engine";

const PIECE = 8 << 20;

type Answer = {
  ok?: { id: string; received: number; size?: number; done?: boolean };
  error?: ConstructorParameters<typeof EngineError>[0];
};

export function useSendFile() {
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const headers = { authorization: `Bearer ${server.token}`, "x-chausar-workspace": workspace };
  const ask = async (r: Promise<Response>) => {
    const body = (await (await r).json().catch(() => null)) as Answer | null;
    if (!body?.ok)
      throw new EngineError(body?.error ?? { code: "unavailable", message: "The file could not be sent." });
    return body.ok;
  };
  return async (file: File, onProgress: (sent: number) => void): Promise<string> => {
    const start = await ask(
      engineFetch(server.url, "/transfer/in", {
        method: "POST",
        headers: { ...headers, "x-chausar-size": String(file.size) },
      }),
    );
    let sent = start.received;
    for (let tries = 0; sent < file.size;) {
      try {
        const piece = file.slice(sent, sent + PIECE);
        const r = await ask(
          engineFetch(server.url, `/transfer/in/${start.id}?offset=${sent}`, {
            method: "PUT",
            headers,
            body: piece,
          }),
        );
        sent = r.received;
        tries = 0;
      } catch (e) {
        if (++tries > 5) throw e;
        await new Promise((ok) => setTimeout(ok, 1000 * tries));
        sent = (await ask(engineFetch(server.url, `/transfer/in/${start.id}`, { headers }))).received;
      }
      onProgress(sent);
    }
    return start.id;
  };
}

/** A normal download can follow a redirect. In private mode fetch the
 * one-use file without redirects and download from the resulting blob. */
export function useDownload() {
  const server = useCurrentServer();
  return async (path: string, name: string) => {
    if (!path.startsWith("/transfer/out/")) throw new Error("route");
    let href = server.url + path;
    if (privateOnly()) {
      const response = await engineFetch(server.url, path);
      if (!response.ok) throw new Error("download");
      href = URL.createObjectURL(await response.blob());
      setTimeout(() => URL.revokeObjectURL(href), 10_000);
    }
    Object.assign(document.createElement("a"), { href, download: name }).click();
  };
}
