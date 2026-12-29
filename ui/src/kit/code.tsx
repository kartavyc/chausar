import { Check, Copy } from "lucide-react";
import { useState } from "react";
import { t } from "@/i18n";
import { IconButton } from "./button";
import { replyCode } from "./reply-code";
import { cx } from "./cx";

export function CopyButton({
  text,
  label = t("Copy"),
  className,
}: {
  text: string;
  label?: string;
  className?: string;
}) {
  const [done, setDone] = useState(false);
  return (
    <IconButton
      size="sm"
      icon={done ? Check : Copy}
      label={done ? t("Copied") : label}
      className={className}
      onClick={() => {
        void navigator.clipboard.writeText(text).then(() => {
          setDone(true);
          setTimeout(() => setDone(false), 1500);
        });
      }}
    />
  );
}

/** Exact text: code, JSON, a command, an error for support. Scrolls inside itself. */
export function Code({
  value,
  className,
  tall,
  language,
}: {
  value: unknown;
  language?: string;
  className?: string;
  tall?: boolean;
}) {
  const text = typeof value === "string" ? value : JSON.stringify(value, null, 2);
  return (
    <div className={cx("group/code relative rounded-md border border-line bg-inner", className)}>
      <pre
        tabIndex={0}
        role={language ? "region" : undefined}
        aria-label={language ? t("Code") : undefined}
        className={cx(
          "overflow-auto p-3 font-mono text-xs leading-5",
          language && "pr-10 focus-visible:-outline-offset-2",
          tall ? "max-h-[60vh]" : "max-h-72",
        )}
      >
        {language ? replyCode(text, language) : text}
      </pre>
      <CopyButton
        text={text}
        className="absolute right-1 top-1 bg-inner! opacity-0 focus-visible:opacity-100 group-hover/code:opacity-100 touch:opacity-100"
      />
    </div>
  );
}
