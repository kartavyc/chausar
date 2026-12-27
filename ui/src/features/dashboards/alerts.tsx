/** Watching a number: say when it should speak up. The engine checks it whenever the numbers are kept. */
import { useMemo, useState } from "react";
import type { Alert, Dashboard, Money, Widget } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Checkbox,
  Dialog,
  ErrorNote,
  Field,
  Input,
  List,
  MoneyInput,
  Row,
  Select,
  money,
} from "@/kit";
import { readings, readingKey, readingText, type Reading } from "./readings";
import { useMay } from "@/shell/role";

const OPS = [
  ["gt", "goes above"],
  ["gte", "reaches or goes above"],
  ["lt", "goes below"],
  ["lte", "reaches or goes below"],
  ["eq", "is exactly"],
] as const;
const opWords = (op: string) => t(OPS.find((o) => o[0] === op)?.[1] ?? op);

function matchReading(alert: Alert, options: Reading[]) {
  const name = alert.measure ?? "total";
  if (alert.target) {
    const key = readingKey(name, alert.target.group ?? undefined, alert.target.currency ?? undefined);
    return options.find((x) => x.key === key);
  }
  const found = options.filter((x) => x.measure === name && (!x.group || !Object.keys(x.group).length));
  return found.length === 1 ? found[0] : undefined;
}

export function Watch({ d, w, data, close }: { d: Dashboard; w: Widget; data: unknown; close: () => void }) {
  const may = useMay("dashboards.alert_save");
  const alerts = useOp("dashboards.alerts", { id: d.id }, { topics: ["dashboards"] });
  const save = useAction("dashboards.alert_save", { quiet: true });
  const options = useMemo(() => readings(data).filter((x) => Number.isSafeInteger(x.value)), [data]);
  const [selected, choose] = useState(options[0]?.key);
  const choice = selected === undefined ? options[0] : options.find((x) => x.key === selected);
  const currency = choice?.currency;
  const [op, setOp] = useState<string>("gt");
  const [amount, setAmount] = useState<Money | null>(null);
  const [plain, setPlain] = useState("");
  const value = currency
    ? amount?.currency === currency
      ? amount.minor
      : undefined
    : /^[-+]?\d+$/.test(plain.trim())
      ? Number(plain)
      : undefined;
  const bad = !choice || value === undefined || !Number.isSafeInteger(value);
  const mine = (alerts.data ?? []).filter((a) => a.widget_id === w.id);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Watch {widget}", { widget: t(w.title) })}
      about={t(
        "When the numbers are kept, and this one crosses your line, it appears under what needs attention.",
      )}
      actions={
        <>
          <Button onClick={close}>{t("Close")}</Button>
          <Button
            kind="primary"
            busy={save.isPending}
            why={
              (!may && t("Only people who can make dashboards can do this")) ||
              (!choice && t("This number isn’t available. Check the source or choose another number.")) ||
              (bad &&
                (!currency && plain ? t("Enter a whole number.") : t("Write the number to watch for first")))
            }
            onClick={() =>
              !bad &&
              save.mutate({
                id: d.id,
                alert: {
                  widget_id: w.id ?? "",
                  title: w.title,
                  measure: choice.measure,
                  target: { group: choice.group, currency: choice.currency },
                  op,
                  value,
                },
              })
            }
          >
            {t("Watch it")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {mine.length > 0 && (
          <List>
            {mine.map((a) => {
              const match = matchReading(a, options);
              const unit = a.target?.currency ?? match?.currency;
              return (
                <Row
                  key={a.id}
                  title={t("Tell me when it {op} {value}", {
                    op: opWords(a.op),
                    value: unit ? money({ minor: a.value, currency: unit }) : String(a.value),
                  })}
                  sub={match?.label ?? t("Unavailable. Choose the number again.")}
                  meta={
                    <Checkbox
                      checked={a.enabled !== false}
                      label={t("On")}
                      disabled={save.isPending || (!match && a.enabled === false)}
                      onChange={(on) => save.mutate({ id: d.id, alert: { ...a, enabled: on } })}
                    />
                  }
                />
              );
            })}
          </List>
        )}
        {options.length > 1 || (!choice && options.length > 0) ? (
          <Field label={t("Which number")} hint={t("Choose the exact group and number to watch.")}>
            <Select
              value={choice?.key ?? ""}
              onChange={(key) => {
                choose(key);
                setAmount(null);
                setPlain("");
              }}
              options={options.map((x) => ({ value: x.key, label: x.label }))}
            />
          </Field>
        ) : choice ? (
          <p>{choice.label}</p>
        ) : null}
        {choice ? (
          <p className="text-sm text-fg2 nums">{t("Now {amount}", { amount: readingText(choice) })}</p>
        ) : (
          <p role="alert">{t("This number isn’t available. Check the source or choose another number.")}</p>
        )}
        <Field label={t("Tell me when it")}>
          <Select value={op} onChange={setOp} options={OPS.map(([v, l]) => ({ value: v, label: t(l) }))} />
        </Field>
        <Field label={t("This number")} hint={currency ? undefined : t("A whole number")}>
          {currency ? (
            <MoneyInput
              key={choice?.key}
              value={amount}
              onChange={(v) => {
                choose(choice?.key);
                setAmount(v);
              }}
              currency={currency}
            />
          ) : (
            <Input
              disabled={!choice}
              inputMode="numeric"
              className="nums"
              value={plain}
              onChange={(e) => {
                choose(choice?.key);
                setPlain(e.target.value);
              }}
            />
          )}
        </Field>
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}
