/**
 * What the engine would tell by itself and Home has no other place for: a flood of enquiries on a
 * website's form. Shown while it is news (a day), each opening the enquiries it is about.
 */
import { useOp } from "@/engine";
import { language, t } from "@/i18n";
import { List, Row, Section } from "@/kit";
import { openPanel } from "@/shell/panel";
import { destination } from "./notice-destination";

export function Notices() {
  const now = useOp(
    "notices.list",
    { language: language() },
    { topics: ["sites", "providers", "routines"], every: 30_000 },
  );
  const list = now.data?.list ?? [];
  const floods = list.filter((n) => n.kind === "enquiries");
  const signIns = list.filter((n) => n.kind === "ai_sign_in");
  return (
    <>
      {signIns.length > 0 && (
        <Section title={t("AI settings")}>
          <List>
            {signIns.map((n) => {
              const to = destination(n);
              return to && <Row key={n.key} title={n.title} sub={n.body} to={to} />;
            })}
          </List>
        </Section>
      )}
      {floods.length > 0 && (
        <Section title={t("Your website")}>
          <List>
            {floods.map((n) => (
              <Row
                key={n.key}
                title={n.title}
                sub={n.body}
                onOpen={() =>
                  openPanel("enquiries", new URLSearchParams(n.path.split("?")[1]).get("enquiries") ?? "")
                }
              />
            ))}
          </List>
        </Section>
      )}
    </>
  );
}
