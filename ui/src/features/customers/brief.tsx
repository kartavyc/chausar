import { CalendarClock, ChevronRight, FilePenLine, RefreshCw } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { CustomerBrief, CustomerSource, Object as Obj } from "@/contracts";
import { useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, IconButton, List, Load, Row, Textarea, toast } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { AddUpdate } from "./add-update";
import { BriefSource } from "./brief-source";
import { context, followUp } from "./brief-words";

const topics = ["objects", "object_types", "connections", "workspaces", "privacy", "devices"];
const refresh = { topics, every: 60_000 };

/** A short list for today, before the alphabetical directory. No scan, model or message. */
export function FollowUps() {
  const may = useMay("briefings.follow_ups");
  const has = useHas("briefings.follow_ups");
  const { timezone } = useWorkspace();
  const q = useOp("briefings.follow_ups", {}, { ...refresh, enabled: may && has });
  if (!may || !has) return null;
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  if (!q.data?.length) return null;
  return (
    <section aria-label={t("Calls and follow-ups")} className="mb-6">
      <h2 className="font-semibold">{t("Calls and follow-ups")}</h2>
      <List>
        {q.data.map(({ customer_id, name, reason }) => (
          <Row
            key={customer_id}
            title={<bdi className="whitespace-normal wrap-anywhere">{name}</bdi>}
            stack
            sub={[...context(reason, timezone), reason.title].filter(Boolean).join(" · ")}
            lead={reason.topic === "appointment" ? <CalendarClock size={17} aria-hidden /> : undefined}
            meta={<ChevronRight size={16} aria-hidden />}
            onOpen={() => openPanel("customer", customer_id)}
          />
        ))}
      </List>
    </section>
  );
}

function find(b: CustomerBrief, source: CustomerSource) {
  return [b.upcoming, ...b.open, ...b.recent].find(
    (s) => s?.id === source.id && s.version === source.version && s.topic === source.topic,
  );
}

export function Brief({ customer }: { customer: Obj }) {
  const has = useHas("briefings.customer");
  const may = useMay("briefings.customer");
  const q = useOp("briefings.customer", { id: customer.id }, { ...refresh, enabled: may });
  const [review, setReview] = useState<{
    source: CustomerSource;
    draft: boolean;
    zone: string;
    version: number;
  } | null>(null);
  const [more, expand] = useState(false);
  const [allOpen, expandOpen] = useState(false);
  const [checking, check] = useState(false);
  const active = customer.state === "active";
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const version = useRef(customer.version);
  useLayoutEffect(() => {
    version.current = customer.version;
  }, [customer.version]);

  // A result may have been on screen for a while. Re-read under the current permissions
  // before opening evidence, preparing a message or copying any words.
  async function current(s: CustomerSource) {
    check(true);
    const result = await q.refetch();
    if (!mounted.current) return false;
    check(false);
    const b = result.data;
    if (
      result.error ||
      result.isFetching ||
      !b ||
      b.customer_id !== customer.id ||
      b.version !== customer.version ||
      version.current !== customer.version ||
      b.day !== q.data?.day ||
      b.timezone !== q.data?.timezone ||
      !find(b, s)
    ) {
      toast(t("The record changed or can’t be checked. Review the brief again."));
      return false;
    }
    return true;
  }

  if (!has || !may) return null;
  function item(s: CustomerSource, zone: string, canDraft: boolean) {
    const parts = context(s, zone).filter(Boolean);
    return (
      <li key={s.id} className="py-2">
        <div className="flex items-start gap-2">
          <button
            type="button"
            className="min-w-0 flex-1 rounded-sm text-left hover:underline wrap-anywhere"
            disabled={checking}
            onClick={async () => {
              if (await current(s)) setReview({ source: s, draft: false, zone, version: customer.version });
            }}
          >
            <span className="block text-sm text-fg2">{parts.join(" · ")}</span>
            <bdi className="font-medium">{s.title}</bdi>
          </button>
          {canDraft && active && (
            <Button
              size="sm"
              icon={FilePenLine}
              aria-label={t("Draft a follow-up about {title}", { title: s.title })}
              disabled={checking}
              onClick={async () => {
                if (await current(s)) setReview({ source: s, draft: true, zone, version: customer.version });
              }}
            >
              {t("Draft")}
            </Button>
          )}
        </div>
        {s.excerpt && (
          <blockquote
            dir="auto"
            className="mt-1 border-l-2 border-line pl-3 text-sm whitespace-pre-wrap text-fg2 wrap-anywhere"
          >
            {s.excerpt}
          </blockquote>
        )}
      </li>
    );
  }
  return (
    <section aria-label={t("Customer brief")}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="mr-auto font-semibold">{t("Customer brief")}</h3>
        <AddUpdate customer={customer} />
        <IconButton
          icon={RefreshCw}
          size="sm"
          label={t("Refresh brief")}
          disabled={q.isFetching}
          onClick={() => void q.refetch()}
        />
      </div>
      {q.error ? (
        <ErrorNote error={q.error} onRetry={() => void q.refetch()} />
      ) : (
        <Load query={q} rows={2}>
          {(b) => {
            if (b.customer_id !== customer.id || b.version !== customer.version)
              return <p className="text-mute">{t("Refresh the brief to see recent changes.")}</p>;
            const empty = !b.upcoming && !b.open.length && !b.recent.length;
            const selected =
              review &&
              review.version === b.version &&
              (!review.draft || active) &&
              review.zone === b.timezone &&
              find(b, review.source);
            return (
              <>
                {empty && (
                  <p className="text-sm text-mute">
                    {t("No appointments, commitments, open deals or notes to show yet.")}
                  </p>
                )}
                {b.upcoming && <List>{item(b.upcoming, b.timezone, true)}</List>}
                {b.open.length > 0 && (
                  <>
                    <List aria-label={t("Open commitments and deals")}>
                      {b.open.slice(0, allOpen ? undefined : 4).map((s) => item(s, b.timezone, true))}
                    </List>
                    {b.open.length > 4 && (
                      <Button size="sm" onClick={() => expandOpen(!allOpen)}>
                        {allOpen ? t("Show less") : t("Show all {n}", { n: b.open.length })}
                      </Button>
                    )}
                  </>
                )}
                {b.recent.length > 0 && (
                  <>
                    <h4 className="mt-3 font-medium">{t("Recent records and evidence")}</h4>
                    <List>
                      {b.recent
                        .slice(0, more ? undefined : 3)
                        .map((s) => item(s, b.timezone, s.topic === "met"))}
                    </List>
                    {b.recent.length > 3 && (
                      <Button size="sm" onClick={() => expand(!more)}>
                        {more ? t("Show less") : t("Show all {n}", { n: b.recent.length })}
                      </Button>
                    )}
                  </>
                )}
                {b.limited && (
                  <p className="mt-2 text-sm text-mute">
                    {t("This brief covers a selection of linked records.")}
                  </p>
                )}
                {review &&
                  (selected ? (
                    review.draft ? (
                      <Draft
                        key={selected.id}
                        customer={customer.title}
                        source={selected}
                        zone={b.timezone}
                        verify={() => current(selected)}
                        close={() => setReview(null)}
                      />
                    ) : (
                      <BriefSource source={selected} brief={b} close={() => setReview(null)} />
                    )
                  ) : (
                    <Dialog
                      open
                      onOpenChange={() => setReview(null)}
                      title={t("The record changed or can’t be checked. Review the brief again.")}
                    >
                      <Button onClick={() => setReview(null)}>{t("Close")}</Button>
                    </Dialog>
                  ))}
              </>
            );
          }}
        </Load>
      )}
    </section>
  );
}

function Draft({
  customer,
  source,
  zone,
  verify,
  close,
}: {
  customer: string;
  source: CustomerSource;
  zone: string;
  verify: () => Promise<boolean>;
  close: () => void;
}) {
  const [text, set] = useState(() => followUp(source, zone));
  const [busy, setBusy] = useState(false);
  const [copyStatus, report] = useState<"copied" | "manual">();
  const editor = useRef<HTMLTextAreaElement>(null);
  async function copy() {
    setBusy(true);
    try {
      if (!(await verify()) || !editor.current?.isConnected) return;
      await navigator.clipboard.writeText(text);
      report("copied");
    } catch {
      report("manual");
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Draft a follow-up")}
      about={t("Only in this window. Closing discards the draft. Nothing is sent.")}
      actions={
        <>
          <Button onClick={close}>{t("Discard draft")}</Button>
          <Button kind="primary" onClick={() => void copy()} busy={busy} disabled={!text.trim()}>
            {t("Copy draft")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="wrap-anywhere">
          <p className="font-medium">
            <bdi>{customer}</bdi>
          </p>
          <p className="text-sm text-fg2">{context(source, zone).filter(Boolean).join(" · ")}</p>
          <blockquote dir="auto" className="mt-1 border-l-2 border-line pl-3">
            {source.title}
          </blockquote>
        </div>
        <Field label={t("Message")} hint={t("Check any record text before sharing it.")}>
          <Textarea
            ref={editor}
            autoFocus
            value={text}
            disabled={busy}
            onChange={(e) => {
              report(undefined);
              set(e.target.value);
            }}
          />
        </Field>
        <Button
          size="sm"
          disabled={busy || text.includes(source.title)}
          onClick={() => {
            report(undefined);
            set((value) => t("Regarding “{title}”", { title: source.title }) + "\n\n" + value);
          }}
        >
          {t("Include record title")}
        </Button>
        {copyStatus === "manual" && <p role="alert">{t("Select the words and copy them here.")}</p>}
        {copyStatus === "copied" && <p role="status">{t("Draft copied")}</p>}
      </div>
    </Dialog>
  );
}
