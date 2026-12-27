import { useRef } from "react";
import { FileUser, Lightbulb, Store } from "lucide-react";
import { t } from "@/i18n";
import { useAgents } from "@/features/agents/use-agents";
import { Composer, type ComposerHandle, useDraftText, useSetDraft } from "@/features/chat/composer";
import { useStartChat } from "@/features/chat/send";
import { NoAiYet } from "@/features/ai/no-ai-yet";

export function StartPlan() {
  const { team } = useAgents();
  const box = useRef<ComposerHandle>(null);
  const draft = useDraftText("plan");
  const set = useSetDraft("plan");
  const start = useStartChat();
  const choices = [
    {
      icon: Lightbulb,
      label: t("Find a way to earn more"),
      text: t(
        "Help me find a way to earn more. Start with what you already know about me and ask one question at a time. Show me different buyers and evidence of demand before we choose a direction.",
      ),
    },
    {
      icon: Store,
      label: t("Grow an existing business"),
      text: t(
        "Help me grow my business. Ask one question at a time about my customers, sales and delivery. Find the biggest bottleneck, then propose a seven-day test with daily actions, owners, costs and a measure of success. Leave unknown amounts open.",
      ),
    },
    {
      icon: FileUser,
      label: t("Use my CV or LinkedIn export"),
      text: t(
        "Read my CV or LinkedIn export. Check what you understood with me, then research who would pay for these skills. Ask before choosing a path and building a plan.",
      ),
      file: true,
    },
  ];
  return (
    <section className="mt-7 [&_textarea]:min-h-24">
      <h2 className="text-2xl font-semibold tracking-tight">{t("What do you want to earn from?")}</h2>
      <p className="mb-6 mt-2 text-fg2">
        {t(
          "Start with a skill, a business you already run or a goal. We’ll work through the details together.",
        )}
      </p>
      <Composer
        draftKey="plan"
        placeholder={t("Describe your work or attach a file")}
        team={team}
        ref={box}
        onSend={(d) => start(d)}
      />
      <NoAiYet />
      {!draft && (
        <div className="mt-6 divide-y divide-line">
          {choices.map(({ icon: Icon, label, text, file }) => (
            <button
              key={label}
              className="flex w-full items-center gap-3 py-4 text-left font-medium hover:underline"
              type="button"
              onClick={() => {
                set(text);
                box.current?.focus();
                if (file) box.current?.pick();
              }}
            >
              <Icon size={18} aria-hidden className="text-accent-text" />
              {label}
            </button>
          ))}
        </div>
      )}
    </section>
  );
}
