import { type FormEvent, useEffect, useRef, useState } from "react";
import type {
  BillingConnection,
  BillingSnapshot,
  ManagedOffer,
  ManagedReview,
  ManagedServer,
  ManagedSpec,
} from "@/contracts";
import { asError, EngineError, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Input, Select, bytes, full, money, toast } from "@/kit";
import { Link } from "@/shell/router";

function size(s: ManagedSpec) {
  return t("{cpu} vCPU · {memory} MiB memory · {storage} GiB storage", {
    cpu: s.vcpus,
    memory: s.memory_mib,
    storage: s.storage_gib,
  });
}

function policy(s: ManagedSpec) {
  return [
    s.idle_minutes
      ? t("Sleep after {minutes} idle minutes", { minutes: s.idle_minutes })
      : t("No automatic sleep"),
    s.wake_on_use ? t("Wake on use") : t("Manual wake"),
  ].join(" · ");
}

function change(o: ManagedOffer) {
  return {
    provision: t("Provision server"),
    storage: t("Increase storage"),
    policy: t("Change sleep settings"),
    sleep: t("Put server to sleep"),
    wake: t("Wake server"),
  }[o.kind];
}

function costs(o: ManagedOffer) {
  return t("{now} due now · {monthly} per month after the change, including tax", {
    now: money(o.due_now, { exact: true }),
    monthly: money(o.monthly, { exact: true }),
  });
}

export function Terms({ offer }: { offer: ManagedOffer }) {
  const s = offer.target;
  return (
    <div className="space-y-1">
      <p className="font-medium">
        {change(offer)} · <bdi>{s.plan}</bdi> · <bdi>{s.location}</bdi>
      </p>
      <p>{size(s)}</p>
      <p>{policy(s)}</p>
      <p className="font-semibold tabular-nums">{costs(offer)}</p>
    </div>
  );
}

export function reportOnly(m: ManagedServer) {
  const r = m.local?.receipt;
  if (r?.state === "uncertain" || r?.state === "sending")
    return t("Check this order with the provider before making another change.");
  if (r?.state === "confirmed" && r.generation === m.generation)
    return t("Order accepted. Waiting for the provider to update the server.");
  if (!m.local?.host_owner) return t("Only the owner on the host can order changes.");
  if (!m.offers.length) return t("The provider has no changes available here.");
}

export function Report({ server: m }: { server: ManagedServer }) {
  const s = m.current;
  const r = m.local?.receipt;
  const state = {
    vacant: t("No managed server yet"),
    provisioning: t("Provisioning"),
    running: t("Running"),
    sleeping: t("Sleeping"),
    waking: t("Waking"),
    suspending: t("Going to sleep"),
    updating: t("Updating"),
    failed: t("Failed"),
  }[m.state];
  const reason = reportOnly(m);
  return (
    <div className="space-y-2">
      <h3 className="font-semibold">{state}</h3>
      {s && (
        <div>
          <p>
            <bdi>{s.plan}</bdi> · <bdi>{s.location}</bdi> · {size(s)}
          </p>
          <p>{policy(s)}</p>
          <p>
            {t("Disk space used")} · {m.used_bytes == null ? t("Not reported") : bytes(m.used_bytes)}
          </p>
        </div>
      )}
      {r && (
        <div className="space-y-1 rounded-lg bg-hover p-3 text-sm">
          <p>{t("Last order · Receipt {id}", { id: r.id })}</p>
          <p>
            {
              {
                confirmed: t("Confirmed"),
                uncertain: t("Uncertain"),
                failed: t("Failed"),
                sending: t("Sending"),
                not_done: t("Not done"),
              }[r.state]
            }
          </p>
          {r.reference && <p>{t("Provider reference · {reference}", { reference: r.reference })}</p>}
          <Terms offer={r.offer} />
        </div>
      )}
      {reason && <p role="status">{reason}</p>}
    </div>
  );
}

type Props = {
  connection: BillingConnection;
  view: BillingSnapshot;
  onError: (error: EngineError) => void;
  refresh: () => void;
};

export function Managed(props: Props) {
  const { view } = props;
  const m = view.managed;
  return (
    <div className="space-y-3">
      <p className="text-sm text-fg2">{t("Provider report · {time}", { time: full(view.as_of) })}</p>
      {m ? (
        <>
          <Report server={m} />
          {!reportOnly(m) && <Choices {...props} server={m} />}
        </>
      ) : (
        <p>{t("This provider does not report managed servers.")}</p>
      )}
      {view.actions.length > 0 && (
        <Link className="text-accent-text underline" to="/settings/billing">
          {t("For actions completed on the provider’s site, open Plans and credits.")}
        </Link>
      )}
    </div>
  );
}

export function choices(offers: ManagedOffer[], plan: string, location: string) {
  const plans = [...new Set(offers.map((o) => o.target.plan))];
  const byPlan = offers.filter((o) => o.target.plan === plan);
  const locations = [...new Set(byPlan.map((o) => o.target.location))];
  return { plans, locations, available: byPlan.filter((o) => o.target.location === location) };
}

function Choices({ server, connection, view, onError, refresh }: Props & { server: ManagedServer }) {
  const call = useCall();
  const [plan, setPlan] = useState(server.current?.plan ?? "");
  const [location, setLocation] = useState(server.current?.location ?? "");
  const [id, select] = useState("");
  const [pending, busy] = useState(false);
  const [quote, show] = useState<{ review: ManagedReview; expires: number }>();
  const review = quote?.review;
  const field = useRef<HTMLInputElement>(null);
  const { plans, locations, available } = choices(server.offers, plan, location);
  const selected = available.find((o) => o.id === id);
  const option = (value: string) => ({ value, label: value });
  useEffect(() => {
    if (!quote) return;
    const timer = setTimeout(() => show(undefined), quote.expires - performance.now());
    return () => clearTimeout(timer);
  }, [quote]);

  async function verify(offer: ManagedOffer) {
    busy(true);
    const started = performance.now();
    try {
      const result = await call("billing.server_review", {
        connection: connection.id,
        revision: view.revision,
        offer: offer.id,
      });
      const r = result.request;
      if (
        result.connection !== connection.id ||
        r.account !== connection.account ||
        r.server !== connection.server ||
        r.revision !== view.revision ||
        r.generation !== server.generation ||
        JSON.stringify(r.offer) !== JSON.stringify(offer) ||
        !Number.isSafeInteger(result.remaining_ms) ||
        result.remaining_ms > 60000 ||
        result.remaining_ms <= performance.now() - started
      )
        throw new EngineError({ code: "conflict", message: t("Refresh to check the billing account.") });
      show({ review: result, expires: started + result.remaining_ms });
    } catch (e) {
      onError(asError(e));
    } finally {
      busy(false);
    }
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (pending || !field.current || !review || !quote || quote.expires <= performance.now()) return;
    const token = field.current.value.trim();
    field.current.value = "";
    busy(true);
    try {
      await call("billing.server_order", { review, token });
      toast(t("Order accepted. Check the provider report for progress."));
      refresh();
    } catch (e) {
      onError(asError(e));
    }
  }

  if (review)
    return (
      <form onSubmit={(e) => void submit(e)} className="space-y-3 rounded-lg border border-line p-3">
        <Terms offer={review.request.offer} />
        <p>
          {t("Review expires at {time}. Confirming places this order with {provider}.", {
            time: full(review.request.expires_at),
            provider: connection.origin,
          })}
        </p>
        <Field
          label={t("Order token")}
          hint={t("Use a separate token for this order. Chausar will not save it.")}
        >
          <Input ref={field} required type="password" disabled={pending} autoComplete="off" />
        </Field>
        <div className="flex flex-wrap gap-2">
          <Button kind="primary" type="submit" busy={pending}>
            {t("Confirm order and charges")}
          </Button>
          <Button type="button" disabled={pending} onClick={() => show(undefined)}>
            {t("Cancel")}
          </Button>
        </div>
      </form>
    );
  return (
    <div className="space-y-3">
      {!server.current && (
        <div className="grid gap-3 sm:grid-cols-2">
          <Field label={t("Server plan")}>
            <Select
              value={plan}
              options={plans.map(option)}
              disabled={pending}
              onChange={(p) => {
                setPlan(p);
                setLocation("");
                select("");
              }}
            />
          </Field>
          <Field label={t("Server location")}>
            <Select
              value={location}
              options={locations.map(option)}
              disabled={pending || !plan}
              onChange={(l) => {
                setLocation(l);
                select("");
              }}
            />
          </Field>
        </div>
      )}
      {available.length > 0 && (
        <Field label={t("Size, storage and sleep settings")}>
          <Select
            value={id}
            disabled={pending}
            onChange={select}
            options={available.map((o) => ({
              value: o.id,
              label: [change(o), size(o.target)].join(" · "),
              hint: [policy(o.target), costs(o)].join(" · "),
            }))}
          />
        </Field>
      )}
      {selected && (
        <>
          <Terms offer={selected} />
          <Button busy={pending} onClick={() => void verify(selected)}>
            {t("Review server order")}
          </Button>
        </>
      )}
    </div>
  );
}
