import { Laptop, Link2, Plus, Server } from "lucide-react";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { Button, Dialog } from "@/kit";
import { Join } from "@/shell/join";
import { LinuxServerSetup } from "./linux-server-setup";

export function ComputerPicker({
  name,
  local,
  busy = false,
  setupOnly,
  children,
}:
  | { setupOnly: true; name?: never; local?: never; busy?: never; children?: never }
  | { setupOnly?: false; name: string; local: boolean; busy: boolean; children?: ReactNode }) {
  const [view, show] = useState<"pick" | "setup" | "join" | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const setup = useRef<HTMLButtonElement>(null);
  const back = useRef(false);
  const handingOff = useRef(false);
  useLayoutEffect(() => {
    if (view === "pick" && back.current) {
      setup.current?.focus();
      back.current = false;
    }
  }, [view]);
  const close = () => show(null);
  const Icon = setupOnly ? Server : children ? (local ? Laptop : Server) : Plus;
  return (
    <>
      <button
        ref={trigger}
        type="button"
        onClick={() => {
          handingOff.current = false;
          show(setupOnly ? "setup" : "pick");
        }}
        aria-haspopup="dialog"
        className="flex min-w-0 max-w-full items-center gap-2 rounded-md px-2 py-1 text-sm text-fg2 hover:bg-hover hover:text-fg"
        title={children ? name : undefined}
      >
        <Icon aria-hidden size={15} className="shrink-0" />
        {children && (
          <>
            <bdi className="truncate">{name}</bdi>
            <span aria-hidden>·</span>
          </>
        )}
        <span className="shrink-0 font-medium text-accent-text">
          {setupOnly ? t("Set up a Linux server") : children ? t("All computers") : t("Add a computer")}
        </span>
      </button>
      {(view === "pick" || view === "setup") && (
        <Dialog
          open
          returnTo={trigger}
          onOpenChange={(value) => {
            if (!value && !busy) close();
          }}
          onCloseAutoFocus={(event) => {
            if (handingOff.current) event.preventDefault();
          }}
          title={
            view === "setup"
              ? t("Set up a Linux server")
              : children
                ? t("Agents on all computers")
                : t("Add a computer")
          }
          about={
            view === "setup"
              ? t("Run these commands yourself to set up a Chausar server you own.")
              : children
                ? t(
                    "Expand a computer to see its agents. A new chat stays in the chosen workspace and starts with an empty draft.",
                  )
                : undefined
          }
          actions={
            <>
              {view === "setup" ? (
                <Button
                  kind="ghost"
                  onClick={() => {
                    if (setupOnly) return close();
                    back.current = true;
                    show("pick");
                  }}
                >
                  {t("Back")}
                </Button>
              ) : (
                <Button ref={setup} icon={Server} disabled={busy} onClick={() => show("setup")}>
                  {t("Set up a Linux server")}
                </Button>
              )}
              <Button
                kind={view === "setup" ? "primary" : "plain"}
                icon={Link2}
                disabled={busy}
                onClick={() => {
                  handingOff.current = true;
                  show("join");
                }}
              >
                {t("Join by invitation")}
              </Button>
            </>
          }
        >
          {view === "setup" ? <LinuxServerSetup /> : children}
        </Dialog>
      )}
      {view === "join" && <Join onClose={close} returnTo={trigger} />}
    </>
  );
}
