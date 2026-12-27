import { useNarrow } from "@/shell/layout";
import { useReplySide } from "./reply-side";
import { PinReply, type Source } from "../dashboards/pin";
import { Maximize2, PanelRight, X } from "lucide-react";
import {
  createElement,
  use,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { type FilePart, asError, useOp, useFiles } from "@/engine";
import { useFileUrl } from "@/engine/files";
import { canOpen, openPanel } from "@/shell/panel";
import { t } from "@/i18n";
import {
  Button,
  Dialog,
  Sheet as MobileReply,
  IconButton,
  SearchField,
  Table,
  toastError,
  Waiting,
  useShortcut,
} from "@/kit";
import { ViewBody, readView } from "@/kit/view";
import { useMay } from "@/shell/role";

import { usePictureEdit } from "../content/chat-picture";
import { AddQuote } from "./quote-context";
export { AddQuote };

function present(spec: unknown) {
  const view = readView(spec);
  if (view?.type === "stack" && view.items.length > 1) {
    const first = view.items[0];
    if (first?.type === "text" && first.size === "heading") {
      return { name: first.text, view: { ...view, items: view.items.slice(1) }, firstChild: 1 };
    }
  }
  const name =
    view?.type === "chart"
      ? view.series.map((s) => s.label).join(", ")
      : view?.type === "table"
        ? t("Table")
        : undefined;
  return { name, view };
}

/** Keep one copy of the controls, including unfinished form edits, as the page expands. */
export function ChatApp({
  spec,
  source,
  children,
  title,
  unit,
}: ({ spec: unknown; children?: never } | { children: ReactNode; spec?: never }) & {
  title?: string;
  unit?: string;
  source?: Source;
}) {
  const [open, set] = useState(false);
  const side = useReplySide();
  const narrow = useNarrow();
  const dialog = open || side.compact;
  const add = use(AddQuote);
  const [host] = useState(() => document.createElement("div"));
  const inline = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const keepButton = useRef<HTMLButtonElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const [height, size] = useState(0);
  const { name, view, firstChild } = useMemo(() => present(spec), [spec]);
  const label = title || name;
  const alreadyNamed =
    unit &&
    label
      ?.toLocaleLowerCase()
      .split(/[^\p{L}\p{N}%]+/u)
      .includes(unit.toLocaleLowerCase());
  const heading = [label, alreadyNamed ? undefined : unit].filter(Boolean).join(" · ");
  const leaveDialog = () => {
    set(false);
    if (side.compact) side.close();
  };
  const quote = add
    ? (text: string) => {
        add(text);
        leaveDialog();
      }
    : undefined;
  const expand = () => {
    size(inline.current?.offsetHeight ?? 0);
    set(true);
  };
  const dock = () => {
    side.keep?.();
    set(false);
  };
  const back = () => {
    // Reveal the origin before removing the extra row from the virtual scroll range.
    inline.current?.scrollIntoView({ block: "nearest" });
    side.close();
    requestAnimationFrame(() => keepButton.current?.focus({ preventScroll: true }));
  };
  useShortcut("escape", back, !!side.host && !dialog, (e) => {
    const el = e.target instanceof HTMLElement ? e.target : null;
    return (
      !!el?.closest("[data-chat-main], [data-reply-side]") &&
      !el.closest('[role="dialog"],[role="menu"],[role="listbox"]')
    );
  });
  useLayoutEffect(() => {
    if (!dialog && !side.host) inline.current?.appendChild(host);
    if (!dialog && side.host) closeButton.current?.focus({ preventScroll: true });
    return () => host.remove();
  }, [host, dialog, side.host]);
  const pin = source && <PinReply spec={spec} source={source} title={label} />;
  const contents = (
    <QuoteSelection close={leaveDialog}>
      <Host node={host} />
      {pin && <div className="mt-3 empty:hidden">{pin}</div>}
    </QuoteSelection>
  );
  const expansion = (
    <IconButton
      ref={trigger}
      size="sm"
      icon={Maximize2}
      label={t("Expand interactive reply")}
      onClick={expand}
    />
  );
  return (
    <div className="my-3 min-w-0 rounded-lg border border-line bg-surface p-4 narrow:p-3">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <h3 className="min-w-0 text-lg font-semibold wrap-anywhere">{heading || t("Interactive reply")}</h3>
        <div className="ml-auto flex items-center gap-1">
          {side.here ? (
            <Button size="sm" icon={PanelRight} onClick={back}>
              {t("Bring back here")}
            </Button>
          ) : (
            side.keep && (
              <Button ref={keepButton} size="sm" icon={PanelRight} onClick={dock}>
                {t("Keep beside chat")}
              </Button>
            )
          )}
          {!side.here && expansion}
        </div>
      </div>
      <div ref={inline} style={{ minHeight: dialog && !side.here ? height : undefined }} />
      {createPortal(
        <AddQuote value={quote ?? null}>
          {children ?? (
            <ViewBody
              view={view}
              explore={{
                title: label,
                unit,
                expanded: dialog || side.here,
                quote,
                firstChild,
                pin:
                  source && !source.fence
                    ? (slice) => <PinReply source={source} spec={spec} title={label} slice={slice} />
                    : undefined,
              }}
            />
          )}
        </AddQuote>,
        host,
      )}
      {side.here && <p className="text-sm text-mute">{t("Open beside this chat")}</p>}
      {pin && !dialog && !side.here && <div className="mt-3 inline-flex empty:hidden mr-2">{pin}</div>}
      {side.host &&
        !dialog &&
        createPortal(
          <section
            className="flex h-full min-h-0 flex-col"
            data-reply-side=""
            onKeyDown={(e) => {
              // The close button's tooltip can consume Escape before the window
              // shortcut sees it. Nested menus, dialogs and search still go first.
              if (
                e.key !== "Escape" ||
                e.nativeEvent.isComposing ||
                !e.currentTarget.contains(e.target as Node)
              )
                return;
              if (e.defaultPrevented && e.target !== closeButton.current) return;
              e.stopPropagation();
              e.preventDefault();
              back();
            }}
            aria-label={t("Reply beside chat")}
          >
            <div className="flex items-center gap-2 border-b border-line px-4 py-3">
              <h3 className="mr-auto min-w-0 truncate font-semibold" title={heading}>
                {heading || t("Interactive reply")}
              </h3>
              {expansion}
              <IconButton
                size="sm"
                icon={X}
                ref={closeButton}
                label={t("Return reply to chat")}
                onClick={back}
              />
            </div>
            <div className="min-h-0 flex-1 overflow-y-auto p-4">{contents}</div>
          </section>,
          side.host,
        )}
      {dialog && narrow && (
        <MobileReply
          open
          title={heading || t("Interactive reply")}
          onOpenChange={(on) => {
            if (!on) leaveDialog();
          }}
          className="w-full! border-l-0! bg-surface! pt-[env(safe-area-inset-top)] pb-[env(safe-area-inset-bottom)]"
        >
          <div className="flex items-center gap-3 px-4 py-3 border-b border-line">
            <h3 className="font-semibold mr-auto min-w-0 truncate">{heading || t("Interactive reply")}</h3>
            <IconButton icon={X} label={t("Close")} onClick={leaveDialog} plainTip />
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto p-4">{contents}</div>
        </MobileReply>
      )}
      {dialog && !narrow && (
        <Dialog
          open
          onOpenChange={(on) => {
            if (!on) leaveDialog();
          }}
          title={heading || t("Interactive reply")}
          width="lg"
          returnTo={trigger}
          actions={
            !side.here && side.keep ? (
              <Button icon={PanelRight} onClick={dock}>
                {t("Keep beside chat")}
              </Button>
            ) : undefined
          }
        >
          {contents}
        </Dialog>
      )}
    </div>
  );
}

function Host({ node }: { node: HTMLElement }) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    box.current?.appendChild(node);
  }, [node]);
  return <div ref={box} />;
}

export function QuoteSelection({ children, close }: { children: ReactNode; close: () => void }) {
  const add = use(AddQuote);
  const [selection, keep] = useState("");
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const update = () => {
      const s = window.getSelection();
      const root = box.current;
      if (!root || !s || !s.rangeCount || s.isCollapsed) return;
      // A triple click can put the end just outside the last paragraph.
      const range = s.getRangeAt(0).cloneRange();
      if (!range.intersectsNode(root)) return;
      if (!root.contains(range.startContainer)) range.setStart(root, 0);
      if (!root.contains(range.endContainer)) range.setEnd(root, root.childNodes.length);
      keep(range.toString().trim());
    };
    document.addEventListener("selectionchange", update);
    return () => document.removeEventListener("selectionchange", update);
  }, []);
  return (
    <>
      <div ref={box} className="min-w-0 overflow-x-auto">
        {children}
      </div>
      {add && selection && (
        <div className="mt-3 flex items-center gap-2 border-t border-line pt-3">
          <p className="min-w-0 flex-1 truncate text-sm text-fg2">{selection}</p>
          <Button
            size="sm"
            why={selection.length > 4000 && t("Select up to 4,000 characters")}
            onClick={() => {
              add(selection);
              close();
            }}
          >
            {t("Quote in draft")}
          </Button>
        </div>
      )}
    </>
  );
}

/** Read the engine's bounded preview only after a click. Original files still open in Files. */
export function Explore({ file }: { file: FilePart }) {
  const [open, set] = useState(false);
  const may = useMay("files.preview");
  const page = /^text\/html\b/i.test(file.mime) || /\.html?$/i.test(file.name);
  const table = /\.(csv|tsv|xlsx|xls|ods)$/i.test(file.name);
  if (!may || (!page && !table)) return null;
  return (
    <>
      <Button size="sm" onClick={() => set(true)}>
        {page ? t("Read page") : t("Explore table")}
      </Button>
      {open && <AttachmentPreview file={file} close={() => set(false)} />}
    </>
  );
}

/** Pinned messages show the original bytes. Opening today's copy is a separate action. */
export function AttachmentPreview({
  file,
  close,
  onOpenLatest,
  about,
}: {
  file: FilePart;
  close: () => void;
  onOpenLatest?: () => void;
  about?: string;
}) {
  const q = useOp("files.preview", { id: file.file_id, version: file.version });
  const { save } = useFiles();
  const p = q.data;
  const available = !q.error && p?.file.state === "live" && p.file.id === file.file_id;
  const edit = usePictureEdit(file, available && p.kind === "image" ? p.file : undefined, () => {
    close();
    onOpenLatest?.();
  });
  if (edit.review) return edit.review;
  return (
    <Dialog
      open
      title={file.name}
      width="lg"
      onOpenChange={(open) => {
        if (!open) close();
      }}
      about={about ?? (file.version != null ? t("Sent version {n}", { n: file.version }) : undefined)}
      actions={
        available &&
        file.version != null && (
          <>
            {edit.button}
            {canOpen("file") && (
              <Button
                size="sm"
                onClick={() => {
                  close();
                  onOpenLatest?.();
                  openPanel("file", file.file_id);
                }}
              >
                {t("Open latest in Files")}
              </Button>
            )}
            <Button
              size="sm"
              onClick={() =>
                void save(file.file_id, file.name, file.version).catch((e) => toastError(asError(e)))
              }
            >
              {t("Download this version")}
            </Button>
          </>
        )
      }
    >
      {q.isPending ? (
        <Waiting />
      ) : !available ? (
        <p role="alert">{t("This version is unavailable.")}</p>
      ) : (
        <QuoteSelection close={close}>
          {p.truncated && <p className="mb-2 text-sm text-mute">{t("Only the start is shown.")}</p>}
          {p.kind === "html" && p.text ? (
            <PageReader html={p.text} />
          ) : p.kind === "table" && p.rows?.length ? (
            <Sheet rows={p.rows} />
          ) : ["image", "audio", "video"].includes(p.kind) ? (
            <Media file={file} kind={p.kind} />
          ) : p.text != null ? (
            <pre className="whitespace-pre-wrap wrap-anywhere text-sm">{p.text}</pre>
          ) : (
            <p>{t("Open the file to see its contents.")}</p>
          )}
        </QuoteSelection>
      )}
    </Dialog>
  );
}

function Media({ file, kind }: { file: FilePart; kind: string }) {
  const { url, error } = useFileUrl(file.file_id, file.version);
  if (error) return <p role="alert">{t("This version is unavailable.")}</p>;
  if (!url) return <Waiting />;
  if (kind === "image") return <img src={url} alt={file.name} className="max-w-full" />;
  // The user's own media attachments do not come with captions.
  // oxlint-disable-next-line jsx-a11y/media-has-caption
  if (kind === "video") return <video controls src={url} className="max-w-full" />;
  // oxlint-disable-next-line jsx-a11y/media-has-caption
  return <audio controls src={url} className="max-w-full" />;
}

function Sheet({ rows }: { rows: string[][] }) {
  const [text, set] = useState("");
  const by = text.trim().toLowerCase();
  const data = useMemo(
    () =>
      rows
        .slice(1)
        .map((cells, i) => ({ id: String(i), cells }))
        .filter((r) => !by || r.cells.some((c) => c.toLowerCase().includes(by))),
    [by, rows],
  );
  const cols = Math.min(
    100,
    rows.reduce((max, r) => Math.max(r.length, max), 0),
  );
  return (
    <div className="space-y-3">
      <SearchField aria-label={t("Filter rows")} placeholder={t("Filter rows")} value={text} onChange={set} />
      {rows.some((r) => r.length > cols) && (
        <p className="text-sm text-mute">{t("Showing the first 100 columns.")}</p>
      )}
      {data.length ? (
        <Table<(typeof data)[number]>
          label={t("File preview")}
          rows={data}
          id={(r) => r.id}
          className="max-h-[50vh]"
          columns={Array.from({ length: cols }, (_, i) => ({
            id: String(i),
            title: rows[0]?.[i] || t("Column {n}", { n: i + 1 }),
            cell: (r) => r.cells[i],
            sort: (r) => r.cells[i],
          }))}
        />
      ) : (
        <p>{by ? t("No matching rows") : t("This table has no data rows.")}</p>
      )}
    </div>
  );
}

const allowed = new Set([
  "h1",
  "h2",
  "h3",
  "h4",
  "p",
  "ul",
  "ol",
  "li",
  "strong",
  "em",
  "b",
  "i",
  "code",
  "pre",
  "table",
  "thead",
  "tbody",
  "tr",
  "td",
  "th",
  "section",
  "article",
  "blockquote",
  "details",
  "summary",
  "div",
  "span",
]);
const hidden = new Set([
  "style",
  "script",
  "svg",
  "iframe",
  "object",
  "head",
  "title",
  "template",
  "noscript",
  "form",
  "video",
  "audio",
]);
/** Parse in an inert template. Render only our own elements, with no source attributes or styles. */
export function PageReader({ html }: { html: string }) {
  const body = useMemo(() => {
    const tpl = document.createElement("template");
    tpl.innerHTML = html;
    let count = 0;
    const read = (n: Node, depth = 0): ReactNode => {
      if (++count > 8000 || depth > 32) return null;
      if (n.nodeType === Node.TEXT_NODE) return n.textContent;
      if (n.nodeType !== Node.ELEMENT_NODE) return null;
      const tag = (n as Element).localName.toLowerCase();
      if (hidden.has(tag)) return null;
      if (tag === "br") return <br key={count} />;
      const key = count;
      const children = Array.from(n.childNodes, (c) => read(c, depth + 1));
      return allowed.has(tag) ? createElement(tag, { key }, children) : children;
    };
    return Array.from(tpl.content.childNodes, (n) => read(n));
  }, [html]);
  return (
    <>
      <p className="mb-3 text-sm text-fg2">{t("Reading mode hides scripts, forms and outside content.")}</p>
      <div className="space-y-3 wrap-anywhere [&_h1]:text-xl [&_h1]:font-semibold [&_h2]:text-lg [&_summary]:cursor-pointer [&_td]:border [&_td]:border-line [&_td]:p-2 [&_th]:p-2 [&_ul]:list-inside [&_ul]:list-disc">
        {body}
      </div>
    </>
  );
}
