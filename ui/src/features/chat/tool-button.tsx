import { createContext, useContext } from "react";
import { Button, IconButton, type IconButtonProps } from "@/kit";

/** The same commands also appear in compact toolbars and panel tabs. */
export const NamedChatTools = createContext(false);

export function ChatToolButton({ label, ...props }: IconButtonProps) {
  const named = useContext(NamedChatTools);
  if (!named) return <IconButton label={label} {...props} />;
  return (
    <Button kind="ghost" {...props}>
      {label}
    </Button>
  );
}
