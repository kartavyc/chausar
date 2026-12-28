import { useState } from "react";
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Input, Load } from "@/kit";

export const isCheckFile = (path: string) => /\.js$/i.test(path.trim());

export function ScriptPicker({ path, onChange }: { path: string; onChange: (path: string) => void }) {
  const canBrowse = useHas("files.list");
  const [browse, setBrowse] = useState(false);
  return (
    <>
      <Field label={t("Check script file")}>
        <Input value={path} placeholder="Scripts/check.js" onChange={(e) => onChange(e.target.value)} />
      </Field>
      {canBrowse && (
        <Button className="self-start" onClick={() => setBrowse(!browse)} aria-expanded={browse}>
          {t("Browse workspace")}
        </Button>
      )}
      {canBrowse && browse && (
        <ScriptFiles
          onPick={(file) => {
            onChange(file);
            setBrowse(false);
          }}
        />
      )}
      <p className="text-sm text-fg2">
        {t("Save to review the exact file. You can approve it before switching on the routine.")}
      </p>
    </>
  );
}

function ScriptFiles({ onPick }: { onPick: (path: string) => void }) {
  const [path, setPath] = useState("");
  const list = useOp("files.list", { path: path || null });
  return (
    <div className="max-h-52 overflow-auto rounded-md border border-line p-2">
      {path && (
        <Button size="sm" onClick={() => setPath(path.split("/").slice(0, -1).join("/"))}>
          {t("Back")} · {path}
        </Button>
      )}
      <Load query={list}>
        {(entries) => {
          const choices = entries.filter((entry) => entry.kind === "folder" || isCheckFile(entry.path));
          return choices.length ? (
            <ul>
              {choices.map((entry) => (
                <li key={entry.path}>
                  <button
                    type="button"
                    className="w-full rounded-sm px-2 py-1 text-left wrap-anywhere hover:bg-hover"
                    onClick={() => (entry.kind === "folder" ? setPath(entry.path) : onPick(entry.path))}
                  >
                    {entry.name}
                    {entry.kind === "folder" && "/"}
                  </button>
                </li>
              ))}
            </ul>
          ) : (
            <p className="px-2 py-1 text-sm text-fg2">{t("No JavaScript files or folders here.")}</p>
          );
        }}
      </Load>
    </div>
  );
}
