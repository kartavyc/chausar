import type { PanelProps } from "@/shell/feature";
import { useOp } from "@/engine";
import { ClosePanelButton } from "@/shell/panel";
import { FileView } from "./file-view";

/** A file beside whatever else is open, such as a chat. */
export default function FilePanel({ id }: PanelProps) {
  const q = useOp("files.preview", { id });
  return (
    <div className="h-full min-h-0 overflow-y-auto">
      {!q.data && (
        <div className="flex justify-end p-2">
          <ClosePanelButton />
        </div>
      )}
      <FileView id={id} panel />
    </div>
  );
}
