/**
 * Link safety helpers for the mail frame (C-4): detect visible-text vs real
 * destination mismatches (classic phishing: text "paypal.com", href elsewhere).
 */

export function hostOf(url: string): string | null {
  try {
    const u = new URL(url);
    return u.host ? u.host.toLowerCase() : null;
  } catch {
    return null;
  }
}

const strip = (h: string) => h.replace(/^www\./, "");

/**
 * True when the anchor text itself looks like a URL or domain and that
 * domain is not the link's real host (subdomains of the shown domain are
 * fine: text "google.com" → href "accounts.google.com").
 */
export function linkTextMismatch(text: string, href: string): boolean {
  const shown = text.trim();
  const m = /^(?:https?:\/\/)?((?:[a-z0-9-]+\.)+[a-z]{2,})(?:[/:?#]\S*)?$/i.exec(shown);
  if (!m) return false;
  if (href.toLowerCase().startsWith("mailto:")) return false;
  const textHost = strip(m[1].toLowerCase());
  const real = hostOf(href);
  if (!real) return true;
  const realHost = strip(real.split(":")[0]);
  return !(realHost === textHost || realHost.endsWith(`.${textHost}`));
}
