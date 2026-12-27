import { X } from "lucide-react";
import { useState } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, List, Row, SearchField } from "@/kit";

/** Choose a picture from Files by its name. What goes is the file as it is when it is posted. */
export function Picture({ value, onChange }: { value: string; onChange: (id: string) => void }) {
  const [q, setQ] = useState("");
  const [name, setName] = useState("");
  const hits = useOp("files.search", { query: q, limit: 6 }, { enabled: q.trim().length > 1 });
  if (value)
    return (
      <Field label={t("Picture")}>
        <div className="flex items-center justify-between gap-2">
          <span className="min-w-0 truncate">{name || value}</span>
          <Button
            size="sm"
            kind="ghost"
            onClick={() => {
              onChange("");
              setName("");
            }}
          >
            <X aria-hidden className="size-3.5" />
            {t("Take it off")}
          </Button>
        </div>
      </Field>
    );
  return (
    <Field label={t("Picture")} optional hint={t("Search Files by name.")}>
      <SearchField value={q} onChange={setQ} placeholder={t("Name of the picture")} />
      {hits.data && hits.data.length > 0 && (
        <List>
          {hits.data
            .filter((h) => h.file.mime.startsWith("image/"))
            .map((h) => (
              <Row
                key={h.file.id}
                title={h.file.name}
                sub={h.file.path}
                onOpen={() => {
                  setName(h.file.name);
                  onChange(h.file.id);
                  setQ("");
                }}
              />
            ))}
        </List>
      )}
    </Field>
  );
}
