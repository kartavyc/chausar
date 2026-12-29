import { useQuery } from "@tanstack/react-query";
import { MessageSquareText } from "lucide-react";
import { useMemo, useState } from "react";
import { opQuery, useEngine, useWorkspace } from "@/engine";
import { Hunks, lineDiff } from "@/features/files/diff";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, Select, Time, Waiting } from "@/kit";
import { checkedText, type FileResult, versionKey } from "./result-versions";

function useVersion(chat: string, item: FileResult) {
  const ws = useWorkspace().id;
  const read = opQuery(
    useEngine(),
    ws,
    "files.read",
    { id: item.file.file_id, version: item.file.version, encoding: "text" },
    ["conversations", "privacy", "devices"],
  );
  return useQuery({
    ...read,
    queryKey: ["chat-comparison", ws, chat, versionKey(item)],
    queryFn: async (context) => checkedText(ws, item, await read.queryFn(context)),
    gcTime: 0,
    retry: false,
  });
}

function Changes({ chat, before, after }: { chat: string; before: FileResult; after: FileResult }) {
  const a = useVersion(chat, before);
  const b = useVersion(chat, after);
  const hunks = useMemo(
    () => (a.data != null && b.data != null ? lineDiff(a.data, b.data) : null),
    [a.data, b.data],
  );
  if (a.isFetching || b.isFetching || a.isPending || b.isPending) return <Waiting />;
  const missing = a.error || a.data == null ? before : b.error || b.data == null ? after : undefined;
  if (missing)
    return (
      <p role="alert">
        {t("Version {n} is unavailable. Check its message or go back to file history.", {
          n: missing.file.version,
        })}
      </p>
    );
  if (!hunks) return <p role="status">{t("This file is too long to compare here.")}</p>;
  return hunks.length ? <Hunks hunks={hunks} /> : <p role="status">{t("Nothing has changed.")}</p>;
}

export function ResultComparison({
  chat,
  versions,
  checking,
  back,
  source,
}: {
  chat: string;
  versions: FileResult[];
  checking?: boolean;
  back: () => void;
  source: (item: FileResult) => void;
}) {
  // Keep both message identities stable even if another save arrives or a
  // source disappears while the comparison is open.
  const [pair, change] = useState(() => versions.slice(0, 2).reverse().map(versionKey));
  const [before, after] = pair.map((key) => versions.find((entry) => versionKey(entry) === key));
  return (
    <Dialog
      open
      width="lg"
      title={t("Compare versions")}
      about={t("File history in this chat")}
      onCloseAutoFocus={(event) => event.preventDefault()}
      onOpenChange={(open) => {
        if (!open) back();
      }}
      actions={
        <Button size="sm" onClick={back}>
          {t("Back to file history")}
        </Button>
      }
    >
      {checking ? (
        <Waiting />
      ) : before &&
        after &&
        before.file.file_id === after.file.file_id &&
        before.file.version < after.file.version ? (
        <>
          <div className="mb-4 grid grid-cols-2 gap-3 narrow:grid-cols-1">
            {[before, after].map((item, i) => {
              const label = i === 0 ? t("Earlier version") : t("Later version");
              return (
                <div key={i} className="min-w-0 space-y-1">
                  <p className="text-sm text-fg2">{label}</p>
                  <div className="flex items-center gap-1">
                    <Select
                      className="flex-1"
                      label={label}
                      value={String(item.file.version)}
                      onChange={(value) => {
                        const next = versions.find((v) => v.file.version === Number(value));
                        if (next) change(pair.map((current, n) => (i === n ? versionKey(next) : current)));
                      }}
                      options={versions.map((entry) => ({
                        value: String(entry.file.version),
                        label: t("Version {n}", { n: entry.file.version }),
                        disabled:
                          i === 0
                            ? entry.file.version >= after.file.version
                            : entry.file.version <= before.file.version,
                      }))}
                    />
                    <IconButton
                      icon={MessageSquareText}
                      label={t("Go to message for version {n}", { n: item.file.version })}
                      onClick={() => source(item)}
                    />
                  </div>
                  <p className="text-sm wrap-anywhere">
                    <bdi>{item.path ?? item.file.name}</bdi> · <Time at={item.at} />
                  </p>
                </div>
              );
            })}
          </div>
          {Math.max(before.file.size, after.file.size) > 512 * 1024 ? (
            <p role="status">{t("This file is too long to compare here.")}</p>
          ) : (
            <Changes chat={chat} before={before} after={after} />
          )}
        </>
      ) : (
        <p role="alert">{t("The file history changed. Go back and choose the versions again.")}</p>
      )}
    </Dialog>
  );
}
