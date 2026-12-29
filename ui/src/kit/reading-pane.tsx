import { useLayoutEffect, useRef, type ReactNode } from "react";

/** A read-only result should scroll by keyboard even when it contains no controls. */
export function ReadingPane({
  title,
  id,
  className,
  children,
}: {
  title: string;
  id?: string;
  className: string;
  children: ReactNode;
}) {
  const scroll = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const pane = scroll.current!;
    // A short page needs no extra tab stop. Observe the contents as well as the
    // viewport so delayed replies and changes to text size update the tab order.
    const refresh = () => {
      if (pane.scrollHeight > pane.clientHeight) pane.tabIndex = 0;
      else pane.removeAttribute("tabindex");
    };
    const observer = new ResizeObserver(refresh);
    observer.observe(pane);
    observer.observe(pane.firstElementChild!);
    refresh();
    return () => observer.disconnect();
  }, []);
  return (
    <div
      ref={scroll}
      id={id}
      className="min-h-0 flex-1 overflow-y-auto focus-visible:-outline-offset-2"
      role="region"
      aria-label={title}
    >
      <div className={className}>{children}</div>
    </div>
  );
}
