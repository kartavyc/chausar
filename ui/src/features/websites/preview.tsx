import { engineFetch } from "@/engine/network";
/**
 * The site as a visitor sees it, from a version's own files. The page is read here and shown in a
 * frame that runs nothing: no script, no form, no link leaves. Links inside the site open the page
 * they name; any other link does nothing.
 */
import { useQuery } from "@tanstack/react-query";
import { useRef, useState } from "react";
import type { Lang, SiteView } from "@/contracts";
import { useCurrentServer, useEngine, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Segmented, Select, Waiting } from "@/kit";
import { type Held, langName, listingName } from "./types";

type Width = "computer" | "phone";

/** `path` relative to `dir`, as a path inside the site, or null when it leaves the site. */
function inside(dir: string, href: string): string | null {
  if (/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith("//") || href.startsWith("#")) return null;
  const u = new URL(href, `https://site.invalid/${dir}`);
  return u.host === "site.invalid" ? decodeURIComponent(u.pathname.slice(1)) || "index.html" : null;
}

const dataUrl = (b: Blob) =>
  new Promise<string>((done, fail) => {
    const r = new FileReader();
    r.onload = () => done(String(r.result));
    r.onerror = () => fail(r.error);
    r.readAsDataURL(b);
  });

/** One page made whole: its stylesheet inlined and its pictures as local addresses, scripts gone. */
async function whole(origin: string, base: string, file: string, signal: AbortSignal): Promise<string> {
  const get = async (p: string) => {
    const r = await engineFetch(origin, base + p, { signal });
    if (!r.ok) throw new Error(String(r.status));
    return r;
  };
  const doc = new DOMParser().parseFromString(await (await get(file)).text(), "text/html");
  const dir = file.includes("/") ? file.slice(0, file.lastIndexOf("/") + 1) : "";
  for (const l of Array.from(doc.querySelectorAll('link[rel="stylesheet"]'))) {
    const p = inside(dir, l.getAttribute("href") ?? "");
    const style = doc.createElement("style");
    if (p) style.textContent = await (await get(p)).text();
    l.replaceWith(style);
  }
  for (const s of Array.from(doc.querySelectorAll("script, source, link[rel=preload], meta[http-equiv]"))) {
    if (s.getAttribute("type") !== "application/ld+json") s.remove();
  }
  for (const img of Array.from(doc.querySelectorAll("img"))) {
    img.removeAttribute("srcset");
    img.removeAttribute("sizes");
    img.removeAttribute("loading");
    const p = inside(dir, img.getAttribute("src") ?? "");
    if (!p) {
      img.removeAttribute("src");
      continue;
    }
    // As data, so nothing is left to free when the page is forgotten.
    img.setAttribute("src", await dataUrl(await (await get(p)).blob()));
  }
  return `<!doctype html>${doc.documentElement.outerHTML}`;
}

export function Preview({ v, n, onLatest }: { v: SiteView; n: number | null; onLatest: () => void }) {
  const server = useCurrentServer();
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const langs: Lang[] = v.site.body.languages?.length ? v.site.body.languages : ["en"];
  const [lang, setLang] = useState<Lang>(langs[0]!);
  const [page, setPage] = useState("index.html");
  const [width, setWidth] = useState<Width>("computer");
  const frame = useRef<HTMLIFrameElement>(null);
  const want = n ?? v.latest?.n ?? null;
  // A link to the version's files lasts two hours; a new build asks for a new one.
  const link = useQuery({
    queryKey: ["sites.preview", workspace, v.site.id, want, v.latest?.id],
    queryFn: () => engine.call("sites.preview", { site_id: v.site.id, n: want }, { workspace }),
    enabled: want !== null,
    staleTime: 90 * 60_000,
    refetchOnWindowFocus: false,
  });
  const file = lang === langs[0] ? page : `${lang}/${page}`;
  const shown = useQuery({
    queryKey: ["sites.preview.page", link.data?.path, file],
    queryFn: ({ signal }) => whole(server.url, link.data!.path, file, signal),
    enabled: !!link.data,
    staleTime: 60 * 60_000,
    gcTime: 5 * 60_000,
    refetchOnWindowFocus: false,
    retry: false,
  });
  const html = shown.data ?? null;
  const failed = link.isError || shown.isError;

  /** Links inside the site open their page here; nothing else is followed. */
  function follow() {
    const d = frame.current?.contentDocument;
    if (!d) return;
    d.addEventListener("click", (e) => {
      const a = (e.target as Element | null)?.closest?.("a");
      if (!a) return;
      e.preventDefault();
      const href = a.getAttribute("href") ?? "";
      if (href.startsWith("#")) {
        d.getElementById(href.slice(1))?.scrollIntoView();
        return;
      }
      const dir = file.includes("/") ? file.slice(0, file.lastIndexOf("/") + 1) : "";
      const p = inside(dir, href);
      if (!p) return;
      const other = langs.find((l) => l !== langs[0] && p.startsWith(`${l}/`));
      setLang(other ?? langs[0]!);
      setPage(other ? p.slice(other.length + 1) : p);
    });
    d.addEventListener("submit", (e) => e.preventDefault());
  }

  const held = new Set((v.held as Held[]).map((h) => h.id));
  const listings = (v.site.body.listings ?? []).filter((l) => l.id && !held.has(l.id));
  const pages = [
    { value: "index.html", label: t("Home") },
    ...(listings.length ? [{ value: "listings.html", label: t("All listings") }] : []),
    ...listings.map((l) => ({ value: `listings/${l.id}.html`, label: listingName(l) })),
    { value: "contact.html", label: t("Contact") },
    { value: "privacy.html", label: t("Privacy") },
  ];
  const current = pages.find((p) => p.value === page)?.label ?? page;

  return (
    <section
      aria-label={t("The website")}
      className="flex min-h-0 flex-col bg-inner narrow:h-[75vh] narrow:shrink-0"
    >
      <div className="flex flex-wrap items-center gap-2 border-b border-line bg-surface px-4 py-2">
        <Select
          label={t("Page")}
          value={page}
          onChange={setPage}
          options={pages}
          className="w-56 narrow:w-full"
        />
        {langs.length > 1 && (
          <Segmented
            label={t("Language")}
            value={lang}
            onChange={setLang}
            options={langs.map((l) => ({ value: l, label: langName(l) }))}
          />
        )}
        <Segmented
          label={t("Seen on")}
          value={width}
          onChange={setWidth}
          options={[
            { value: "computer", label: t("Computer") },
            { value: "phone", label: t("Phone") },
          ]}
        />
        {n !== null && n !== v.latest?.n && (
          <span className="flex items-center gap-2 text-sm text-fg2">
            {t("Version {n}", { n })}
            <Button size="sm" kind="ghost" onClick={onLatest}>
              {t("Show the newest")}
            </Button>
          </span>
        )}
      </div>
      <div className="flex min-h-0 flex-1 justify-center overflow-auto p-4 narrow:p-2">
        {want === null ? (
          <p className="self-center text-center text-fg2">{t("Build the site to see it here.")}</p>
        ) : failed ? (
          <ErrorNote
            className="self-center"
            error={{ message: t("The page could not be shown."), recovery: t("Build the site again.") }}
            onRetry={() => void (link.isError ? link.refetch() : shown.refetch())}
          />
        ) : !html ? (
          <Waiting rows={6} className="w-full max-w-3xl" />
        ) : (
          <iframe
            ref={frame}
            title={t("The website, {page}, as a visitor sees it", { page: current })}
            sandbox="allow-same-origin"
            srcDoc={html}
            onLoad={follow}
            className={
              width === "phone"
                ? "h-full min-h-[40rem] narrow:min-h-0 w-[390px] max-w-full shrink-0 rounded-lg border border-line bg-white"
                : "h-full min-h-[40rem] narrow:min-h-0 w-full rounded-lg border border-line bg-white"
            }
          />
        )}
      </div>
    </section>
  );
}
