import { t } from "@/i18n";

const sources = [
  ["OpenAI", "https://openai.com/policies/terms-of-use/"],
  ["OpenAI API", "https://openai.com/policies/services-agreement/"],
  ["Claude", "https://www.anthropic.com/legal/consumer-terms"],
  ["Anthropic API", "https://www.anthropic.com/legal/commercial-terms"],
  ["Gemini API", "https://ai.google.dev/gemini-api/terms"],
  ["OpenRouter", "https://openrouter.ai/terms"],
];
export function AccountGuide() {
  return (
    <details className="mt-3 text-sm text-fg2">
      <summary className="cursor-pointer font-medium">{t("Whose account and limits apply?")}</summary>
      <div className="mt-2 flex flex-col gap-2 rounded-lg border border-line p-3">
        <p>
          {t(
            "A program uses its sign-in on the computer running Chausar. A named account uses the key you added. Teammates and background jobs may use that account too.",
          )}
        </p>
        <p>
          {t(
            "Check the provider’s rules for shared and automated work. A successful sign-in does not confirm permission. For a custom server, ask its operator about data use and charges.",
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
