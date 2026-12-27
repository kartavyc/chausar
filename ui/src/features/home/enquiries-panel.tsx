/**
 * The enquiries of one website, those put aside first. What a visitor typed is outside text: it is
 * shown as written, apart from Chausar's own words, and never acted on.
 */
import type { Enquiry } from "@/contracts";
import { useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Empty, Load, full } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";

const HIDDEN = new Set(["lang", "consent"]);

/** The form's own questions by name; anything else as the form named it. */
const label = (k: string): string =>
  k === "name"
    ? t("Name")
    : k === "phone"
      ? t("Phone")
      : k === "email"
        ? t("Email")
        : k === "message"
          ? t("Message")
          : k;

function Written({ e }: { e: Enquiry }) {
  // What the visitor typed comes wrapped as outside text: `{untrusted, said_by, fields}`.
  const raw = (e.fields ?? {}) as Record<string, unknown>;
  const typed = (typeof raw.fields === "object" && raw.fields ? raw.fields : raw) as Record<string, unknown>;
  const fields = Object.entries(typed).filter(
    ([k, v]) => !HIDDEN.has(k) && typeof v === "string" && v.trim(),
  );
  return (
    <li className="border-b border-line py-3 last:border-0">
      <p className="text-sm text-mute">
        {full(e.received_at)}
        {e.aside ? ` · ${t("Put aside")}` : ""}
      </p>
      <dl className="mt-1 grid grid-cols-[auto_1fr] gap-x-3 text-sm">
        {fields.map(([k, v]) => (
          <div key={k} className="contents">
            <dt className="text-fg2">{label(k)}</dt>
            <dd className="break-words">{String(v)}</dd>
          </div>
        ))}
      </dl>
    </li>
  );
}

export default function EnquiriesPanel({ id }: PanelProps) {
  const q = useOp("sites.enquiries", { site_id: id });
  return (
    <Panel title={t("Enquiries from your website")}>
      <Load query={q}>
        {(list) => {
          const aside = list.filter((e) => e.aside);
          const rest = list.filter((e) => !e.aside);
          if (!list.length) return <Empty title={t("No enquiries yet")} />;
          return (
            <div className="flex flex-col gap-6">
              <p className="text-sm text-fg2">
                {t("As the visitors wrote them. Nothing here is acted on by itself.")}
              </p>
              {aside.length > 0 && (
                <section>
                  <h3 className="font-medium">{tn(aside.length, "One put aside", "{n} put aside")}</h3>
                  <ul>
                    {aside.map((e) => (
                      <Written key={e.id} e={e} />
                    ))}
                  </ul>
                </section>
              )}
              {rest.length > 0 && (
                <section>
                  <h3 className="font-medium">{t("Received as usual")}</h3>
                  <ul>
                    {rest.map((e) => (
                      <Written key={e.id} e={e} />
                    ))}
                  </ul>
                </section>
              )}
            </div>
          );
        }}
      </Load>
    </Panel>
  );
}
