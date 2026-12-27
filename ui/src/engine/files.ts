/** Bytes in and out. The engine serves files only to a request that carries this device's key. */
import { useEffect, useState } from "react";
import type { Output } from "./ops";

export type StoredFile = Output<"files.get">;
import { EngineError } from "./client";
import { useCurrentServer, useWorkspace } from "./react";
import type { Server } from "./servers";

const headers = (s: Server, workspace: string) => ({
  authorization: `Bearer ${s.token}`,
  "x-chausar-workspace": workspace,
});

async function failed(r: Response): Promise<EngineError> {
  const body = (await r.json().catch(() => null)) as {
    error?: ConstructorParameters<typeof EngineError>[0];
  } | null;
  return new EngineError(body?.error ?? { code: "unavailable", message: "That file could not be moved." });
}

function fileUrl(server: Server, id: string, version?: number | null) {
  return server.url + "/files/" + encodeURIComponent(id) + (version == null ? "" : "?v=" + version);
}

export function useFiles() {
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const read = async (id: string, version?: number | null): Promise<Blob> => {
    const r = await fetch(fileUrl(server, id, version), { headers: headers(server, workspace) });
    if (!r.ok) throw await failed(r);
    return r.blob();
  };
  return {
    /** Never replaces a file: a taken name gets a number, as it would in Finder. */
    async upload(file: File, folder = "Attachments", ownerDraft = false): Promise<StoredFile> {
      const dot = file.name.lastIndexOf(".");
      const [stem, ext] = dot > 0 ? [file.name.slice(0, dot), file.name.slice(dot)] : [file.name, ""];
      for (let n = 1; ; n++) {
        const path = `${folder}/${stem}${n > 1 ? ` ${n}` : ""}${ext}`;
        const guard = ownerDraft ? "&owner_draft=true" : "";
        const r = await fetch(
          `${server.url}/files?expect_version=0&path=${encodeURIComponent(path)}${guard}`,
          {
            method: "POST",
            headers: {
              ...headers(server, workspace),
              "content-type": file.type || "application/octet-stream",
            },
            body: file,
          },
        );
        if (r.ok) {
          const [one] = ((await r.json()) as { ok: StoredFile[] }).ok;
          if (one) return one;
        }
        const e = await failed(r);
        if (e.code !== "conflict" || n > 50) throw e;
      }
    },
    fetch: read,
    async save(id: string, name: string, version?: number | null) {
      const url = URL.createObjectURL(await read(id, version));
      const a = Object.assign(document.createElement("a"), { href: url, download: name });
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    },
  };
}

/** A local address for showing a stored file in `<img>`, `<video>` or `<iframe>`. */
export function useFileUrl(
  id: string | null,
  version?: number | null,
): { url: string | null; error: boolean } {
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const key = JSON.stringify([server.id, workspace, id, version]);
  const [state, setState] = useState<{ key: string; url: string | null; error: boolean } | null>(null);
  useEffect(() => {
    if (!id) return;
    const stop = new AbortController();
    let made: string | null = null;
    fetch(fileUrl(server, id, version), {
      headers: headers(server, workspace),
      signal: stop.signal,
    })
      .then(async (r) => {
        if (!r.ok) throw await failed(r);
        const data = await r.blob();
        if (stop.signal.aborted) return;
        made = URL.createObjectURL(data);
        setState({ key, url: made, error: false });
      })
      .catch(() => {
        if (!stop.signal.aborted) setState({ key, url: null, error: true });
      });
    return () => {
      stop.abort();
      if (made) URL.revokeObjectURL(made);
    };
  }, [id, server, workspace, key, version]);
  return state && state.key === key ? state : { url: null, error: false };
}
