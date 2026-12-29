import { t } from "@/i18n";

const sources = [
  ["Codex", "https://developers.openai.com/codex/auth/"],
  ["OpenAI", "https://openai.com/policies/terms-of-use/"],
  ["OpenAI API", "https://openai.com/policies/services-agreement/"],
  ["Claude Code", "https://code.claude.com/docs/en/legal-and-compliance"],
  ["Claude", "https://www.anthropic.com/legal/consumer-terms"],
  ["Anthropic API", "https://www.anthropic.com/legal/commercial-terms"],
  ["Gemini API", "https://ai.google.dev/gemini-api/terms"],
  ["OpenCode Go", "https://opencode.ai/docs/console/go/"],
  ["OpenRouter", "https://openrouter.ai/terms"],
];
export function AccountGuide() {
  return (
    <details className="mt-3 text-sm text-fg2">
      <summary className="cursor-pointer font-medium">{t("Whose account and limits apply?")}</summary>
      <div className="mt-2 flex flex-col gap-2 rounded-lg border border-line p-3">
        <p>
          {t(
            "Use your own sign-in for Codex or Claude Code. Keep personal logins private. For team work, use a connection your provider allows everyone involved to use.",
          )}
        </p>
        <p>
          {t(
            "A program uses the account on the computer running Chausar. Anyone with access to that connection, including a scheduled task, can use its allowance.",
          )}
        </p>
        <p>
          {t(
            "An API key can have its own bill. Before connecting one, check who can use it, what the provider charges and where customer details go.",
          )}
        </p>
        <div className="flex flex-wrap gap-x-4 gap-y-2">
          {sources.map(([label, url]) => (
            <a key={url} className="underline underline-offset-2" href={url} target="_blank" rel="noreferrer">
              {label}
            </a>
          ))}
        </div>
      </div>
    </details>
  );
}
