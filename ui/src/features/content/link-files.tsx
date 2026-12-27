import { useState } from "react";
import { ChartNoAxesColumn, Check, FilePlus2, Link2, Map as SiteMap, X } from "lucide-react";
import { t } from "@/i18n";
import { Button, cx } from "@/kit";
import { parseSite, type Site } from "./link-analysis";

type Files = Partial<Record<"links" | "pages" | "sitemap", File>>;
export type Report = { site: Site; crawl: boolean };

export function ImportFiles({
  back,
  onReady: open,
}: {
  back?: () => void;
  onReady: (report: Report) => void;
}) {
  const [files, set] = useState<Files>({});
  const [error, fail] = useState("");
  const [working, busy] = useState(false);
  const inputs = [
    {
      id: "pages",
      title: t("Search Console pages"),
      icon: ChartNoAxesColumn,
      accept: ".csv,.tsv",
      hint: t(
        "In Google Search Console, export Search results as CSV. Unzip the download and choose Pages.csv.",
      ),
    },
    {
      id: "sitemap",
      title: t("Sitemap or URL list"),
      icon: SiteMap,
      accept: ".xml,.txt,.csv",
      hint: t("Add a sitemap of individual pages or a text file with one full web address per line."),
    },
    {
      id: "links",
      title: t("Existing links"),
      icon: Link2,
      accept: ".csv,.tsv",
      hint: t(
        "Optional. Add the All Inlinks CSV from Screaming Frog to check which pages already link to your destination.",
      ),
    },
  ] as const;
  function choose(id: keyof Files, file?: File) {
    fail("");
    set((prev) => ({ ...prev, [id]: file }));
  }
  async function review() {
    if (working) return;
    if (Object.values(files).some((f) => f && f.size > 8 * 1024 * 1024)) {
      fail(t("Each file must be 8 MB or smaller."));
      return;
    }
    busy(true);
    fail("");
    try {
      const input = { pages: "", links: "", sitemap: "" };
      for (const { id, title } of inputs) {
        const file = files[id];
        if (!file) continue;
        const data = await file.arrayBuffer();
        const bytes = new Uint8Array(data);
        const encoding =
          bytes[0] === 255 && bytes[1] === 254
            ? "utf-16le"
            : bytes[0] === 254 && bytes[1] === 255
              ? "utf-16be"
              : "utf-8";
        input[id] = new TextDecoder(encoding, { fatal: true }).decode(data);
        if (!input[id].trim()) {
          fail(t("The file for {name} is empty.", { name: title }));
          return;
        }
      }
      let site: Site;
      try {
        site = parseSite(input);
      } catch (e) {
        fail(e instanceof Error ? e.message : t("Check the files and try again."));
        return;
      }
      if (site.pages.length < 2) {
        fail(t("Include at least two different pages on the same website."));
        return;
      }
      open({ site, crawl: !!files.links && site.links.length > 0 });
    } catch {
      fail(t("Couldn’t read the file. Choose a CSV, XML or plain text export."));
    } finally {
      busy(false);
    }
  }
  return (
    <section className="mx-auto max-w-[48rem] space-y-5">
      <div className="space-y-2">
        <h2 className="text-xl font-semibold">{t("Help readers find the right page")}</h2>
        <p className="text-fg2">
          {t(
            "Start with a pages export or a sitemap. Choose where readers should go, then review places to add a link.",
          )}
        </p>
      </div>
      <div className="divide-y divide-line rounded-xl border border-line bg-surface">
        {inputs.map(({ id, title, hint, accept, icon: Icon }) => {
          const file = files[id];
          return (
            <div key={id} className="flex flex-wrap items-center gap-3 p-4 sm:p-5">
              <span
                className={cx(
                  "grid size-10 shrink-0 place-items-center rounded-lg",
                  file ? "bg-accent-soft text-accent-text" : "bg-wash text-fg2",
                )}
              >
                <Icon aria-hidden size={20} />
              </span>
              <div className="min-w-[10rem] flex-1 space-y-1">
                <h3 className="font-medium">{title}</h3>
                <p className="max-w-[31rem] text-sm text-mute">{hint}</p>
                {file && (
                  <p className="flex min-w-0 items-center gap-1.5 text-sm text-accent-text">
                    <Check aria-hidden className="shrink-0" size={14} />
                    <bdi className="wrap-anywhere">{file.name}</bdi>
                  </p>
                )}
              </div>
              <div className="flex w-full items-center gap-1 pl-[3.25rem] sm:w-auto sm:pl-0">
                <label className="relative inline-flex min-h-8 items-center gap-2 rounded-md border border-field px-3 py-1 font-medium hover:bg-hover focus-within:outline-2 focus-within:outline-focus">
                  <FilePlus2 aria-hidden size={15} />
                  {file ? t("Replace file") : t("Choose file")}
                  <input
                    type="file"
                    aria-label={title}
                    accept={accept}
                    disabled={working}
                    className="absolute inset-0 w-full opacity-0"
                    onChange={(e) => {
                      const selected = e.target.files?.[0];
                      if (selected) choose(id, selected);
                      e.target.value = "";
                    }}
                  />
                </label>
                {file && (
                  <Button
                    kind="ghost"
                    disabled={working}
                    aria-label={t("Remove {name}", { name: file.name })}
                    onClick={() => choose(id)}
                  >
                    <X aria-hidden size={15} />
                  </Button>
                )}
              </div>
            </div>
          );
        })}
      </div>
      {error && (
        <p role="alert" className="text-fail">
          {error}
        </p>
      )}
      {back && (
        <p className="text-sm text-fg2">
          {t("Reviewing new files replaces the current plan. Download it first to keep a copy.")}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-3">
        <Button
          kind="primary"
          busy={working}
          disabled={working || (!files.pages && !files.sitemap)}
          onClick={() => void review()}
        >
          {t("Review pages")}
        </Button>
        {back && (
          <Button onClick={back} disabled={working}>
            {t("Return to review")}
          </Button>
        )}
        <p className="text-sm text-mute">
          {t("Files stay on this device. No pages are fetched or changed.")}
        </p>
      </div>
    </section>
  );
}
