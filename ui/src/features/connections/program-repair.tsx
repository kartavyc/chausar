import { useState } from "react";
import { useAction, useCurrentServer, useHasAll, useOp, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input } from "@/kit";

type Props = { id: string; refresh: () => Promise<unknown> };

export function ProgramRepair(props: Props) {
  const available = useHasAll(["mcp.review_program", "mcp.install_program"]);
  const server = useCurrentServer();
  const online = useStatus().state === "online";
  if (!available || !online || globalThis.window?.__CHAUSAR__?.url !== server.url) return null;
  return <LocalRepair key={server.url} {...props} />;
}

function LocalRepair({ id, refresh }: Props) {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const [path, setPath] = useState("");
  const [open, setOpen] = useState(false);
  const review = useAction("mcp.review_program", { quiet: true });
  const install = useAction("mcp.install_program", { quiet: true, onSuccess: refresh });
  if (!me.data?.host_owner || me.error) return null;
  if (!open) {
    return (
      <div>
        <Button size="sm" onClick={() => setOpen(true)}>
          {t("Replace local program")}
        </Button>
      </div>
    );
  }
  const busy = review.isPending || install.isPending;
  const checked = review.variables?.path === path ? review.data : undefined;
  const error = review.error ?? install.error;
  return (
    <div className="space-y-3 text-sm">
      <p>
        {t(
          "Choose a trusted standalone MCP program with its dependencies included. Use an executable file, not a script or an installer.",
        )}
      </p>
      <Field label={t("Full path to the replacement program")}>
        <Input
          autoComplete="off"
          disabled={busy}
          value={path}
          onChange={(e) => {
            setPath(e.target.value);
            review.reset();
            install.reset();
          }}
        />
      </Field>
      {checked && (
        <div className="space-y-2" aria-live="polite">
          <p className="break-all font-mono" dir="ltr">
            {path}
          </p>
          <p className="break-all font-mono" dir="ltr">
            SHA-256 {checked.sha256}
          </p>
          <p>
            {t(
              "Compare this SHA-256 with the publisher’s copy. The program will run with your access on this computer.",
            )}
          </p>
          <p>
            {t(
              "Chausar will install a private copy and check it without the old arguments or working folder. Saved keys need separate approval. Choose tools again after the check.",
            )}
          </p>
        </div>
      )}
      {error && <ErrorNote error={error} className="wrap-anywhere" />}
      <div className="flex flex-wrap gap-2">
        {checked && !error ? (
          <Button
            size="sm"
            kind="primary"
            disabled={busy}
            busy={install.isPending}
            onClick={() => install.mutate({ id, review: checked.review, agreed: true }, { onError: refresh })}
          >
            {t("Install and retry check")}
          </Button>
        ) : (
          <Button
            size="sm"
            disabled={busy || !path.trim()}
            busy={review.isPending}
            onClick={() => {
              install.reset();
              review.mutate({ id, path });
            }}
          >
            {t("Review program")}
          </Button>
        )}
        <Button
          size="sm"
          disabled={busy}
          onClick={() => {
            review.reset();
            install.reset();
            setPath("");
            setOpen(false);
          }}
        >
          {t("Cancel")}
        </Button>
      </div>
    </div>
  );
}
