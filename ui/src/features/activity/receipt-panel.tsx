import type { Receipt } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Code, Facts, Load, StateLabel, Time, full } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { ReceiptPrice } from "../content/spend";
import { Settle } from "./settle";

/** Proof of one thing done outside Chausar. An interrupted action may need an owner decision or provider confirmation. */
export default function ReceiptPanel({ id }: PanelProps) {
  const receipt = useOp("receipts.get", { id });
  return (
    <Panel title={t("Outside action")}>
      <Load query={receipt}>
        {(r) => (
          <div className="flex flex-col gap-5">
            <div>
              <p className="text-read font-medium">
                {r.tool === "content.generate" ? t("Media order") : said(r.summary)}
              </p>
              {r.tool === "content.generate" && isRecord(r.request) && words(r.request.prompt) && (
                <p className="whitespace-pre-wrap wrap-anywhere">{words(r.request.prompt)}</p>
              )}
              <p className="mt-1 flex items-center gap-3 text-sm text-mute">
                <StateLabel state={r.state} />
                <Time at={r.updated_at} />
              </p>
            </div>
            <Settle receipt={r} />
            <Facts
              rows={[
                [t("Started"), full(r.created_at)],
                [t("Done with"), r.tool !== "content.generate" && r.tool],
                [t("Tries"), r.attempts],
                [t("Problem"), said(r.error)],
              ]}
            />
            {r.tool === "content.generate" && r.key.startsWith("content-gen:") && (
              <ReceiptPrice receipt={r} id={r.key.slice("content-gen:".length)} />
            )}
            {["mail.send", "gmail.send", "outlook.send"].includes(r.tool) ? (
              <MailDetails receipt={r} />
            ) : r.tool === "content.generate" ? (
              <details>
                <summary className="cursor-pointer text-sm">{t("Technical details")}</summary>
                <p>{said(r.summary)}</p>
                <Facts rows={[[t("Tool"), r.tool]]} />
                <Details receipt={r} />
              </details>
            ) : (
              <Details receipt={r} />
            )}
          </div>
        )}
      </Load>
    </Panel>
  );
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function words(value: unknown) {
  return typeof value === "string" && value.trim() ? value : undefined;
}

// Mail requests contain file contents, and the engine can withhold the entire request.
// Only show the recorded message fields, never a raw request or provider response.
function MailDetails({ receipt: { request, state } }: { receipt: Receipt }) {
  const owner = useOwner();
  if (!isRecord(request)) return null;
  const to = words(request.to);
  if (!to) return null;
  const names = Array.isArray(request.attachments)
    ? request.attachments.filter(isRecord).flatMap((file) => words(file.name) ?? [])
    : [];
  const text = words(request.text);
  return (
    <section className="min-w-0 space-y-2">
      <h3 className="font-medium">{state === "confirmed" ? t("What was sent") : t("What was attempted")}</h3>
      <Facts
        rows={[
          [t("To"), to],
          [t("Cc"), words(request.cc)],
          [t("Bcc"), owner && words(request.bcc)],
          [t("Subject"), words(request.subject)],
          [
            t("Attachments"),
            names.length > 0 && (
              <ul key="attachments">
                {names.map((name, index) => (
                  <li key={index}>
                    <bdi>{name}</bdi>
                  </li>
                ))}
              </ul>
            ),
          ],
          [
            t("Message"),
            text && (
              <p key="message" dir="auto" className="whitespace-pre-wrap">
                {text}
              </p>
            ),
          ],
        ]}
      />
    </section>
  );
}

function Details({ receipt: r }: { receipt: Receipt }) {
  return (
    <>
      <Detail title={t("What was sent")} value={r.request} />
      <Detail title={t("What came back")} value={r.response} />
    </>
  );
}

function Detail({ title, value }: { title: string; value: unknown }) {
  if (value === null || value === undefined) return null;
  return (
    <section>
      <h3 className="mb-1 text-sm text-mute">{title}</h3>
      <Code value={value} />
    </section>
  );
}
