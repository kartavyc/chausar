import { ChevronDown, ChevronRight } from "lucide-react";
import { type ReactNode, useState } from "react";

/** Things most people never need, one press away. */
export function Fold({
  title,
  children,
  open: first = false,
}: {
  title: string;
  children: ReactNode;
  open?: boolean;
}) {
  const [open, setOpen] = useState(first);
  return (
    <section className="border-t border-line pt-3">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="-ml-1 flex h-7 items-center gap-1 rounded-sm px-1 font-medium hover:bg-hover"
      >
        {open ? <ChevronDown size={15} aria-hidden /> : <ChevronRight size={15} aria-hidden />}
        {title}
      </button>
      {open && <div className="mt-3 flex flex-col gap-4">{children}</div>}
    </section>
  );
}
