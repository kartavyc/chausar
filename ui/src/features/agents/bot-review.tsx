import type { AgentBundle } from "@/contracts";
import { t, tn } from "@/i18n";
import type { BotReview } from "./bot-exchange";

export function BotSetupReview({ setup, bundle }: { setup: BotReview; bundle: AgentBundle }) {
  return (
    <section className="flex flex-col gap-2 rounded-lg border border-line p-3 text-sm wrap-anywhere">
      <h3 className="font-semibold">
        {setup.source === "rakazo" ? t("Rakazo bot setup") : t("Grok Bot setup")}
      </h3>
      <p>
        {setup.source === "rakazo"
          ? t(
              "This export includes the bot profile. Memory, routines, files, conversation history and appearance stay behind. Rakazo's bot export has no group or app list.",
            )
          : t(
              "Only the profiles are added. Memory, user facts, skills, routines, workspace files and conversation history stay behind.",
            )}
      </p>
      {setup.groups.length > 0 && (
        <>
          <h4 className="font-semibold">{t("Groups in the export")}</h4>
          <p>{t("Create groups separately after adding the agents.")}</p>
          <ul className="list-disc pl-5">
            {setup.groups.map(({ name, members, missing }, i) => (
              <li key={i}>
                <bdi>{name}</bdi>
                {members.length > 0 && (
                  <ul className="list-disc pl-5">
                    {members.map((member) => (
                      <li key={member}>
                        <bdi>{bundle.agents[member]?.agent.name?.trim() || t("Unnamed agent")}</bdi>
                      </li>
                    ))}
                  </ul>
                )}
                {missing > 0 && (
                  <p>
                    {tn(
                      missing,
                      "One member is missing from this export.",
                      "{n} members are missing from this export.",
                    )}
                  </p>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

export function BotAppRequirements({ apps }: { apps: string[] }) {
  if (!apps.length) return null;
  return (
    <div className="rounded-md border border-line p-3 text-sm wrap-anywhere">
      <h4 className="font-semibold">{t("Apps to set up separately")}</h4>
      <ul className="list-disc pl-5">
        {apps.map((app) => (
          <li key={app}>
            <bdi>{app}</bdi>
          </li>
        ))}
      </ul>
      <p>{t("Adding this agent creates no app connections or permissions.")}</p>
    </div>
  );
}
