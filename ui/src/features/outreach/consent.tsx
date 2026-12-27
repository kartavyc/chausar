import { CircleSlash } from "lucide-react";
import { useEffect, useState } from "react";
import type { ConsentRecord } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Empty, Facts, List, Load, Row, SearchField, Status, Time, full, nice } from "@/kit";
import { useQueryValue } from "@/shell/router";
import { Frame } from "./frame";
import { TOPICS, purposeOf, sourceOf } from "./words";

/** What each person agreed to or refused, in their words. Records are added and never changed. */
export default function ConsentScreen() {
  const [who, setWho] = useQueryValue("who");
  const [typed, setTyped] = useState(who ?? "");
  useEffect(() => {
    const h = setTimeout(() => setWho(typed.trim() || null), 400);
    return () => clearTimeout(h);
  }, [typed, setWho]);
  const q = useOp("consent.history", { address: who, limit: 200 }, { topics: TOPICS, keep: true });
  return (
    <Frame
      tools={
        <SearchField
          value={typed}
          onChange={setTyped}
          placeholder={t("Email address or phone number")}
          className="w-72 narrow:w-full"
        />
      }
    >
      <Load
        query={q}
        empty={
          <Empty title={who ? t("Nothing on record for them") : t("No consent on record yet")}>
            {t("When someone agrees to hear from you or asks you to stop, their exact words are kept here.")}
          </Empty>
        }
      >
        {(all) => (
          <List aria-label={t("Consent")}>
            {all.map((r) => (
              <Record key={r.id} r={r} withWho={!who} />
            ))}
          </List>
        )}
      </Load>
    </Frame>
  );
}

function Record({ r, withWho }: { r: ConsentRecord; withWho: boolean }) {
  const [open, setOpen] = useState(false);
  const what = purposeOf(r.purpose);
  return (
    <Row
      onOpen={() => setOpen(!open)}
      title={
        withWho && r.address ? `${r.address} · ${what}${r.channel ? ` · ${nice(r.channel)}` : ""}` : what
      }
      sub={r.evidence.text ? `“${r.evidence.text}”` : sourceOf(r.evidence.source)}
      meta={
        <>
          <Status tone={r.granted ? "done" : "quiet"} icon={r.granted ? undefined : CircleSlash}>
            {r.granted ? t("Agreed") : t("Refused")}
          </Status>
          <Time at={r.evidence.at ?? r.recorded_at} />
        </>
      }
    >
      {open && (
        <div className="pb-4">
          <Facts
            rows={[
              [t("Words"), r.evidence.text],
              [t("Where"), sourceOf(r.evidence.source)],
              [t("Version shown"), r.evidence.version],
              [
                t("Said by"),
                r.evidence.given_by === "person"
                  ? t("The person themselves")
                  : t("Someone else, or not stated"),
              ],
              [t("Channel"), r.channel ? nice(r.channel) : r.granted ? t("Not stated") : t("Every channel")],
              [t("Said"), full(r.evidence.at ?? r.recorded_at)],
              [t("Until"), r.valid_until && full(r.valid_until)],
              [t("Recorded"), full(r.recorded_at)],
            ]}
          />
        </div>
      )}
    </Row>
  );
}
