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
      fetch(`${server.url}/transfer/in`, {
        method: "POST",
        headers: { ...headers, "x-chausar-size": String(file.size) },
      }),
    );
    let sent = start.received;
    for (let tries = 0; sent < file.size;) {
      try {
        const piece = file.slice(sent, sent + PIECE);
        const r = await ask(
          fetch(`${server.url}/transfer/in/${start.id}?offset=${sent}`, {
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
        sent = (await ask(fetch(`${server.url}/transfer/in/${start.id}`, { headers }))).received;
      }
      onProgress(sent);
    }
    return start.id;
  };
}

/** The engine's address for a file it made, to download once. */
export function useDownloadUrl() {
  const server = useCurrentServer();
  return (path: string) => `${server.url}${path}`;
}
