import { Download, History, Maximize2, Minimize2, Pencil, X } from "lucide-react";
import { useState } from "react";
import type { Preview } from "@/contracts";
import { useAction, useOp, useWorkspace } from "@/engine";
import { useFiles, useFileUrl } from "@/engine/files";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Hunks, lineDiff } from "./diff";
import { KeepButton } from "@/shell/panel-tabs";
import { ClosePanelButton } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { useFileDrafts } from "./drafts";
import { Editor } from "./editor";
import { TablePreview } from "./table";
import { Button, Facts, IconButton, List, Load, Markdown, Row, Section, Time, bytes, toast } from "@/kit";

const editable = (p: Preview) =>
  ["text", "code", "markdown", "html"].includes(p.kind) ||
  (p.kind === "table" && p.file.mime.startsWith("text/"));

/** One file: what it holds, editing for text, and its versions. Used beside the list and as a panel. */
type FileViewProps = {
  id: string;
  panel?: boolean;
  close?: () => void;
  wide?: boolean;
  toggleWidth?: () => void;
};
export function FileView({ id, ...props }: FileViewProps) {
  const { key, entries } = useFileDrafts();
  return <View key={key + id} id={id} {...props} resume={entries.some((d) => d.id === id)} />;
}
function View({ id, panel, close, resume, wide, toggleWidth }: FileViewProps & { resume: boolean }) {
  const can = useCan();
  const workspace = useWorkspace().id;
  const preview = useOp("files.preview", { id });
  const [tab, setTab] = useState<"view" | "edit" | "versions">(resume ? "edit" : "view");
  const files = useFiles();
  const file = preview.data?.file;
  if (
    !can("files.preview") ||
    preview.error ||
    (file && (file.workspace_id !== workspace || file.id !== id || file.state !== "live"))
  )
    return (
      <div className="flex items-start gap-2 p-4">
        <p role="alert" className="flex-1 text-sm text-fg2">
          {t("The file or its access changed. Return to the folder and check again.")}
        </p>
        {close && <IconButton icon={X} label={t("Close")} onClick={close} />}
        {panel && preview.data && <ClosePanelButton />}
      </div>
    );
  return (
    <Load query={preview}>
      {(p) => (
        <div className="flex flex-col">
          <header className="sticky top-0 z-10 flex items-center gap-1 border-b border-line bg-bg px-4 py-2">
            <div className="min-w-0 flex-1">
              <h2 className="truncate font-semibold">{p.file.name}</h2>
              <p className="truncate text-sm text-mute">
                {bytes(p.file.size)} · {t("version {n}", { n: p.file.version })}
              </p>
            </div>
            {editable(p) && can("files.read") && (can("files.write") || resume) && !p.truncated && (
              <IconButton
                icon={Pencil}
                label={t("Edit")}
                pressed={tab === "edit"}
                onClick={() => setTab(tab === "edit" ? "view" : "edit")}
              />
            )}
            <IconButton
              icon={History}
              label={t("Versions")}
              pressed={tab === "versions"}
              onClick={() => setTab(tab === "versions" ? "view" : "versions")}
            />
            <IconButton
              icon={Download}
              label={t("Download")}
              onClick={() => void files.save(p.file.id, p.file.name)}
            />
            {toggleWidth && (
              <IconButton
                className="narrow:hidden"
                icon={wide ? Minimize2 : Maximize2}
                label={wide ? t("Show file list") : t("Expand preview")}
                onClick={toggleWidth}
              />
            )}
            {panel && (
              <>
                <KeepButton name={!preview.error ? p.file.name : null} />
                <ClosePanelButton />
              </>
            )}
            {close && <IconButton icon={X} label={t("Close")} onClick={close} />}
          </header>
          <div className="p-4">
            {tab === "edit" && editable(p) && !p.truncated && can("files.read") ? (
              <Editor p={p} done={() => setTab("view")} />
            ) : tab === "versions" ? (
              <Versions id={p.file.id} current={p.file.version} text={editable(p)} />
            ) : (
              <Shown p={p} />
            )}
          </div>
        </div>
      )}
    </Load>
  );
}

function Shown({ p }: { p: Preview }) {
  const { url } = useFileUrl(["image", "pdf", "audio", "video"].includes(p.kind) ? p.file.id : null);
  const note = p.note && <p className="mb-3 text-sm text-fg2">{said(p.note)}</p>;
  if (p.kind === "binary" && /\.xls$/i.test(p.file.name)) return <TablePreview p={p} />;
  switch (p.kind) {
    case "image":
      return url ? (
        <img src={url} alt={p.file.name} className="max-w-full rounded-md border border-line" />
      ) : null;
    case "pdf":
      return url ? (
        <iframe src={url} title={p.file.name} className="h-[70vh] w-full rounded-md border border-line" />
      ) : null;
    // The owner's own recordings: there are no caption files to attach.
    case "audio":
      // oxlint-disable-next-line jsx-a11y/media-has-caption
      return url ? <audio src={url} controls className="w-full" /> : null;
    case "video":
      // oxlint-disable-next-line jsx-a11y/media-has-caption
      return url ? <video src={url} controls className="w-full rounded-md" /> : null;
    case "markdown":
      return (
        <>
          {note}
          <Markdown text={p.text ?? ""} />
        </>
      );
    case "table":
      return (
        <>
          {note}
          <TablePreview p={p} />
        </>
      );
    case "text":
    case "code":
    case "html":
    case "document":
      return (
        <>
          {note}
          {p.text ? <pre className="whitespace-pre-wrap break-words font-mono text-sm">{p.text}</pre> : null}
          {p.truncated && <p className="mt-2 text-sm text-mute">{t("Only the start is shown.")}</p>}
        </>
      );
    default:
      return (
        <p className="text-fg2">
          {said(p.note) ?? t("This file cannot be shown here. Download it to open it.")}
        </p>
      );
  }
}

function Compare({ id, version, current }: { id: string; version: number; current: number }) {
  const then = useOp("files.read", { id, version });
  const now = useOp("files.read", { id, version: current });
  return (
    <Load query={then}>
      {(a) => (
        <Load query={now}>
          {(b) => {
            const hunks = lineDiff(a.text ?? "", b.text ?? "");
            return hunks ? (
              hunks.length ? (
                <>
                  <p className="mb-2 text-sm text-fg2">
                    {t("Version {a} to now: what was added and removed.", { a: version })}
                  </p>
                  <Hunks hunks={hunks} />
                </>
              ) : (
                <p className="text-fg2">{t("Nothing has changed.")}</p>
              )
            ) : (
              <p className="text-fg2">{t("This file is too long to compare here.")}</p>
            );
          }}
        </Load>
      )}
    </Load>
  );
}

function Versions({ id, current, text }: { id: string; current: number; text: boolean }) {
  const [comparing, setComparing] = useState<number | null>(null);
  const list = useOp("files.versions", { id });
  const restore = useAction("files.restore", { onSuccess: () => toast(t("Earlier version brought back")) });
  return (
    <Section title={t("Versions")}>
      <Load query={list}>
        {(vs) => (
          <List>
            {vs.map((v) => (
              <Row
                key={v.version}
                title={t("Version {n}", { n: v.version })}
                sub={[who(v.by), v.note].filter(Boolean).join(" · ")}
                meta={
                  <>
                    <span className="nums">{bytes(v.size)}</span>
                    <Time at={v.at} />
                  </>
                }
                showActions
                actions={
                  v.version !== current && (
                    <>
                      {text && (
                        <Button
                          size="sm"
                          onClick={() => setComparing(comparing === v.version ? null : v.version)}
                        >
                          {comparing === v.version ? t("Hide changes") : t("Compare with now")}
                        </Button>
                      )}
                      <Button
                        size="sm"
                        busy={restore.isPending && restore.variables?.version === v.version}
                        onClick={() => restore.mutate({ id, version: v.version })}
                      >
                        {t("Bring back")}
                      </Button>
                    </>
                  )
                }
              />
            ))}
          </List>
        )}
      </Load>
      {comparing !== null && (
        <div className="mt-4">
          <Compare id={id} version={comparing} current={current} />
        </div>
      )}
      <Facts
        className="mt-4 text-sm"
        rows={[[t("Kept"), t("Every version is kept until the file is deleted for good.")]]}
      />
    </Section>
  );
}

function who(by: string): string {
  if (by === "owner") return t("You");
  if (by === "outside") return t("Changed outside Chausar");
  if (by.startsWith("agent:")) return t("An agent");
  return by;
}
