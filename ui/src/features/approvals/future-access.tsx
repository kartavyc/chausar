import type { Approval, Remember } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { everyone } from "./who";

/** The standing rule names the operation, not the reviewed file, content or sending account. */
export function FutureAccess({
  approval: a,
  scope,
  name,
}: {
  approval: Approval;
  scope: Remember;
  name: string;
}) {
  const recipients = scope === "same" ? everyone(a.facts) : [];
  const place = scope === "same" && !recipients.length ? a.facts.place : null;
  return (
    <div className="space-y-1 text-sm text-fg2">
      <p className="font-medium text-fg">{t("Approve this request and allow future requests")}</p>
      {a.tool === "files.write" ? (
        <p>
          {t(
            "{name} can create or replace any file in this workspace across chats, including linked folders.",
            { name },
          )}
        </p>
      ) : (
        <>
          <p>
            {t("{name} can repeat this action with different details using any available account.", { name })}
          </p>
          <p className="font-medium">{said(a.title)}</p>
          {place ? (
            <p>{t("Anyone reached by this control at {place}", { place })}</p>
          ) : recipients.length ? (
            <>
              <p>{t("Any of these recipients")}</p>
              <ul>
                {recipients.map((address, i) => (
                  <li key={i}>
                    <bdi>{address}</bdi>
                  </li>
                ))}
              </ul>
            </>
          ) : (
            <p>{t("This can apply to anyone and anything in this workspace.")}</p>
          )}
        </>
      )}
      <p>{t("There is no end date. You can remove this rule in Permissions.")}</p>
    </div>
  );
}
