import { useState } from "react";
import { t } from "@/i18n";
import { Button, Choices, Dialog } from "@/kit";

export type LauncherReview = {
  from: number;
  title: string;
  seen: string;
  ask: boolean;
  notify: boolean;
  available: boolean;
  audience: { agent: string; chat: string; group: boolean } | null;
};

export type LauncherChoices = { seen: string; ask: boolean; notify: boolean };

type Answer = "allow" | "deny";

export function DesktopUpgrade({
  copy,
  review,
  version,
  busy,
  cancel,
  save,
}: {
  copy: string;
  review: LauncherReview;
  version: number;
  busy: boolean;
  cancel: () => void;
  save: (choices: LauncherChoices) => void;
}) {
  const [ask, setAsk] = useState<Answer | undefined>(review.ask ? "allow" : undefined);
  const [notify, setNotify] = useState<Answer | undefined>(review.notify ? "allow" : undefined);
  const { audience } = review;
  const ready = !review.available || (ask && notify);
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !busy && cancel()}
      title={t("Review launcher access")}
      actions={
        <>
          <Button disabled={busy} onClick={cancel}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={busy}
            disabled={!ready}
            onClick={() =>
              save({
                seen: review.seen,
                ask: review.available && ask === "allow",
                notify: review.available && notify === "allow",
              })
            }
          >
            {t("Update launcher")}
          </Button>
        </>
      }
    >
      <div className="space-y-4 wrap-anywhere">
        <div>
          <p className="font-medium">
            <bdi>{copy}</bdi>
          </p>
          <p>{t("Open “{title}” with this shortcut.", { title: review.title })}</p>
          <p className="text-sm text-fg2">
            {version === review.from
              ? t("Version {n}", { n: version })
              : t("From version {old} to version {next}", { old: review.from, next: version })}
          </p>
        </div>
        {review.available ? (
          <>
            <section className="space-y-1">
              <h3 className="font-medium">
                {review.ask ? t("Already allowed · AI questions") : t("New access · AI questions")}
              </h3>
              <p className="text-sm text-fg2">
                {t("When you ask, the AI receives your question and the page title.")}
              </p>
              <p className="text-sm text-fg2">
                {audience
                  ? audience.group
                    ? t(
                        "If you allow questions, {agent} will use the group chat “{chat}”. Everyone there may see your question and the reply.",
                        { agent: audience.agent, chat: audience.chat },
                      )
                    : t(
                        "If you allow questions, {agent} will use the private chat “{chat}” and reply there.",
                        { agent: audience.agent, chat: audience.chat },
                      )
                  : t("The lead AI in this workspace will answer.")}
              </p>
              <Choices<Answer>
                label={t("AI questions")}
                value={ask}
                onChange={setAsk}
                options={[
                  { value: "allow", label: t("Allow questions"), disabled: busy },
                  { value: "deny", label: t("Block questions"), disabled: busy },
                ]}
              />
            </section>
            <section className="space-y-1">
              <h3 className="font-medium">
                {review.notify
                  ? t("Already allowed · Answer notifications")
                  : t("New access · Answer notifications")}
              </h3>
              <p className="text-sm text-fg2">
                {t(
                  "Show a desktop notification when an answer is ready. It won’t show the answer or allow questions.",
                )}
              </p>
              <Choices<Answer>
                label={t("Answer notifications")}
                value={notify}
                onChange={setNotify}
                options={[
                  { value: "allow", label: t("Allow notifications"), disabled: busy },
                  { value: "deny", label: t("Block notifications"), disabled: busy },
                ]}
              />
            </section>
          </>
        ) : (
          <p>
            {t(
              "The original chat is unavailable. This shortcut can only show the page. Questions and notifications will be off.",
            )}
          </p>
        )}
        <p className="text-sm text-fg2">
          {t(
            "Updating closes this launcher and applies your choices immediately. Other shortcuts stay the same.",
          )}
        </p>
      </div>
    </Dialog>
  );
}
