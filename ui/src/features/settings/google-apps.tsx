import { useOp } from "@/engine";
import type { Connection } from "@/contracts";
import { AppMark } from "@/features/connections/app-mark";
import {
  googleGrant,
  googleIdentities,
  googleServices,
  grantLabel,
  grantNote,
  isGoogle,
} from "@/features/connections/google-access";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, List, Load, Row, Section, StateLabel, Status } from "@/kit";
import { openPanel } from "@/shell/panel";
import { go } from "@/shell/router";

/** Which Google account has which app, and what Google allowed. Reading this never signs in or
 * checks anything: every change happens on the app's own connection panel. */
export function GoogleApps() {
  const query = useOp("connections.list", {}, { topics: ["connections"] });
  return (
    <Section title={t("Google apps")}>
      <Load query={query}>{(all) => <Accounts all={all} />}</Load>
    </Section>
  );
}

function Accounts({ all }: { all: Connection[] }) {
  const { identities, unfinished } = googleIdentities(all);
  // With nobody signed in yet, still offer each app that has no sign-in under way.
  const unused = identities.length
    ? []
    : googleServices.filter((s) => !unfinished.some((c) => c.connector === s.id));
  return (
    <div className="flex flex-col gap-5">
      <p className="text-sm text-fg2">
        {t(
          "Direct Google sign-ins in this workspace. Each app is allowed separately. Open one to check, sign in again or disconnect it.",
        )}
      </p>
      {identities.map((person) => (
        <div key={person.key}>
          <h3 className="break-all font-medium">{person.name}</h3>
          <List aria-label={person.name}>
            {googleServices.flatMap((service) => {
              const mine = person.connections.filter((c) => c.connector === service.id);
              return mine.length
                ? mine.map((c) => <Account key={c.id} c={c} name={service.name} />)
                : [<Missing key={service.id} id={service.id} name={service.name} />];
            })}
          </List>
        </div>
      ))}
      {unfinished.length > 0 && (
        <div>
          <h3 className="font-medium">{t("Unfinished sign-ins")}</h3>
          <List aria-label={t("Unfinished sign-ins")}>
            {unfinished.map((c) => (
              <Account key={c.id} c={c} name={googleServices.find((s) => s.id === c.connector)!.name} />
            ))}
          </List>
        </div>
      )}
      {unused.length > 0 && (
        <List aria-label={t("Google apps")}>
          {unused.map((s) => (
            <Missing key={s.id} id={s.id} name={s.name} />
          ))}
        </List>
      )}
      <div className="flex flex-col items-start gap-2 text-sm text-fg2">
        <p>
          {t(
            "This shows what Google allowed at sign-in, not a test of each app. Apps linked through Composio or other tool servers use separate access and are not listed here.",
          )}
        </p>
        <Button size="sm" onClick={() => go("/connections")}>
          {t("Open Connections")}
        </Button>
      </div>
    </div>
  );
}

function Missing({ id, name }: { id: string; name: string }) {
  return (
    <Row
      lead={<AppMark id={id} />}
      title={name}
      meta={<Status tone="quiet">{t("Not connected")}</Status>}
      onOpen={() => openPanel("connector", id)}
    />
  );
}

function Account({ c, name }: { c: Connection; name: string }) {
  if (!isGoogle(c.connector)) return null;
  const grant = googleGrant(c.connector, c.scopes);
  const pending = c.state === "new" || c.state === "signing_in";
  const notes = [
    c.problem && said(c.problem),
    !pending && c.orphaned && t("Choose whose account this is before it can be used."),
    !pending && c.belongs_to && t("Used only for {name}.", { name: c.belongs_to.title }),
    !pending && grantNote(c.connector, grant),
  ].filter(Boolean);
  return (
    <Row
      lead={<AppMark id={c.connector} />}
      title={name}
      stack
      sub={notes.length > 0 && <span className="block whitespace-normal text-pretty">{notes.join(" ")}</span>}
      meta={
        pending ? (
          <Status tone="needs">{t("Setup incomplete")}</Status>
        ) : c.state !== "ready" ? (
          <StateLabel state={c.state} />
        ) : c.orphaned ? (
          <Status tone="needs">{t("Not in use")}</Status>
        ) : (
          <Status tone={grant === "full" ? "done" : "needs"}>{grantLabel(grant)}</Status>
        )
      }
      onOpen={() => openPanel("connector", c.connector)}
    />
  );
}
