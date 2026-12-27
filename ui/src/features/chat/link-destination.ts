type Destination = { href: string; origin: string; review: "http" | "port" | "idn" | null };

// Check only the address as written. Resolving a name before the person opens it
// would itself disclose the destination.
const localSuffixes =
  /\.(?:alt|arpa|corp|home|internal|intranet|lan|local|localdomain|localhost|onion|private)$/;
const domain = /^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?$/;

export function chatLinkDestination(href: string, appHosts: string[] = []): Destination | null {
  const authority = /^https?:\/\/([^/?#]+)/i.exec(href)?.[1];
  // Markdown escapes Unicode names. Escaped ASCII in an authority can hide
  // structural characters, so only Unicode name escapes can reach review.
  if (!authority || /@|%[0-7][\da-f]/i.test(authority) || /[\s\\\p{Cc}\p{Cf}]/u.test(href)) return null;
  if (!URL.canParse(href)) return null;

  const url = new URL(href);
  const host = url.hostname;
  // URL canonicalizes numeric IP spellings before this check. Require a DNS
  // name, and keep local names and the application's own hosts out of this flow.
  if (
    url.username ||
    url.password ||
    host.length > 253 ||
    !domain.test(host) ||
    localSuffixes.test(host) ||
    appHosts.includes(host)
  )
    return null;

  const review =
    url.protocol === "http:"
      ? "http"
      : url.port
        ? "port"
        : /[%\P{ASCII}]/u.test(authority) || host.split(".").some((part) => part.startsWith("xn--"))
          ? "idn"
          : null;
  return { href: url.href, origin: url.origin, review };
}
