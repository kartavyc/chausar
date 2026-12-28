import { type RefObject, useRef } from "react";
import type { OwnerFolder } from "@/contracts";
import { t } from "@/i18n";
import { Button, Dialog } from "@/kit";
import { visiblePath } from "./folders";

export function FolderPath({ path }: { path: string }) {
  return <bdi className="whitespace-pre-wrap wrap-anywhere">{visiblePath(path)}</bdi>;
}

type FolderReviewProps = {
  folders: readonly OwnerFolder[];
  removed: readonly string[];
  agents: readonly { id: string; name: string }[];
};

export function FolderReviewDialog({
  close,
  returnTo,
  canSave,
  saving,
  save,
  ...review
}: FolderReviewProps & {
  close: () => void;
  returnTo: RefObject<HTMLButtonElement | null>;
  canSave: boolean;
  saving: boolean;
  save: () => void;
}) {
  const keepEditing = useRef<HTMLButtonElement>(null);
  return (
    <Dialog
      open
      title={t("Review folder access")}
      onOpenChange={(open) => !open && close()}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        keepEditing.current?.focus();
      }}
      returnTo={returnTo}
      actions={
        <>
          <Button ref={keepEditing} disabled={saving} onClick={close}>
            {t("Keep editing")}
          </Button>
          <Button kind="primary" busy={saving} disabled={!canSave} onClick={save}>
            {t("Save folder access")}
          </Button>
        </>
      }
    >
      <FolderReview {...review} />
    </Dialog>
  );
}

export function FolderReview({ folders, removed, agents }: FolderReviewProps) {
  return (
    <div className="space-y-4 text-sm">
      <section className="space-y-1">
        <h3 className="font-medium">{t("Folders these agents can read")}</h3>
        {folders.length ? (
          <ul aria-label={t("Folders these agents can read")} className="list-disc space-y-1 pl-5">
            {folders.map(({ name, path }) => (
              <li key={path}>
                <span className="block font-medium">
                  <FolderPath path={name} />
                </span>
                <FolderPath path={path} />
              </li>
            ))}
          </ul>
        ) : (
          <p>{t("No folders will be shared.")}</p>
        )}
      </section>
      {removed.length > 0 && (
        <section className="space-y-1">
          <h3 className="font-medium">{t("Folders agents will stop reading")}</h3>
          <PathList paths={removed} />
        </section>
      )}
      <section className="space-y-1">
        <h3 className="font-medium">{t("Current channel agents")}</h3>
        {agents.length ? (
          <ul aria-label={t("Current channel agents")} className="list-disc space-y-1 pl-5">
            {agents.map(({ id, name }) => (
              <li key={id} className="wrap-anywhere">
                {name}
              </li>
            ))}
          </ul>
        ) : (
          <p>{t("There are no agents in this channel.")}</p>
        )}
      </section>
      <p>
        {t(
          "These agents can read non-hidden text files in the selected folders during this team chat and its discussions. File changes, commands, and workspace linking stay off.",
        )}
      </p>
      <p>
        {t(
          "The active model provider may keep a copy of file text. Shared replies may contain file text, including after folder access ends.",
        )}
      </p>
      <p>
        {t(
          "Changing the team or archiving the channel ends access to all folders. Removing a folder ends access to that folder.",
        )}
      </p>
    </div>
  );
}

function PathList({ paths }: { paths: readonly string[] }) {
  return (
    <ul className="list-disc space-y-1 pl-5">
      {paths.map((path) => (
        <li key={path}>
          <FolderPath path={path} />
        </li>
      ))}
    </ul>
  );
}
