import { Download, History as HistoryIcon } from "lucide-react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, List, Load, Row, Section, Time } from "@/kit";
import { go } from "@/shell/router";
import { host } from "./words";

/** Pages the browser went to, newest first. */
export function History() {
  const list = useOp("browser.history", { limit: 200 }, { topics: ["browser_tabs"] });
  return (
    <Section title={t("Pages visited")}>
      <Load query={list} empty={<Empty icon={HistoryIcon} title={t("No pages visited yet")} />}>
        {(all) => (
          <List>
            {all.map((v, n) => (
              <Row key={n} title={v.title || host(v.url)} sub={v.url} meta={<Time at={v.at} />} />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}

const where = (path: string | null) => (path ? path.split("/").slice(0, -1).join("/") : "");

/** Files the browser saved, and where they went. */
export function Downloads() {
  const list = useOp("browser.downloads", { limit: 200 }, { topics: ["browser_downloads", "files"] });
  return (
    <Section title={t("Downloaded files")}>
      <Load query={list} empty={<Empty icon={Download} title={t("Nothing downloaded yet")} />}>
        {(all) => (
          <List>
            {all.map((d) => (
              <Row
                key={d.id}
                title={d.name}
                sub={
                  d.state === "saved" && d.path
                    ? t("Saved in Files, in {folder}", { folder: where(d.path) || t("the top folder") })
                    : d.state === "failed"
                      ? t("The download did not finish.")
                      : t("Downloading.")
                }
                meta={<Time at={d.at} />}
                showActions
                actions={
                  d.file_id &&
                  d.path && (
                    <Button
                      size="sm"
                      onClick={() =>
                        go(`/files?path=${encodeURIComponent(where(d.path ?? null))}&file=${d.file_id}`)
                      }
                    >
                      {t("Open in Files")}
                    </Button>
                  )
                }
              />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}
