import { useOp } from "@/engine";
import { t } from "@/i18n";
import { List, Load, Row, Section } from "@/kit";
import { channelWords } from "./words";

/** Where posts can go, and what is true of each place today. */
export function Channels() {
  const channels = useOp("social.channels", {});
  return (
    <Section title={t("Where posts can go")}>
      <Load query={channels}>
        {(v) => (
          <List>
            {v.channels.map((c) => {
              const words = channelWords(c.id);
              const accounts = c.accounts.map((a) => (a.client ? `${a.name}, ${a.client}` : a.name));
              return (
                <Row
                  key={c.id}
                  title={c.name}
                  sub={accounts.length > 0 ? accounts.join(" · ") : undefined}
                  stack
                >
                  <p className="mt-1 text-fg2">{words.says}</p>
                  <p className="mt-1 text-mute">{t("You bring: {needs}", { needs: words.needs })}</p>
                </Row>
              );
            })}
          </List>
        )}
      </Load>
    </Section>
  );
}
