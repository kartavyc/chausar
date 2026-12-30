import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import {
  asError,
  opQuery,
  type Input,
  type Output,
  useCall,
  useEngine,
  useHasAll,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, full, Select, Waiting } from "@/kit";
import { useCan, useRole } from "@/shell/role";

type Target = Input<"dashboards.page_fields">;
type Access = Output<"dashboards.page_fields">;
type Shared = Output<"dashboards.shared_fields">[number];
type Choice = Access["choices"][number];
type Reviewer = Access["reviewers"][number];
type Confirmation = { person: Reviewer; row: Choice; shared: Omit<Shared, "revision">; remove: boolean };

function label(value: unknown) {
  return value === true ? t("Yes") : value === false ? t("No") : value == null ? t("Empty") : String(value);
}
const personLabel = (p: Reviewer) =>
  t("{name} ({id}) in {workspace}", { name: p.name, id: p.device_id, workspace: p.workspace });
const rowLabel = (r: Choice) =>
  t("{record} ({id}), {table} ({widget}), {label} ({type}.{field})", {
    record: r.record,
    id: r.record_id,
    table: r.table,
    widget: r.widget,
    label: r.label,
    type: r.record_type,
    field: r.field,
  });

function Summary({ item }: { item: Omit<Shared, "revision"> }) {
  return (
    <div className="space-y-1 wrap-anywhere text-sm">
      <p className="font-medium">{t("“{page}”, version {n}", { page: item.page, n: item.version })}</p>
      <p>
        {t("{record} · {field} is currently “{value}”", {
          record: item.record,
          field: item.label,
          value: label(item.current),
        })}
      </p>
      <p>{t("Allowed choices")}</p>
      <ul className="list-inside list-disc">
        {item.values.map((v) => (
          <li key={JSON.stringify(v)}>{label(v)}</li>
        ))}
      </ul>
      <p className="text-fg2">{t("One change before {time}", { time: full(item.expires_at) })}</p>
    </div>
  );
}

export function FieldSharing({
  target,
  back,
  close,
  refresh,
}: {
  target: Target;
  back: () => void;
  close: () => void;
  refresh: () => void;
}) {
  const query = useQuery({
    ...opQuery(useEngine(), useWorkspace().id, "dashboards.page_fields", target, [
      "devices",
      "account",
      "holds",
      "objects",
      "object_types",
      "policies",
      "workspaces",
    ]),
    refetchOnMount: "always",
    refetchInterval: 15_000,
    gcTime: 0,
  });
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const info = query.isFetchedAfterMount && !query.error ? query.data : undefined;
  return (
    <Dialog
      open
      title={t("One-time field access")}
      onOpenChange={(open) => !open && !busy && close()}
      actions={
        <Button disabled={busy} onClick={back}>
          {t("Back to page reviewers")}
        </Button>
      }
    >
      {notice && (
        <p role="status" className="mb-3">
          {notice}
        </p>
      )}
      {query.error ? (
        <ErrorNote error={asError(query.error)} onRetry={() => void query.refetch()} />
      ) : info ? (
        <FieldForm
          key={info.revision}
          info={info}
          target={target}
          busy={busy}
          setBusy={setBusy}
          done={async (notice) => {
            setNotice(notice);
            refresh();
            await query.refetch();
          }}
        />
      ) : (
        <Waiting />
      )}
    </Dialog>
  );
}

// Remount the entire selection on any change to the review. A new row in the
// same position, or another device with the same name, cannot inherit a draft.
function FieldForm({
  info,
  target,
  busy,
  setBusy,
  done,
}: {
  info: Access;
  target: Target;
  busy: boolean;
  setBusy: (busy: boolean) => void;
  done: (notice: string) => Promise<void>;
}) {
  const call = useCall();
  const [device, pick] = useState<string>();
  const [rowId, choose] = useState<string>();
  const [values, allow] = useState<unknown[]>([]);
  const [hours, limit] = useState("24");
  const [review, confirm] = useState<Confirmation>();
  const person = info.reviewers[Number(device)];
  const row = info.choices[Number(rowId)];
  async function save() {
    if (!review || busy) return;
    const { person, row, shared, remove } = review;
    setBusy(true);
    let notice;
    try {
      await call("dashboards.set_page_field", {
        target,
        revision: info.revision,
        device_id: person.device_id,
        destination: person.destination,
        grant: remove
          ? null
          : {
              widget: row.widget,
              record_id: row.record_id,
              record_version: row.record_version,
              field: row.field,
              values: shared.values,
              expires_at: shared.expires_at,
            },
      });
      notice = remove ? t("Field access removed") : t("Field access granted");
    } catch {
      notice = t("Could not change access. Check the latest page and device details.");
    }
    confirm(undefined);
    await done(notice);
    setBusy(false);
  }
  if (review)
    return (
      <div className="space-y-3 wrap-anywhere">
        <p>
          {review.remove
            ? t("Remove one-time access for {person}?", { person: personLabel(review.person) })
            : t("Let {person} make this change once?", { person: personLabel(review.person) })}
        </p>
        <p className="text-sm text-fg2">{rowLabel(review.row)}</p>
        <Summary item={review.shared} />
        {!review.remove && (
          <>
            <p className="text-sm text-fg2">
              {t(
                "Only the page title and version, record title, field and choices shown here are shared. Saving changes the original record. This replaces any one-time access for this device on this page.",
              )}
            </p>
            <p className="text-sm text-fg2">
              {t(
                "A change to this page, any record of this type or the device’s access ends the grant. You can also remove it here.",
              )}
            </p>
            {!info.restricted && (
              <p className="text-sm text-fg2">
                {t(
                  "This restricts the entire dashboard and closes existing public links. It also turns off dashboard alerts for the workspace. Paired reviewers will see only the pages you grant to their devices.",
                )}
              </p>
            )}
          </>
        )}
        <div className="flex gap-2">
          <Button disabled={busy} onClick={() => confirm(undefined)}>
            {t("Back")}
          </Button>
          <Button kind={review.remove ? "danger" : "primary"} busy={busy} onClick={() => void save()}>
            {review.remove ? t("Remove field access") : t("Grant one change")}
          </Button>
        </div>
      </div>
    );
  return (
    <div className="space-y-4">
      {info.grants.map((g) => {
        const p = info.reviewers.find((p) => p.device_id === g.device_id && p.destination === g.destination);
        const r = info.choices.find((r) => r.widget === g.widget && r.record_id === g.record_id);
        return (
          p &&
          r && (
            <section key={g.shared.revision} className="space-y-2 border-b border-line pb-3 wrap-anywhere">
              <p>{personLabel(p)}</p>
              <p className="text-sm text-fg2">{rowLabel(r)}</p>
              <Summary item={g.shared} />
              <Button
                size="sm"
                disabled={busy}
                onClick={() => confirm({ person: p, row: r, shared: g.shared, remove: true })}
              >
                {t("Review removal")}
              </Button>
            </section>
          )
        );
      })}
      <p className="text-sm text-fg2">
        {t(
          "Choose a paired team member who has no access to this workspace. They can open one field under Dashboards in their own workspace. No list or other page content is shared.",
        )}
      </p>
      {!info.choices.length ? (
        <p>{t("Use an editable choice or checkbox on a live list without actions or formulas.")}</p>
      ) : !info.reviewers.length ? (
        <p>{t("No eligible devices")}</p>
      ) : (
        <>
          <Field
            label={t("Reviewer device")}
            hint={t("Check the device ID. An email address in a device name is not verified.")}
          >
            <Select
              className="w-full"
              value={device}
              options={info.reviewers.map((p, i) => ({ value: String(i), label: personLabel(p) }))}
              onChange={(v) => {
                pick(v);
                choose(undefined);
                allow([]);
              }}
            />
          </Field>
          {person && (
            <Field label={t("Record and field")}>
              <Select
                className="w-full"
                value={rowId}
                options={info.choices.map((r, i) => ({ value: String(i), label: rowLabel(r) }))}
                onChange={(v) => {
                  choose(v);
                  allow([]);
                }}
              />
            </Field>
          )}
          {person && row && (
            <>
              <fieldset className="flex flex-col gap-2">
                <legend className="mb-2 text-sm">{t("Values this device can set")}</legend>
                {row.values.map((value) => (
                  <Checkbox
                    key={JSON.stringify(value)}
                    checked={values.includes(value)}
                    label={label(value)}
                    onChange={(checked) =>
                      allow(checked ? [...values, value] : values.filter((v) => v !== value))
                    }
                  />
                ))}
              </fieldset>
              <Field label={t("Access expires after")}>
                <Select
                  className="w-full"
                  value={hours}
                  onChange={limit}
                  options={[
                    { value: "1", label: t("1 hour") },
                    { value: "24", label: t("24 hours") },
                    { value: "168", label: t("7 days") },
                  ]}
                />
              </Field>
              <Button
                disabled={busy || !values.length}
                onClick={() =>
                  confirm({
                    person,
                    row,
                    remove: false,
                    shared: {
                      page: info.page_title,
                      version: target.version,
                      record: row.record,
                      label: row.label,
                      current: row.current,
                      values,
                      expires_at: Date.now() + Number(hours) * 3_600_000,
                    },
                  })
                }
              >
                {t("Review one change")}
              </Button>
            </>
          )}
        </>
      )}
    </div>
  );
}

export function SharedFields() {
  const has = useHasAll(["dashboards.shared_fields", "dashboards.submit_page_field"]);
  const can = useCan();
  const role = useRole();
  return has &&
    role === "member" &&
    can("dashboards.shared_fields") &&
    can("dashboards.submit_page_field") ? (
    <Incoming />
  ) : null;
}

function Incoming() {
  const call = useCall();
  const query = useQuery({
    ...opQuery(useEngine(), useWorkspace().id, "dashboards.shared_fields", {}, [
      "devices",
      "holds",
      "workspaces",
    ]),
    refetchOnMount: "always",
    refetchInterval: 10_000,
    gcTime: 0,
    retry: false,
  });
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const items = query.isFetchedAfterMount && !query.error ? query.data : undefined;
  async function submit(revision: string, value: unknown) {
    if (busy) return;
    setBusy(true);
    try {
      await call("dashboards.submit_page_field", { revision, value });
      setNotice(t("Change saved"));
    } catch {
      setNotice(t("Could not save this change. Check whether the field is still shared."));
    } finally {
      await query.refetch();
      setBusy(false);
    }
  }
  return (
    <>
      {notice && (
        <p role="status" className="mb-3">
          {notice}
        </p>
      )}
      {!!items?.length && (
        <section className="mb-6 space-y-3">
          <h2 className="font-semibold">{t("Pages shared for one change")}</h2>
          {items.map((item) => (
            <SharedField key={item.revision} item={item} busy={busy} submit={submit} />
          ))}
        </section>
      )}
    </>
  );
}

function SharedField({
  item,
  busy,
  submit,
}: {
  item: Shared;
  busy: boolean;
  submit: (revision: string, value: unknown) => Promise<void>;
}) {
  const [value, choose] = useState<string>();
  const [review, open] = useState(false);
  const [expired, expire] = useState(() => item.expires_at <= Date.now());
  useEffect(() => {
    const timer = setTimeout(() => expire(true), Math.max(0, item.expires_at - Date.now()));
    return () => clearTimeout(timer);
  }, [item.expires_at]);
  if (expired) return null;
  const selected = item.values[Number(value)];
  return (
    <article className="space-y-3 rounded-lg border border-line bg-surface p-4">
      <Summary item={item} />
      <Button
        size="sm"
        disabled={busy}
        onClick={() => {
          choose(undefined);
          open(true);
        }}
      >
        {t("Review one change")}
      </Button>
      {review && (
        <Dialog
          open
          title={t("Review one change")}
          onOpenChange={(v) => !busy && open(v)}
          actions={
            <>
              <Button disabled={busy} onClick={() => open(false)}>
                {t("Cancel")}
              </Button>
              <Button
                kind="primary"
                busy={busy}
                disabled={selected === undefined}
                onClick={() => {
                  if (selected !== undefined) void submit(item.revision, selected).then(() => open(false));
                }}
              >
                {t("Save change")}
              </Button>
            </>
          }
        >
          <Summary item={item} />
          <Field className="mt-3" label={item.label}>
            <Select
              className="w-full"
              disabled={busy}
              value={value}
              options={item.values.map((v, i) => ({ value: String(i), label: label(v) }))}
              onChange={choose}
            />
          </Field>
          <p className="mt-3 text-sm text-fg2">
            {t("This changes the original record. Access ends when you save.")}
          </p>
        </Dialog>
      )}
    </article>
  );
}
