/**
 * Files a client sends: read one with a layout, then see every record it would make or change,
 * line by line beside the rows it comes from, before accepting it. Nothing counts until a person
 * accepts; an agent may read a file in, never accept it.
 */
import { type ChangeEvent, useState } from "react";
import type { FieldDef } from "@/contracts";
import { type Output, useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import {
  Button,
  Dialog,
  Empty,
  ErrorNote,
  Field,
  Input,
  Load,
  Page,
  Section,
  Select,
  StateLabel,
  type StateWords,
  Table,
  confirm,
  full,
} from "@/kit";
import { useMay } from "@/shell/role";
import { useQueryValue } from "@/shell/router";
import { useKinds } from "./kinds";
import { Value } from "./value";

type Import = Output<"objects.imports">["imports"][number];
type Line = Output<"objects.import_lines">["lines"][number];
type Outcome = Output<"objects.import_file">;

const WORDS: StateWords = {
  proposed: ["needs", "Waiting for you"],
  accepted: ["done", "Accepted"],
  declined: ["quiet", "Declined"],
};
const PAGE = 100;

export default function ClientFilesScreen() {
  const [id, setId] = useQueryValue("id");
  const [reading, setReading] = useState(false);
  const may = useMay("objects.import_file");
  return (
    <Page
      title={t("Client files")}
      width="full"
      up={{ to: "/records", label: t("Records") }}
      actions={
        <Button
          kind="primary"
          why={!may && t("Your role does not allow reading files into records")}
          onClick={() => setReading(true)}
        >
          {t("Read a file")}
        </Button>
      }
    >
      {id ? <Review id={id} back={() => setId(null)} /> : <Files open={(i) => setId(i)} />}
      {reading && (
        <ReadFile
          close={() => setReading(false)}
          opened={(i) => {
            setReading(false);
            setId(i);
          }}
        />
      )}
    </Page>
  );
}

function Files({ open }: { open: (id: string) => void }) {
  const list = useOp("objects.imports", {}, { topics: ["objects"] });
  return (
    <Load
      query={list}
      isEmpty={(v) => v.imports.length === 0}
      empty={
        <Empty title={t("No client files read in yet")}>
          {t(
            "Read a file a client sent, as a spreadsheet, a CSV or a PDF. You see every record it would make before anything counts.",
          )}
        </Empty>
      }
    >
      {(v) => (
        <Table
          label={t("Client files read in")}
          rows={v.imports}
          id={(r) => r.id}
          onOpen={(r) => open(r.id)}
          columns={[
            { id: "file", title: t("File"), cell: (r) => r.filename ?? t("Untitled") },
            { id: "layout", title: t("Read as"), cell: (r) => r.layout, hide: "narrow" },
            { id: "state", title: t("State"), cell: (r) => <StateLabel state={r.state} words={WORDS} /> },
            { id: "lines", title: t("Records"), align: "right", cell: (r) => r.lines },
            { id: "at", title: t("Read"), cell: (r) => full(r.created_at), hide: "medium" },
          ]}
        />
      )}
    </Load>
  );
}

function ReadFile({ close, opened }: { close: () => void; opened: (id: string) => void }) {
  const layouts = useOp("objects.layouts", {}, { topics: ["objects"] });
  const [file, setFile] = useState<{ name: string; base64: string } | null>(null);
  const [layout, setLayout] = useState("");
  const [set, setSet] = useState<Record<string, string>>({});
  const [out, setOut] = useState<Outcome | null>(null);
  const read = useAction("objects.import_file", {
    quiet: true,
    onSuccess: (r) => (r.state === "proposed" && r.import ? opened(r.import.id) : setOut(r)),
  });
  const usable = (layouts.data?.layouts ?? []).filter(
    (l) => l.state === "proposed" || l.state === "confirmed",
  );
  const chosen = usable.find((l) => l.id === layout);
  const pick = (e: ChangeEvent<HTMLInputElement>) => {
    const f = e.target.files?.[0];
    if (!f) return;
    const r = new FileReader();
    r.onload = () => {
      const url = String(r.result);
      setFile({ name: f.name, base64: url.slice(url.indexOf(",") + 1) });
      setOut(null);
    };
    r.readAsDataURL(f);
  };
  const missing = chosen?.spec.set?.filter((k) => !set[k]?.trim()) ?? [];
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Read a client's file")}
      about={t("Nothing is made yet: you see every record it would make or change first.")}
      width="lg"
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            busy={read.isPending}
            why={
              (!file && t("Choose the file first")) ||
              (!chosen && t("Choose how it is read")) ||
              (missing.length > 0 && t("Fill in what the whole file is about"))
            }
            onClick={() =>
              file &&
              chosen &&
              read.mutate({
                layout: chosen.id,
                source: { base64: file.base64, name: file.name },
                set: Object.fromEntries((chosen.spec.set ?? []).map((k) => [k, set[k]?.trim() ?? ""])),
              })
            }
          >
            {t("Read it")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label={t("The file")} hint={t("A spreadsheet, a CSV or a PDF, as the client sent it.")}>
          <input
            type="file"
            accept=".csv,.tsv,.txt,.xlsx,.xls,.pdf"
            aria-label={t("The file")}
            onChange={pick}
            className="text-sm"
          />
        </Field>
        <Field
          label={t("Read as")}
          hint={
            usable.length === 0
              ? t("No layouts yet. Ask an agent to propose one from a real file.")
              : chosen?.state === "proposed"
                ? t("This layout is not confirmed yet. Accepting the file confirms it.")
                : undefined
          }
        >
          <Select
            value={layout}
            onChange={setLayout}
            placeholder={t("Choose a layout")}
            options={usable.map((l) => ({
              value: l.id,
              label: t("{name}, version {v}", { name: l.name, v: l.version }),
            }))}
          />
        </Field>
        {(chosen?.spec.set ?? []).map((k) => (
          <Field key={k} label={k.replaceAll("_", " ")}>
            <Input value={set[k] ?? ""} onChange={(e) => setSet({ ...set, [k]: e.target.value })} />
          </Field>
        ))}
        {read.error && <ErrorNote error={read.error} />}
        {out && <Said out={out} opened={opened} />}
      </div>
    </Dialog>
  );
}

/** What reading the file came to when it did not become a proposal. */
function Said({ out, opened }: { out: Outcome; opened: (id: string) => void }) {
  if (out.state === "refused")
    return (
      <div role="alert" className="rounded-md border border-line p-3">
        <p className="font-medium">
          {tn(
            out.problem_count,
            "The file is not read in: one problem.",
            "The file is not read in: {n} problems.",
          )}
        </p>
        <ul className="mt-2 max-h-64 list-disc overflow-auto pl-5 text-fg2">
          {out.problems.map((p, i) => (
            <li key={i}>{p.message}</li>
          ))}
        </ul>
        {out.problem_count > out.problems.length && (
          <p className="mt-1 text-mute">{t("The first {n} are shown.", { n: out.problems.length })}</p>
        )}
      </div>
    );
  return (
    <div className="rounded-md border border-line p-3">
      <p>
        {out.state === "waiting"
          ? t("This file was read in before and is waiting for you.")
          : t("This file was taken in before, so nothing was done.")}
      </p>
      {out.import && (
        <Button size="sm" className="mt-2" onClick={() => out.import && opened(out.import.id)}>
          {t("Open it")}
        </Button>
      )}
    </div>
  );
}

function Review({ id, back }: { id: string; back: () => void }) {
  const [offset, setOffset] = useState(0);
  const q = useOp("objects.import_lines", { id, offset, limit: PAGE }, { topics: ["objects"], keep: true });
  const accept = useAction("objects.import_accept");
  const decline = useAction("objects.import_decline");
  const mayDecide = useMay("objects.import_accept");
  const { kinds } = useKinds();
  const head = q.data?.import;
  const starts = useOp(
    "workflows.started_by_file",
    { object_type: head?.type ?? "", created: (head?.creates ?? 0) > 0, updated: (head?.updates ?? 0) > 0 },
    { enabled: head?.state === "proposed" },
  );
  return (
    <Load query={q}>
      {(v) => {
        const imp = v.import;
        const kind = kinds.find((k) => k.name === imp.type);
        const defs = v.fields
          .map((f) => kind?.fields.find((d) => d.key === f.key))
          .filter((d): d is FieldDef => !!d);
        const waiting = imp.state === "proposed";
        return (
          <>
            <Section
              title={imp.filename ?? t("Untitled")}
              aside={<StateLabel state={imp.state} words={WORDS} />}
            >
              <p className="text-fg2">
                {t("Read as {name}, version {v}.", { name: imp.layout, v: imp.version })}{" "}
                {waiting &&
                  imp.layout_state === "proposed" &&
                  t("This layout is not confirmed yet. Accepting the file confirms it.")}
              </p>
              <p className="mt-1 text-fg2">
                {[
                  tn(imp.creates, "One new record", "{n} new records"),
                  tn(imp.updates, "one change to a record on file", "{n} changes to records on file"),
                  imp.skipped > 0 &&
                    tn(imp.skipped, "one row already on file left out", "{n} rows already on file left out"),
                ]
                  .filter(Boolean)
                  .join(", ")}
              </p>
              <Notes imp={imp} />
              {waiting && (
                <div className="mt-4 flex flex-wrap gap-2">
                  <Button
                    kind="primary"
                    busy={accept.isPending}
                    why={!mayDecide && t("Your role does not allow accepting files")}
                    onClick={() =>
                      void confirm({
                        title: tn(imp.lines, "Accept one record?", "Accept {n} records?"),
                        about: (
                          <>
                            <p>
                              {t("They count from now on. Each keeps the file and the rows it came from.")}
                            </p>
                            <Starts list={starts.data} />
                          </>
                        ),
                        action: t("Accept"),
                      }).then((ok) => ok && accept.mutate({ id: imp.id, seen: imp.digest }))
                    }
                  >
                    {tn(imp.lines, "Accept one record", "Accept {n} records")}
                  </Button>
                  <Button
                    busy={decline.isPending}
                    why={!mayDecide && t("Your role does not allow accepting files")}
                    onClick={() => decline.mutate({ id: imp.id })}
                  >
                    {t("Decline")}
                  </Button>
                  <Button kind="ghost" onClick={back}>
                    {t("Back to the list")}
                  </Button>
                </div>
              )}
              {accept.error && <ErrorNote className="mt-3" error={accept.error} />}
            </Section>
            <Section
              title={t("What it becomes")}
              aside={
                v.total > PAGE && (
                  <>
                    <span>
                      {t("{from} to {to} of {n}", {
                        from: offset + 1,
                        to: Math.min(offset + PAGE, v.total),
                        n: v.total,
                      })}
                    </span>
                    <Button
                      size="sm"
                      kind="ghost"
                      why={offset === 0 && t("This is the first page")}
                      onClick={() => setOffset(offset - PAGE)}
                    >
                      {t("Earlier")}
                    </Button>
                    <Button
                      size="sm"
                      kind="ghost"
                      why={offset + PAGE >= v.total && t("This is the last page")}
                      onClick={() => setOffset(offset + PAGE)}
                    >
                      {t("Later")}
                    </Button>
                  </>
                )
              }
            >
              <Table<Line>
                label={t("What it becomes")}
                rows={v.lines}
                id={(l) => String(l.n)}
                className="max-h-[36rem]"
                columns={[
                  { id: "rows", title: t("Rows"), width: "6rem", cell: (l) => l.rows.join(", ") },
                  {
                    id: "change",
                    title: t("Makes"),
                    width: "8rem",
                    cell: (l) => (l.existing ? t("A change") : t("A new record")),
                  },
                  ...defs.map((f) => ({
                    id: f.key,
                    title: f.title,
                    align: (f.kind === "money" || f.kind === "number" || f.kind === "integer"
                      ? "right"
                      : "left") as "right" | "left",
                    cell: (l: Line) => <Value f={f} v={l.fields[f.key]} />,
                  })),
                  {
                    id: "file",
                    title: t("In the file"),
                    hide: "medium",
                    cell: (l) => {
                      const text = l.cells
                        .map((c) =>
                          Object.entries(c)
                            .filter(([, x]) => x.trim())
                            .map(([k, x]) => `${k}: ${x}`)
                            .join(" · "),
                        )
                        .join(" / ");
                      return (
                        <span className="block truncate text-mute" title={text}>
                          {text}
                        </span>
                      );
                    },
                  },
                ]}
              />
            </Section>
          </>
        );
      }}
    </Load>
  );
}

/** The workflows accepting would start: once each for the whole file, never once per record. */
function Starts({ list }: { list: Output<"workflows.started_by_file"> | undefined }) {
  if (!list) return null;
  if (list.length === 0) return <p className="mt-2">{t("No workflow starts.")}</p>;
  return (
    <div className="mt-2">
      <p>
        {tn(
          list.length,
          "One workflow starts, once for the whole file:",
          "{n} workflows start, once each for the whole file:",
        )}
      </p>
      <ul className="list-disc pl-5">
        {list.map((w) => (
          <li key={w.workflow_id}>
            {w.title}
            {w.conditional && (
              <span className="text-mute"> {t("(only if some records match its conditions)")}</span>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}

type Notes = {
  left_out?: { row: number; why: string }[];
  unmatched?: { row: number; field: string; value: string }[];
  formulas?: { row: number; column: string }[];
  above?: string[];
  between?: string[];
  below?: string[];
};

/** Everything in the file that is not a record, said rather than dropped. */
function Notes({ imp }: { imp: Import }) {
  const n = imp.notes as Notes;
  const parts: [string, string[]][] = [
    [t("Rows left out"), (n.left_out ?? []).map((r) => t("Row {row}: {why}", { row: r.row, why: r.why }))],
    [
      t("Links that found nothing"),
      (n.unmatched ?? []).map((r) => t("Row {row}: no record with {value}", { row: r.row, value: r.value })),
    ],
    [
      t("Cells that held a formula; the value the file stored was read, the formula never ran"),
      (n.formulas ?? []).map((r) => t("Row {row}, {column}", { row: r.row, column: r.column })),
    ],
    [t("Lines above the table"), n.above ?? []],
    [t("Lines inside the table that are not rows of it"), n.between ?? []],
    [t("Lines below the table"), n.below ?? []],
  ];
  const shown = parts.filter(([, l]) => l.length > 0);
  if (shown.length === 0) return null;
  return (
    <details className="mt-3 text-fg2">
      <summary className="cursor-pointer">{t("What else is in the file")}</summary>
      {shown.map(([title, lines]) => (
        <div key={title} className="mt-2">
          <p className="font-medium text-fg">{title}</p>
          <ul className="list-disc pl-5">
            {lines.map((l, i) => (
              <li key={i}>{l}</li>
            ))}
          </ul>
        </div>
      ))}
    </details>
  );
}
