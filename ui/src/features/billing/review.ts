import type { BillingConnection, BillingReview } from "@/contracts";

// Check the returned destination against the screen the person chose it on.
// Only a public review page is allowed. No tokens, alternate hosts or redirects.
export function reviewPage(url: string, connection: BillingConnection, request: BillingReview) {
  try {
    const page = new URL(url);
    const local = ["127.0.0.1", "localhost", "[::1]"].includes(page.hostname);
    if (page.protocol !== "https:" && !(local && page.protocol === "http:")) return;
    const query = new URLSearchParams({
      account: connection.account,
      server: connection.server,
      revision: String(request.revision),
    });
    if (request.plan) query.set("plan", request.plan);
    if (
      request.connection === connection.id &&
      /^(\/[\w-]+)+$/.test(page.pathname) &&
      url === connection.origin + page.pathname + "?" + query.toString()
    )
      return url;
  } catch {
    return;
  }
}
