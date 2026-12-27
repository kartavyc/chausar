import { useFileUrl } from "@/engine/files";
import { cx } from "./cx";

/** First letters of the first and last word, whole characters in any script. */
export function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  const first = (w: string | undefined) =>
    w ? ([...new Intl.Segmenter().segment(w)][0]?.segment ?? "").toLocaleUpperCase() : "";
  return first(words[0]) + (words.length > 1 ? first(words.at(-1)) : "");
}

/**
 * The colours an agent can have are the palette's own: the sides of the business, in the tint that
 * suits the theme. What is stored is the light value, so anything else (an old or foreign value)
 * shows as the plain grey square.
 */
export const avatarColours = [
  { hex: "#2f5bd3", token: "sales", name: "Blue" },
  { hex: "#7c3aed", token: "mkt", name: "Violet" },
  { hex: "#0f766e", token: "prod", name: "Teal" },
  { hex: "#0b7a45", token: "money", name: "Green" },
  { hex: "#475467", token: "ops", name: "Slate" },
] as const;
const tokenOf = (hex?: string | null) => avatarColours.find((c) => c.hex === hex?.toLowerCase())?.token;

const square = "grid shrink-0 select-none place-items-center rounded-[28%] font-medium";
/**
 * A person, customer or agent: initials on a soft square, or the picture the owner chose
 * (`file:<id>`).
 */
export function Avatar({
  name,
  icon,
  color,
  size = 28,
  className,
}: {
  name: string;
  icon?: string | null;
  /** An agent's chosen colour, one of `avatarColours`. */
  color?: string | null;
  size?: number;
  className?: string;
}) {
  const photo = icon?.startsWith("file:") ? icon.slice(5) : null;
  const { url } = useFileUrl(photo);
  const token = tokenOf(color);
  const box = { width: size, height: size };
  if (url)
    return (
      <img src={url} alt="" className={cx("shrink-0 rounded-[28%] object-cover", className)} style={box} />
    );
  return (
    <span
      aria-hidden
      className={cx(square, !token && "bg-wash text-fg2", className)}
      style={{
        ...box,
        fontSize: size * 0.38,
        ...(token && { backgroundColor: `var(--${token}-tint)`, color: `var(--${token})` }),
      }}
    >
      {initials(name)}
    </span>
  );
}
