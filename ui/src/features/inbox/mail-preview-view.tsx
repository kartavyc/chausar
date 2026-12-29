import { useState } from "react";
import { t } from "@/i18n";
import { Button, Input } from "@/kit";
import { type MailContent, unreadable } from "./mail-preview";

export function MailPreviewImage({ src, alt }: { src: string; alt: string }) {
  const [failed, setFailed] = useState(false);
  if (failed) return <p role="alert">{unreadable()}</p>;
  return (
    <img
      className="mx-auto max-h-[60dvh] max-w-full object-contain"
      alt={alt}
      src={src}
      onError={() => setFailed(true)}
    />
  );
}

export function MailPreviewView({ content, name }: { content: MailContent; name: string }) {
  if (content.kind === "image") return <MailPreviewImage src={content.src} alt={name} />;
  if (content.kind === "text")
    return (
      <pre
        dir="auto"
        tabIndex={0}
        className="max-h-[55dvh] overflow-auto text-sm wrap-anywhere whitespace-pre-wrap"
      >
        {content.text}
      </pre>
    );
  return <MailTable rows={content.rows} name={name} />;
}

const pageSize = 25;
function MailTable({ rows, name }: { rows: string[][]; name: string }) {
  const [start, setStart] = useState(0);
  const [query, setQuery] = useState("");
  const find = query.toLowerCase().trim();
  const matches = rows
    .map((cells, index) => ({ cells, index }))
    .filter(({ cells }) => !find || cells.some((cell) => cell.toLowerCase().includes(find)));
  const end = Math.min(start + pageSize, matches.length);
  return (
    <div className="space-y-2">
      <Input
        type="search"
        aria-label={t("Find in table")}
        placeholder={t("Find in table")}
        value={query}
        onChange={(event) => {
          setQuery(event.target.value);
          setStart(0);
        }}
      />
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
