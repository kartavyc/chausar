/** No owner credentials or return address go to the independent Turnstile page. */
export function checkPage(raw: string | null | undefined) {
  if (!raw) return;
  try {
    const page = new URL(raw);
    if (
      page.protocol === "https:" &&
      !page.username &&
      !page.password &&
      !page.hash &&
      !page.search &&
      page.origin !== globalThis.location?.origin
    )
      return page;
  } catch {
    return;
  }
}
