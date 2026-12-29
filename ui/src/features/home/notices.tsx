import type { NoticeLine } from "@/contracts";
import { t } from "@/i18n";
import { List, Row, Section } from "@/kit";
import { destination } from "./notice-destination";

/** Approvals, assignments and findings already appear under their own names. */
export function homeNotices(list: NoticeLine[]) {
  return list.filter(
    (n) =>
      (n.kind === "enquiries" || n.kind === "ai_sign_in" || n.kind === "routine_failed") && destination(n),
  );
}

export function Notice({ item }: { item: NoticeLine }) {
  const title =
    item.kind === "enquiries"
      ? t("Your website")
      : item.kind === "ai_sign_in"
        ? t("AI settings")
        : t("Routines");
  return (
    <Section title={title}>
      <List>
        <Row stack title={item.title} sub={item.body} to={destination(item)} />
      </List>
    </Section>
  );
}
