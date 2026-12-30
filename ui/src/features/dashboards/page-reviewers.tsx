import { FieldSharing } from "./page-fields";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import {
  asError,
  opQuery,
  type EngineError,
  type Input,
  type Output,
  useCall,
  useEngine,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, List, Row, Select, Waiting } from "@/kit";

type Device = Output<"dashboards.page_reviewers">["devices"][number] & { edit_value?: unknown };
type Change = Input<"dashboards.set_page_reviewer"> & { edit_value?: unknown; all_values?: boolean };
type Choice = Output<"dashboards.page_reviewers">["lists"][number] & { values?: unknown[] };
type Review = { input: Change; device: Device; page: string; restrict: boolean; list?: Choice | null };

const valueLabel = (value: unknown) =>
  value === true ? t("Yes") : value === false ? t("No") : String(value);

const listLabel = (item: Choice) =>
  t("{table} ({widget}), {label} ({type}.{field})", {
    table: item.table,
    widget: item.widget,
    label: item.label,
    type: item.record_type,
    field: item.field,
  });

const deviceLabel = ({ name, device_id, role }: Device) =>
  t("{name} ({role}, {id})", {
    name,
    role: role === "member" ? t("Team member") : t("Viewer"),
    id: device_id,
  });

export function PageReviewers({
  fieldAccess,
  target,
  title,
  close,
  refresh,
}: {
  fieldAccess?: boolean;
  target: Input<"dashboards.page_reviewers">;
  title: string;
  close: () => void;
  refresh: () => void;
}) {
  const list = useQuery({
    ...opQuery(useEngine(), useWorkspace().id, "dashboards.page_reviewers", target, [
      "account",
      "devices",
      "holds",
      "object_types",
      "workspaces",
    ]),
    refetchOnMount: "always",
    refetchInterval: 30_000,
    gcTime: 0,
  });
  const [fields, showFields] = useState(false);
  const call = useCall();
  const [picked, pick] = useState("");
  const [start, setStart] = useState<{ revision: string; version: number }>();
  const [review, setReview] = useState<Review>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  const [notice, setNotice] = useState("");
  const info = !list.error && list.isFetchedAfterMount ? list.data : undefined;
  const available = info?.devices.filter((device) => device.first_version == null) ?? [];
  const selected = available.find((device) => device.device_id === picked);
  // Never carry an earlier history choice into a new review or to a different device.
  const first =
    start && start.revision === info?.revision && info.versions.includes(start.version)
      ? start.version
      : target.version;
  const changed =
    review &&
    (review.input.id !== target.id ||
      review.input.page !== target.page ||
      review.input.version !== target.version ||
      review.input.revision !== info?.revision);
  const removing = review?.input.first_version === null;
  const editing = review?.list !== undefined;
  const needsValue =
    !!review?.list?.values?.length && review.input.edit_value == null && !review.input.all_values;
  const narrowing = !editing && !removing && review?.device.first_version != null;
  const checked = (device: Device, first_version: number | null, list?: Choice | null) => {
    if (!info || busy) return;
    setError(undefined);
    setNotice("");
    setReview({
      input: {
        ...target,
        revision: info.revision,
        device_id: device.device_id,
        first_version,
        ...(list !== undefined && { edit_widget: list?.widget ?? null }),
        ...(list &&
          list.widget === device.edit_widget &&
          device.edit_value != null && { edit_value: device.edit_value }),
      },
      list,
      device,
      page: title,
      restrict: !info.restricted,
    });
  };
  async function apply() {
    if (!review || changed || needsValue || busy) return;
    setBusy(true);
    try {
      await call("dashboards.set_page_reviewer", review.input);
      if (!removing) {
        pick("");
        setStart(undefined);
      }
      setNotice(
        narrowing
          ? t("Version access updated")
          : editing
            ? t("List access updated")
            : removing
              ? t("Page access removed")
              : t("Page access granted"),
      );
    } catch (e) {
      setError(asError(e));
    } finally {
      setReview(undefined);
      refresh();
      await list.refetch();
      setBusy(false);
    }
  }

  if (fields && fieldAccess)
    return (
      <FieldSharing
        target={target}
        close={close}
        refresh={refresh}
        back={() => {
          showFields(false);
          void list.refetch();
        }}
      />
    );
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !busy && close()}
      title={t("Page reviewers")}
      about={t("Manage access to “{page}” for individual paired devices.", { page: t(title) })}
      actions={
        review ? (
          <>
            <Button disabled={busy} onClick={() => setReview(undefined)}>
              {t("Back")}
            </Button>
            <Button
              kind={removing ? "danger" : "primary"}
              disabled={Boolean(changed) || needsValue}
              busy={busy}
              onClick={() => void apply()}
            >
              {narrowing
                ? t("Limit version access")
                : editing
                  ? t("Save list access")
                  : removing
                    ? t("Remove page access")
                    : t("Grant page access")}
            </Button>
          </>
        ) : (
          <Button disabled={busy} onClick={close}>
            {t("Close")}
          </Button>
        )
      }
    >
      <div className="space-y-4">
        {notice && <p role="status">{notice}</p>}
        {error && <ErrorNote error={error} />}
        {review ? (
          <>
            {narrowing ? (
              <>
                <p className="wrap-anywhere">
                  {t("Limit {device} to version {n} of “{page}” and later versions?", {
                    device: deviceLabel(review.device),
                    n: review.input.first_version!,
                    page: t(review.page),
                  })}
                </p>
                <p className="text-sm text-fg2">
                  {t(
                    "Earlier versions will no longer open. List edits will also stop. Copies already saved cannot be recalled.",
                  )}
                </p>
              </>
            ) : editing ? (
              <>
                <p className="wrap-anywhere">
                  {review.list
                    ? t("Allow {device} to edit only {list} on “{page}” in version {n}?", {
                        device: deviceLabel(review.device),
                        list: listLabel(review.list),
                        page: t(review.page),
                        n: review.input.version,
                      })
                    : t("Stop list edits on “{page}” for {device}?", {
                        page: t(review.page),
                        device: deviceLabel(review.device),
                      })}
                </p>
                {!!review.list?.values?.length && (
                  <Field label={t("Values this device can set")}>
                    <Select
                      className="w-full"
                      disabled={busy || !!changed}
                      value={needsValue ? undefined : JSON.stringify(review.input.edit_value ?? null)}
                      options={[
                        { value: "null", label: t("Any available value") },
                        ...review.list.values.map((value) => ({
                          value: JSON.stringify(value),
                          label: t("Only “{value}”", { value: valueLabel(value) }),
                        })),
                      ]}
                      onChange={(selected) => {
                        const value = review.list?.values?.find((v) => JSON.stringify(v) === selected);
                        if (value !== undefined || selected === "null")
                          setReview({
                            ...review,
                            input: {
                              ...review.input,
                              edit_value: value,
                              all_values: selected === "null" || undefined,
                            },
                          });
                      }}
                    />
                  </Field>
                )}
                <p className="text-sm text-fg2">
                  {review.list
                    ? t(
                        "This replaces any previous edit access on this page. Changes affect the original records, including new rows shown here. Editing ends when the page or record type changes.",
                      )
                    : t("The device keeps read access to this page.")}
                </p>
                <p className="text-sm text-fg2">
                  {t("This does not change the member’s permissions in Records.")}
                </p>
              </>
            ) : (
              <>
                <p className="wrap-anywhere">
                  {removing
                    ? t("Remove access to “{page}” for {device}?", {
                        page: t(review.page),
                        device: deviceLabel(review.device),
                      })
                    : t("Grant {device} read-only access to “{page}” from version {n} onward?", {
                        device: deviceLabel(review.device),
                        page: t(review.page),
                        n: review.input.first_version ?? target.version,
                      })}
                </p>
                <p className="text-sm text-fg2">
                  {removing
                    ? t("This device keeps any access to other pages. The dashboard stays restricted.")
                    : review.restrict
                      ? t(
                          "This restricts the entire dashboard and closes existing public links. It also turns off dashboard alerts for the workspace. Paired reviewers will see only the pages you grant to their devices.",
                        )
                      : t(
                          "This device can read this page and its future versions while it has access to the workspace.",
                        )}
                </p>
              </>
            )}
            {changed && (
              <p role="alert">
                {t("Page access or its version changed. Go back and review the latest details.")}
              </p>
            )}
          </>
        ) : list.error ? (
          <ErrorNote
            error={asError(list.error)}
            onRetry={() => {
              refresh();
              void list.refetch();
            }}
          />
        ) : !info ? (
          <Waiting rows={2} />
        ) : (
          <>
            {fieldAccess && !!info.lists.length && (
              <Button disabled={busy} onClick={() => showFields(true)}>
                {t("One-time field access")}
              </Button>
            )}
            {info.restricted && (
              <p className="text-sm text-fg2">
                {t("This dashboard is restricted to the pages granted to each paired reviewer.")}
              </p>
            )}
            {available.length > 0 ? (
              <div className="space-y-3">
                <Field label={t("Reviewer device")}>
                  <Select
                    value={selected?.device_id}
                    onChange={(id) => {
                      if (picked && picked !== id) setStart(undefined);
                      pick(id);
                    }}
                    disabled={busy}
                    options={available.map((device) => ({
                      value: device.device_id,
                      label: deviceLabel(device),
                    }))}
                    className="w-full"
                  />
                </Field>
                <p className="text-sm text-fg2">
                  {t("Check the device ID. An email address in a device name is not verified.")}
                </p>
                <Field label={t("First visible version")}>
                  <Select
                    value={String(first)}
                    onChange={(value) => setStart({ revision: info.revision, version: Number(value) })}
                    disabled={busy}
                    options={info.versions.map((version) => ({
                      value: String(version),
                      label: t("Version {n}", { n: version }),
                    }))}
                    className="w-full"
                  />
                </Field>
                <Button
                  kind="primary"
                  disabled={busy || !selected || !info.versions.includes(first)}
                  onClick={() => selected && checked(selected, first)}
                >
                  {t("Review grant")}
                </Button>
              </div>
            ) : info.devices.length === 0 ? (
              <p className="text-sm text-fg2">
                {t("Pair a team member or viewer with access to this workspace to add a page reviewer.")}
              </p>
            ) : null}
            <section aria-label={t("Devices with page access")} className="space-y-2">
              <h3 className="font-medium">{t("Devices with page access")}</h3>
              {available.length === info.devices.length ? (
                <p className="text-sm text-mute">{t("No devices have review access to this page.")}</p>
              ) : (
                <List>
                  {info.devices
                    .filter((device) => device.first_version != null)
                    .map((device: Device) => (
                      <Row
                        key={device.device_id}
                        title={deviceLabel(device)}
                        sub={t("Version {n} onward", { n: device.first_version! })}
                        meta={
                          <Button
                            size="sm"
                            disabled={busy}
                            onClick={() => checked(device, null)}
                            aria-label={t("Remove page access for {device}", { device: deviceLabel(device) })}
                          >
                            {t("Remove access")}
                          </Button>
                        }
                      >
                        {device.first_version! < target.version && (
                          <Field label={t("Limit history for {device}", { device: deviceLabel(device) })}>
                            <Select
                              className="mb-3 w-full"
                              disabled={busy}
                              value={String(device.first_version)}
                              options={info.versions
                                .filter((v) => v >= device.first_version!)
                                .map((v) => ({
                                  value: String(v),
                                  label: t("Version {n} onward", { n: v }),
                                }))}
                              onChange={(v) =>
                                Number(v) > device.first_version! && checked(device, Number(v))
                              }
                            />
                          </Field>
                        )}
                        {device.role === "member" && !!info.lists?.length && (
                          <Field label={t("List access for {device}", { device: deviceLabel(device) })}>
                            <Select
                              className="mb-3 w-full"
                              disabled={busy}
                              value={device.edit_widget ? "edit:" + device.edit_widget : "read"}
                              options={[
                                { value: "read", label: t("Read only") },
                                ...info.lists.map((item) => ({
                                  value: "edit:" + item.widget,
                                  label: listLabel(item),
                                })),
                              ]}
                              onChange={(value) => {
                                const item = info.lists.find((l) => "edit:" + l.widget === value);
                                if (value === "read" || item)
                                  checked(device, device.first_version!, item ?? null);
                              }}
                            />
                          </Field>
                        )}
                        {device.role === "member" &&
                          info.lists
                            .filter((l) => l.widget === device.edit_widget)
                            .map((item) => (
                              <Button
                                key={item.widget}
                                size="sm"
                                disabled={busy}
                                onClick={() => checked(device, device.first_version!, item)}
                              >
                                {device.edit_value == null
                                  ? t("Any available value")
                                  : t("Only “{value}”", { value: valueLabel(device.edit_value) })}
                              </Button>
                            ))}
                      </Row>
                    ))}
                </List>
              )}
            </section>
          </>
        )}
      </div>
    </Dialog>
  );
}
