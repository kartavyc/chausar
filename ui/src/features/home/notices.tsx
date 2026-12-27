/**
 * What the engine would tell by itself and Home has no other place for: a flood of enquiries on a
 * website's form. Shown while it is news (a day), each opening the enquiries it is about.
 */
import { useOp } from "@/engine";
import { language, t } from "@/i18n";
import { List, Row, Section } from "@/kit";
import { openPanel } from "@/shell/panel";

export function Notices() {
  const now = useOp("notices.list", { language: language() }, { topics: ["sites"] });
  const floods = (now.data?.list ?? []).filter((n) => n.kind === "enquiries");
  if (!floods.length) return null;
  return (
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
  );
}
