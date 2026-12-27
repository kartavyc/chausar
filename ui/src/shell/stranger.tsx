/** A link asked for another Chausar. Staying is the main choice, because a link can come from anyone. */
import { canConnect, usePrivateOnly } from "@/engine/network";
import { Join } from "./join";
import { answerAsked, asked } from "@/engine/servers";
import { t } from "@/i18n";
import { Button, Dialog, StateIcon } from "@/kit";
import { useStore } from "@/kit/store";

export function Stranger() {
  const { link } = useStore(asked);
  usePrivateOnly();
  if (!link) return null;
  if (window.__CHAUSAR__ && "pair" in link)
    return <Join initial={link.pair} onClose={() => answerAsked(false)} />;
  const blocked = !canConnect(link.url);
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && answerAsked(false)}
      title={t("Open another Chausar?")}
      width="sm"
      actions={
        <>
          <Button disabled={blocked} onClick={() => answerAsked(true)}>
            {t("Open it")}
          </Button>
          <Button kind="primary" autoFocus onClick={() => answerAsked(false)}>
            {t("Stay here")}
          </Button>
        </>
      }
    >
      <p className="rounded-md bg-inner px-3 py-2.5 font-mono text-sm wrap-anywhere">{link.url}</p>
      <p className="mt-3 flex gap-2">
        <StateIcon tone="needs" className="mt-0.5" />
        {blocked
          ? t("This address is blocked. Ask for an invitation with a private IP address.")
          : t("This link leads to a different Chausar. Whoever runs it sees everything you type there.")}
      </p>
    </Dialog>
  );
}
