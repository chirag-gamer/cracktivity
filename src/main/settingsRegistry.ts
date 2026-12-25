/**
 * Searchable settings index for the unified TopSearchBar (`#in:settings`).
 * Covers all 13 canonical Phase E sections so every setting — including
 * collapsed diagnostics/audit disclosures — is reachable in one keystroke.
 */

export type SettingsSectionId =
  | "accounts"
  | "appearance"
  | "layout"
  | "reading"
  | "compose"
  | "inbox_rules"
  | "notifications"
  | "keyboard"
  | "privacy"
  | "ai"
  | "mcp"
  | "data"
  | "about";

export type SettingsDisclosureId = "mcp-audit" | "diag-logs";

export interface SettingRegistryEntry {
  id: string;
  label: string;
  description: string;
  section: SettingsSectionId;
  sectionLabel: string;
  keywords: string[];
  focusSelector: string;
  expandDisclosure?: SettingsDisclosureId;
}

export const SETTINGS_REGISTRY: readonly SettingRegistryEntry[] = [
  {
    id: "accounts-signature",
    label: "Account signature & appearance",
    description: "Customize per-account name, tile color, initials, signature, and sync frequency.",
    section: "accounts",
    sectionLabel: "Accounts",
    keywords: ["account", "signature", "color", "initials", "sync", "idle", "alias"],
    focusSelector: '[data-testid="sync-interval-secs"]',
  },
  {
    id: "appearance-theme",
    label: "Theme",
    description: "Warm dark mode, crisp light mode, follow Windows, or a VS Code theme palette.",
    section: "appearance",
    sectionLabel: "Appearance",
    keywords: ["theme", "dark", "light", "system", "palette", "color"],
    focusSelector: '[data-testid="theme-choice"]',
  },
  {
    id: "appearance-density",
    label: "List density & preview lines",
    description: "Control list spacing, avatars, zoom level, and reduce motion.",
    section: "appearance",
    sectionLabel: "Appearance",
    keywords: ["density", "compact", "zoom", "avatars", "preview", "motion"],
    focusSelector: '[data-testid="appearance-density"]',
  },
  {
    id: "layout-preset",
    label: "Layout & Split View",
    description: "Default split-view preset, reading pane placement, and workspace reset.",
    section: "layout",
    sectionLabel: "Layout & Split View",
    keywords: ["layout", "split", "preset", "reading pane", "conversation"],
    focusSelector: '[data-testid="layout-default-preset"]',
  },
  {
    id: "reading-images",
    label: "Auto-load remote images & dark adapt",
    description: "Automatically load remote images, invert light HTML in dark mode, mark-read delay.",
    section: "reading",
    sectionLabel: "Reading & Privacy",
    keywords: ["images", "remote", "dark adapt", "mark read", "tracker", "privacy"],
    focusSelector: '[data-testid="mail-auto-images"]',
  },
  {
    id: "compose-undo-delay",
    label: "Undo Send delay & templates",
    description: "Grace window, reply quote placement, Reply all default, and saved templates.",
    section: "compose",
    sectionLabel: "Compose & Replies",
    keywords: ["undo", "send", "delay", "template", "reply", "quote", "spellcheck"],
    focusSelector: '[data-testid="undo-delay-secs"]',
  },
  {
    id: "inbox-rules-view",
    label: "Inbox rules, screener & snooze",
    description: "Manage arrival rules, first-time sender screener, blocked senders, and snooze hours.",
    section: "inbox_rules",
    sectionLabel: "Inbox & Rules",
    keywords: ["rules", "filter", "screener", "block", "snooze", "followup", "waiting"],
    focusSelector: '[data-testid="followup-days"]',
  },
  {
    id: "notifications-master",
    label: "Desktop notifications",
    description: "Windows Action Center toasts, sound, quiet hours, VIP senders, and per-account mode.",
    section: "notifications",
    sectionLabel: "Notifications",
    keywords: ["notifications", "toast", "alert", "sound", "quiet", "vip"],
    focusSelector: '[data-testid="notifications-master"]',
  },
  {
    id: "keyboard-keymap",
    label: "Keyboard shortcuts & hotkey",
    description: "Toggle shortcuts, switch cracktivity/Gmail keymap, and configure panel hotkey.",
    section: "keyboard",
    sectionLabel: "Keyboard & Shortcuts",
    keywords: ["keymap", "keyboard", "shortcut", "hotkey", "gmail", "cheat sheet"],
    focusSelector: '[data-testid="keymap-choice"]',
  },
  {
    id: "privacy-hosts",
    label: "Allowed network endpoints",
    description: "View allowlisted hosts contacted by cracktivity (zero telemetry).",
    section: "privacy",
    sectionLabel: "Privacy & Security",
    keywords: ["network", "hosts", "privacy", "telemetry", "allowlist"],
    focusSelector: '[data-testid="diagnostics-hosts"]',
  },
  {
    id: "privacy-logs",
    label: "Session diagnostics logs",
    description: "Inspect recent runtime logs for AI, sync, and OAuth diagnostics.",
    section: "privacy",
    sectionLabel: "Privacy & Security",
    keywords: ["logs", "diagnostics", "debug", "errors", "session log"],
    focusSelector: '[data-testid="diag-logs"]',
    expandDisclosure: "diag-logs",
  },
  {
    id: "privacy-prune",
    label: "Prune partial cache",
    description: "Delete temporary attachments and incomplete model downloads.",
    section: "privacy",
    sectionLabel: "Privacy & Security",
    keywords: ["prune", "cache", "clean", "temp"],
    focusSelector: '[data-testid="prune-cache"]',
  },
  {
    id: "ai-enabled",
    label: "AI features & providers",
    description: "Master switch, local llama.cpp model, ChatGPT plan sign-in, and BYO API providers.",
    section: "ai",
    sectionLabel: "AI & Models",
    keywords: ["ai", "model", "llm", "local", "chatgpt", "openai", "anthropic", "provider"],
    focusSelector: '[data-testid="ai-enable-switch"]',
  },
  {
    id: "mcp-allow-send",
    label: "MCP agent access & registration",
    description: "Agent send approval and registration for Claude Code, Claude Desktop, Cursor, and Codex.",
    section: "mcp",
    sectionLabel: "Agents & MCP",
    keywords: ["mcp", "agent", "claude", "cursor", "codex", "send"],
    focusSelector: '[data-testid="mcp-allow-send"]',
  },
  {
    id: "mcp-audit",
    label: "Agent activity log",
    description: "Audit trail of every MCP action taken by connected coding agents.",
    section: "mcp",
    sectionLabel: "Agents & MCP",
    keywords: ["audit", "activity log", "history", "mcp log"],
    focusSelector: '[data-testid="mcp-audit"]',
    expandDisclosure: "mcp-audit",
  },
  {
    id: "data-storage",
    label: "Storage, .mbox export & encrypted backup",
    description: "View local SQLCipher disk usage, export mailbox to .mbox, or back up the DB.",
    section: "data",
    sectionLabel: "Data & Backup",
    keywords: ["storage", "mbox", "export", "backup", "database", "mailto", "search"],
    focusSelector: '[data-testid="storage-usage"]',
  },
  {
    id: "about-updates",
    label: "Version & update checks",
    description: "Inspect app version, signed update check preference, and third-party licenses.",
    section: "about",
    sectionLabel: "Updates & About",
    keywords: ["version", "about", "update", "license", "release"],
    focusSelector: '[data-testid="about-version"]',
  },
];

export function searchSettingsRegistry(query: string): SettingRegistryEntry[] {
  const q = query.trim().toLowerCase();
  if (!q) return [...SETTINGS_REGISTRY];
  const scored: { entry: SettingRegistryEntry; score: number }[] = [];
  for (const entry of SETTINGS_REGISTRY) {
    const labelL = entry.label.toLowerCase();
    const descL = entry.description.toLowerCase();
    const secL = entry.sectionLabel.toLowerCase();
    let score = 0;
    if (labelL === q) score = 100;
    else if (labelL.startsWith(q)) score = 80;
    else if (labelL.includes(q)) score = 60;
    else if (entry.keywords.some((k) => k === q)) score = 55;
    else if (entry.keywords.some((k) => k.includes(q))) score = 40;
    else if (descL.includes(q) || secL.includes(q)) score = 20;
    if (score > 0) scored.push({ entry, score });
  }
  scored.sort((a, b) => b.score - a.score);
  return scored.map((s) => s.entry);
}
