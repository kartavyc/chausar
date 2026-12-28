/** Bytes in and out. The engine serves files only to a request that carries this device's key. */
import { useEffect, useState } from "react";
import type { Output } from "./ops";

export type StoredFile = Output<"files.get">;
import { engineFetch, onNetworkChange, privateOnly } from "./network";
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

function filePath(id: string, version?: number | null) {
  return "/files/" + encodeURIComponent(id) + (version == null ? "" : "?v=" + version);
}

async function readLink(server: Server, workspace: string, link: string, signal: AbortSignal) {
  const url = new URL(link, server.url);
  if (
    url.origin !== server.url ||
    !url.pathname.startsWith("/files/") ||
    url.searchParams.get("ws") !== workspace ||
    !["link", "sig", "exp", "v"].every((key) => url.searchParams.get(key))
  )
    throw new EngineError({ code: "not_found", message: "There is no such file." });
  const response = await engineFetch(server.url, url.pathname + url.search, {
    headers: headers(server, workspace),
    cache: "no-store",
    redirect: "error",
    signal,
  });
  if (!response.ok) throw await failed(response);
  return response.blob();
}

function download(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = Object.assign(document.createElement("a"), { href: url, download: name });
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

type Transfer = {
  attempt: { id: string; path?: string };
  expectedAccess?: string;
  signal: AbortSignal;
  report: (loaded: number) => void;
};

// fetch has no upload progress events. Send the same raw body and the same
// bearer and workspace headers, without sending cross-origin cookies.
function trackedPost(url: string, body: File, auth: Record<string, string>, tracking: Transfer) {
  return new Promise<Response>((resolve, reject) => {
    const request = new XMLHttpRequest();
    const { signal, report } = tracking;
    signal.throwIfAborted();
    request.open("POST", url);
    for (const [header, value] of Object.entries(auth)) request.setRequestHeader(header, value);
    request.upload.onprogress = (e) => report(e.loaded);
    request.upload.onload = () => report(body.size);
    const cancel = () => request.abort();
    request.onabort = () => reject(new DOMException("Aborted", "AbortError"));
    request.onerror = () => reject(new TypeError("Failed to fetch"));
    request.onload = () => {
      if (request.status < 200 || request.status > 599) return reject(new TypeError("Failed to fetch"));
      resolve(new Response(request.responseText || null, { status: request.status }));
    };
    // XHR cannot refuse redirects. Stop even a private upload when tightening the policy.
    const stop = onNetworkChange(() => {
      if (privateOnly()) cancel();
    });
    request.onloadend = () => {
      stop();
      signal.removeEventListener("abort", cancel);
    };
    signal.addEventListener("abort", cancel, { once: true });
    request.send(body);
  });
}

export function useFiles() {
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const read = async (id: string, version?: number | null): Promise<Blob> => {
    const r = await engineFetch(server.url, filePath(id, version), { headers: headers(server, workspace) });
    if (!r.ok) throw await failed(r);
    return r.blob();
  };
  return {
    /** Never replaces a file: a taken name gets a number, as it would in Finder. */
    async upload(
      file: File,
      folder = "Attachments",
      ownerDraft = false,
      tracking?: Transfer,
    ): Promise<StoredFile> {
      const dot = file.name.lastIndexOf(".");
      const [stem, ext] = dot > 0 ? [file.name.slice(0, dot), file.name.slice(dot)] : [file.name, ""];
      // Only a definite collision during the first attempt may choose a numbered name.
      // A lost receipt on older engines must not create a second workspace file.
      const retryPath = tracking?.attempt.path;
      for (let n = 1; ; n++) {
        const path = retryPath ?? `${folder}/${stem}${n > 1 ? ` ${n}` : ""}${ext}`;
        const guard = ownerDraft ? "&owner_draft=true" : "";
        const receipt = tracking ? "&upload_id=" + encodeURIComponent(tracking.attempt.id) : "";
        const review =
          tracking?.expectedAccess === undefined
            ? ""
            : "&expected_access=" + encodeURIComponent(tracking.expectedAccess);
        const url = `/files?expect_version=0&path=${encodeURIComponent(path)}${guard}${receipt}${review}`;
        const auth = {
          ...headers(server, workspace),
          "content-type": file.type || "application/octet-stream",
        };
        if (tracking) {
          tracking.attempt.path = path;
          tracking.report(0);
        }
        const r =
          tracking && !privateOnly()
            ? await trackedPost(server.url + url, file, auth, tracking)
            : await engineFetch(server.url, url, {
                method: "POST",
                headers: auth,
                body: file,
                signal: tracking?.signal,
              });
        if (tracking && r.ok) tracking.report(file.size);
        if (r.ok) {
          const [one] = ((await r.json()) as { ok: StoredFile[] }).ok;
          if (one) return one;
        }
        const e = await failed(r);
        if (retryPath || e.code !== "conflict" || n > 50) throw e;
      }
    },
    fetch: read,
    async save(id: string, name: string, version?: number | null) {
      download(await read(id, version), name);
    },
    async saveLink(link: string, name: string, signal: AbortSignal) {
      const blob = await readLink(server, workspace, link, signal);
      signal.throwIfAborted();
      download(blob, name);
    },
  };
}

/** A local address for showing a stored file in `<img>`, `<video>` or `<iframe>`. */
export function useFileUrl(
  id: string | null,
  version?: number | null,
  link?: string,
): { url: string | null; error: boolean } {
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const key = JSON.stringify([server.id, workspace, id, version, link]);
  const [state, setState] = useState<{ key: string; url: string | null; error: boolean } | null>(null);
  useEffect(() => {
    if (!id) return;
    const stop = new AbortController();
    let made: string | null = null;
    const pending =
      link === undefined
        ? engineFetch(server.url, filePath(id, version), {
            headers: headers(server, workspace),
            signal: stop.signal,
          }).then(async (r) => {
            if (!r.ok) throw await failed(r);
            return r.blob();
          })
        : readLink(server, workspace, link, stop.signal);
    pending
      .then((data) => {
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
  }, [id, server, workspace, key, version, link]);
  return state && state.key === key ? state : { url: null, error: false };
}
