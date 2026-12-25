/**
 * Pure template placeholder substitution (Phase D2, FR-41).
 * Replaces `{{recipient_name}}`, `{{my_name}}`, and `{{subject}}`
 * case-insensitively and removes unresolved tokens cleanly if empty.
 */
export interface TemplateVars {
  recipientName?: string;
  myName?: string;
  subject?: string;
}

export function fillTemplate(
  tpl: { subject: string; body_text: string },
  vars: TemplateVars,
): { subject: string; body: string } {
  const map: Record<string, string> = {
    recipient_name: (vars.recipientName ?? "").trim(),
    my_name: (vars.myName ?? "").trim(),
    subject: (vars.subject ?? "").trim(),
  };
  const subst = (raw: string) =>
    raw.replace(/\{\{\s*([a-zA-Z0-9_]+)\s*\}\}/g, (full, key: string) => {
      const k = key.toLowerCase();
      return Object.prototype.hasOwnProperty.call(map, k) ? map[k]! : full;
    });
  return {
    subject: subst(tpl.subject),
    body: subst(tpl.body_text),
  };
}
