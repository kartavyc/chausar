import { useState } from "react";
import { useSessions, stateOf, terminalUrl } from "@/features/files/sessions";
import { t } from "@/i18n";
import { Button, List, Row, Section, Status, Time } from "@/kit";
import { go } from "@/shell/router";

/** A process continues when the terminal drawer is hidden. Link back to the
 * exact session. The command and its output stay on the terminal screen. */
export function Sessions() {
  const { enabled, sessions } = useSessions();
  const [all, more] = useState(false);
  if (!enabled || !sessions.length) return null;
  const running = sessions.filter((x) => x.state === "running");
  const ended = sessions.filter((x) => x.state !== "running");
  const visible = all ? [...running, ...ended] : [...running, ...ended].slice(0, 4);
  return (
    <Section
      title={t("Terminal activity")}
      aside={
        <Button kind="ghost" size="sm" onClick={() => go("/files?terminal=open")}>
          {t("Open terminals")}
        </Button>
      }
    >
      <List>
        {visible.map((s) => {
          const live = s.state === "running";
          const trouble = s.state === "lost" || (s.state === "exited" && !!s.exit_code);
          return (
            <Row
              key={s.id}
              title={
                s.kind === "process" && s.command.startsWith(s.title) ? t("Background command") : s.title
              }
              sub={
                <span>
                  {s.kind === "shell" ? t("Terminal") : t("Background command")} · {s.cwd || t("Files")} ·{" "}
                  <Time at={s.updated_at} />
                </span>
              }
              meta={<Status tone={live ? "working" : trouble ? "trouble" : "quiet"}>{stateOf(s)}</Status>}
              stack
              onOpen={() => go(terminalUrl(s))}
            />
          );
        })}
      </List>
      {sessions.length > 4 && (
        <Button size="sm" kind="ghost" onClick={() => more(!all)}>
          {all ? t("Show fewer") : t("Show all sessions ({n})", { n: sessions.length })}
        </Button>
      )}
    </Section>
  );
}
