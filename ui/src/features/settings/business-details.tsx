import { useRef, useState } from "react";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Field, Input, Section, Select, Textarea, toast } from "@/kit";
import { useMay } from "@/shell/role";
import { SettingTarget } from "./target";

type Details = { legal_name: string; address: string; state: string; gstin: string };
const keys = ["legal_name", "address", "state", "gstin"] as const;

/** What the workspace's settings hold of the business's own details; anything else is left alone. */
const read = (settings: unknown): Details => {
  const s = (settings ?? {}) as Record<string, unknown>;
  const get = (k: string) => (typeof s[k] === "string" ? (s[k] as string) : "");
  return { legal_name: get("legal_name"), address: get("address"), state: get("state"), gstin: get("gstin") };
};

/**
 * The business's own details, printed on every invoice: the name, the address, the state and the
 * GSTIN. The GSTIN is judged by the engine's own check, as it is typed.
 */
export function BusinessDetails() {
  const ws = useWorkspace();
  return <DetailsForm key={ws.id} />;
}
function DetailsForm() {
  const ws = useWorkspace();
  const may = useMay("workspaces.update");
  const update = useAction("workspaces.update");
  const saved = read(ws.settings);
  const [edits, setEdits] = useState<Partial<Details>>({});
  const now = { ...saved, ...edits };
  const edit = (patch: Partial<Details>) => setEdits((prev) => ({ ...prev, ...patch }));
  const typed = now.gstin.trim().toUpperCase();
  const check = useOp("money.gstin_check", { gstin: typed || null }, { keep: true });
  const validate = useAction("money.gstin_check");
  const revision = useRef(0);
  const current = check.isPlaceholderData ? undefined : check.data;
  const bad = typed.length > 0 && current && !current.ok ? current.problem : null;
  const states = check.data?.states ?? [];
  // An edit to one field must never submit an unfinished (or rejected) value in another.
  const save = (patch: Partial<Details>) => {
    const changed = Object.fromEntries(
      keys.flatMap((k) => {
        const value = patch[k]?.trim();
        return value !== undefined && value !== saved[k] ? [[k, value]] : [];
      }),
    );
    const clear = () =>
      setEdits((prev) => {
        const next = { ...prev };
        for (const k of keys) if (patch[k] !== undefined && prev[k] === patch[k]) delete next[k];
        return next;
      });
    if (!Object.keys(changed).length) return clear();
    void update.mutateAsync({ id: ws.id, settings: changed }).then(
      () => {
        clear();
        toast(t("Saved"));
      },
      () => {
        /* The shared error handler reports the failure. Keep the edit. */
      },
    );
  };
  const settle = () => {
    if (!typed) return save({ gstin: now.gstin });
    const version = revision.current;
    const accept = (result: NonNullable<typeof current>) => {
      if (revision.current === version && result.ok)
        save({ gstin: now.gstin, ...(result.state ? { state: result.state } : {}) });
    };
    if (current) accept(current);
    else validate.mutate({ gstin: typed }, { onSuccess: accept });
  };
  if (!may) return null;
  return (
    <SettingTarget name="business-details" className="mb-10 last:mb-0">
      <Section title={t("Your business")} className="mt-10">
        <p className="mb-4 text-sm text-mute">
          {t("Printed on every invoice you make. Leave the GSTIN empty if you are not registered for GST.")}
        </p>
        <div className="flex flex-col gap-5">
          <Field label={t("Name on papers")} optional hint={t("If it differs from the workspace name.")}>
            <Input
              value={now.legal_name}
              maxLength={120}
              onChange={(e) => edit({ legal_name: e.target.value })}
              onBlur={() => save({ legal_name: now.legal_name })}
            />
          </Field>
          <Field label={t("Address")}>
            <Textarea
              value={now.address}
              maxRows={5}
              onChange={(e) => edit({ address: e.target.value })}
              onBlur={() => save({ address: now.address })}
            />
          </Field>
          <Field label={t("Your state")}>
            <Select
              value={now.state}
              onChange={(state) => {
                revision.current++;
                edit({ state });
                save({ state });
              }}
              options={[...new Set([...(now.state ? [now.state] : []), ...states.map((s) => s.name)])].map(
                (n) => ({
                  value: n,
                  label: n,
                }),
              )}
            />
          </Field>
          <Field
            label={t("GSTIN")}
            optional
            error={bad ? t("This is not a valid GSTIN. Check each character.") : undefined}
            hint={current?.ok && current.state ? current.state : undefined}
          >
            <Input
              value={now.gstin}
              maxLength={15}
              autoCapitalize="characters"
              spellCheck={false}
              onChange={(e) => {
                revision.current++;
                edit({ gstin: e.target.value.toUpperCase() });
              }}
              onBlur={settle}
            />
          </Field>
        </div>
      </Section>
    </SettingTarget>
  );
}
