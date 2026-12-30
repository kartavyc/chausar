import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { t } from "@/i18n";
import { Button, Input, Select } from "@/kit";
import { type MailContent, unreadable } from "./mail-preview";

export function MailPreviewImage({ src, alt }: { src: string; alt: string }) {
  const [failed, setFailed] = useState(false);
  const [zoom, setZoom] = useState(1);
  if (failed) return <p role="alert">{unreadable()}</p>;
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center justify-center gap-2">
        <Button size="sm" disabled={zoom === 1} onClick={() => setZoom(zoom - 0.5)}>
          {t("Zoom out")}
        </Button>
        <span role="status" className="text-sm tabular-nums">
          {zoom * 100}%
        </span>
        <Button size="sm" disabled={zoom === 3} onClick={() => setZoom(zoom + 0.5)}>
          {t("Zoom in")}
        </Button>
      </div>
      <div tabIndex={0} aria-label={alt} className="max-h-[55dvh] overflow-auto">
        <img
          className="mx-auto max-h-[8192px] max-w-none object-contain"
          style={{ width: zoom * 100 + "%" }}
          alt={alt}
          src={src}
          onError={() => setFailed(true)}
        />
      </div>
    </div>
  );
}

export function MailPreviewView({ content, name }: { content: MailContent; name: string }) {
  if (content.kind === "image") return <MailPreviewImage src={content.src} alt={name} />;
  if (content.kind === "text") return <MailText text={content.text} name={name} />;
  if (content.kind === "workbook") return <Workbook sheets={content.sheets} />;
  return <MailTable rows={content.rows} name={name} />;
}

function MailText({ text, name }: { text: string; name: string }) {
  const [query, setQuery] = useState("");
  const [index, select] = useState(0);
  const mark = useRef<HTMLElement>(null);
  const matches = useMemo(() => {
    const offsets: number[] = [];
    if (query) {
      // The search box is literal, including punctuation in invoice numbers.
      const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
      for (const match of text.matchAll(pattern)) offsets.push(match.index);
    }
    return offsets;
  }, [text, query]);
  const at = matches[index];
  useLayoutEffect(() => {
    mark.current?.scrollIntoView({ block: "center", inline: "nearest" });
  }, [index, query]);
  return (
    <div className="space-y-2">
      <Input
        type="search"
        maxLength={160}
        aria-label={t("Find in text")}
        placeholder={t("Find in text")}
        value={query}
        onChange={(e) => {
          setQuery(e.target.value);
          select(0);
        }}
      />
      {query && (
        <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
          <Button size="sm" disabled={!index} onClick={() => select(index - 1)}>
            {t("Previous")}
          </Button>
          <span role="status">
            {at == null
              ? t("No matches found")
              : t("Match {n} of {total}", { n: index + 1, total: matches.length })}
          </span>
          <Button size="sm" disabled={index + 1 >= matches.length} onClick={() => select(index + 1)}>
            {t("Next")}
          </Button>
        </div>
      )}
      <pre
        dir="auto"
        tabIndex={0}
        aria-label={name}
        className="max-h-[50dvh] overflow-auto text-sm wrap-anywhere whitespace-pre-wrap"
      >
        {at == null ? (
          text
        ) : (
          <>
            {text.slice(0, at)}
            <mark ref={mark}>{text.slice(at, at + query.length)}</mark>
            {text.slice(at + query.length)}
          </>
        )}
      </pre>
    </div>
  );
}

function Workbook({ sheets }: Pick<Extract<MailContent, { kind: "workbook" }>, "sheets">) {
  const [index, setIndex] = useState(0);
  const sheet = sheets[index]!;
  return (
    <div className="space-y-2">
      <div className="flex min-w-0 items-center gap-2">
        <span className="text-sm text-fg2">{t("Sheet")}</span>
        <Select
          label={t("Sheet")}
          className="min-w-0 flex-1"
          value={String(index)}
          options={sheets.map((item, i) => ({ value: String(i), label: item.name }))}
          onChange={(next) => setIndex(Number(next))}
        />
      </div>
      <p className="text-xs text-fg2">
        {t("Numbers and dates may look different without formatting. Formulas are shown as text.")}
      </p>
      {sheet.rows.length ? (
        <MailTable key={index} rows={sheet.rows} name={sheet.name} />
      ) : (
        <p role="status">{t("This sheet is empty.")}</p>
      )}
    </div>
  );
}

const pageSize = 25;
function MailTable({ rows, name }: { rows: string[][]; name: string }) {
  const [start, setStart] = useState(0);
  const [query, setQuery] = useState("");
  const [headers, pin] = useState(false);
  const find = query.toLowerCase().trim();
  const matches = rows
    .map((cells, index) => ({ cells, index }))
    .filter(
      ({ cells, index }) =>
        (!headers || index !== 0) && (!find || cells.some((cell) => cell.toLowerCase().includes(find))),
    );
  const end = Math.min(start + pageSize, matches.length);
  return (
    <div className="space-y-2">
      <Input
        type="search"
        maxLength={160}
        aria-label={t("Find in table")}
        placeholder={t("Find in table")}
        value={query}
        onChange={(event) => {
          setQuery(event.target.value);
          setStart(0);
        }}
      />
      {rows.length > 1 && !!rows[0]?.some(Boolean) && (
        <label className="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            checked={headers}
            onChange={(e) => {
              pin(e.target.checked);
              setStart(0);
            }}
          />
          {t("Keep the first row as headings")}
        </label>
      )}
      <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
        <Button size="sm" disabled={!start} onClick={() => setStart(start - pageSize)}>
          {t("Previous")}
        </Button>
        <span role="status">
          {matches.length
            ? t("Rows {first} to {last} of {total}", { first: start + 1, last: end, total: matches.length })
            : t("No matching rows")}
        </span>
        <Button size="sm" disabled={end >= matches.length} onClick={() => setStart(end)}>
          {t("Next")}
        </Button>
      </div>
      {!!matches.length && (
        <div key={start} className="max-h-[45dvh] overflow-auto rounded-md border border-line" tabIndex={0}>
          <table aria-label={name} className="w-full border-collapse text-left text-sm tabular-nums">
            {headers && (
              <thead className="sticky top-0 z-10 bg-wash">
                <tr>
                  <th scope="col" className="sticky left-0 bg-wash px-2">
                    #
                  </th>
                  {rows[0]!.map((cell, column) => (
                    <th
                      key={column}
                      scope="col"
                      dir="auto"
                      className="max-w-72 min-w-24 border-l border-line px-2 py-1 font-medium"
                    >
                      <div className="max-h-20 overflow-auto wrap-anywhere whitespace-pre-wrap">{cell}</div>
                    </th>
                  ))}
                </tr>
              </thead>
            )}
            <tbody>
              {matches.slice(start, end).map(({ cells, index }) => (
                <tr key={index} className="border-b border-line last:border-0">
                  <th scope="row" className="sticky left-0 bg-wash px-2 py-1 align-top font-normal text-mute">
                    {index + 1}
                  </th>
                  {cells.map((cell, column) => (
                    <td
                      key={column}
                      dir="auto"
                      className="max-w-72 min-w-24 border-l border-line px-2 py-1 align-top wrap-anywhere whitespace-pre-wrap"
                    >
                      {cell}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <p className="text-xs text-mute">
        {t("Cells show the original text. Formulas and links stay inactive.")}
      </p>
    </div>
  );
}
