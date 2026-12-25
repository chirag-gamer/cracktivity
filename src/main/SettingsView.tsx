/**
 * Settings (Phase 4/5/9): canonical section order:
 * Appearance -> General -> AI -> MCP -> Diagnostics.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Dialog,
  DialogActions,
  DialogBody,
  DialogContent,
  DialogSurface,
  DialogTitle,
  Switch,
  Text,
} from "@fluentui/react-components";
import {
  IconAdd,
  IconAlert,
  IconBot,
  IconBug,
  IconCheck,
  IconColor,
  IconCompose,
  IconCopy,
  IconDiagnostics,
  IconDismiss,
  IconEdit,
  IconExternal,
  IconEye,
  IconEyeOff,
  IconHardDrive,
  IconInbox,
  IconKeyboard,
  IconMail,
  IconPerson,
  IconPlug,
  IconSettings,
  IconShield,
  IconSparkle,
  IconSplitVertical,
  IconSync,
  IconTrash,
  IconWarning,
  IconWrench,
} from "../shared/icons";
import { ipc } from "../shared/ipc";
import { S } from "../shared/strings";
import { BadgePill, IconButton, UiButton, UiSelect, UiSwitch } from "../shared/ui";
import { AccountsSettings } from "./settings/AccountsSettings";
import { AppearanceSettings } from "./settings/AppearanceSettings";
import { LayoutSettings } from "./settings/LayoutSettings";
import { ReadingSettings } from "./settings/ReadingSettings";
import { ComposeSettings } from "./settings/ComposeSettings";
import { InboxRulesSettings } from "./settings/InboxRulesSettings";
import { NotificationsSettings } from "./settings/NotificationsSettings";
import { KeyboardSettings } from "./settings/KeyboardSettings";
import { PrivacySettings } from "./settings/PrivacySettings";
import { McpSettings } from "./settings/McpSettings";
import { DataSettings } from "./settings/DataSettings";
import { AboutSettings } from "./settings/AboutSettings";
import {
  ACCOUNT_COLOR_PALETTE,
  type AccountDraft,
  type SettingsSectionProps,
} from "./settings/types";
import type {
  AccountSummary,
  AccountUnreadDiag,
  AiStatus,
  AuditRow,
  LogLine,
  McpInfo,
  ModelInfo,
} from "../shared/types";
import {
  SETTINGS_REGISTRY,
  type SettingsDisclosureId,
  type SettingsSectionId,
} from "./settingsRegistry";

export interface SettingsFocusTarget {
  selector: string;
  section?: SettingsSectionId;
  expandDisclosure?: SettingsDisclosureId;
  nonce: number;
}

const TIERS = ["low", "mid", "high"] as const;

export interface ProviderModelItem {
  id: string;
  contextLength?: number | null;
  maxOutputTokens?: number | null;
  capabilities: ("tools" | "vision" | "reasoning")[];
}

export interface AiProviderDefinition {
  id: string;
  name: string;
  apiFormat: "openai" | "anthropic";
  baseUrl: string;
  allowInsecureHttp?: boolean;
  apiKeysUrl?: string;
  docsUrl?: string;
  docsLabel?: string;
  enabled: boolean;
  custom?: boolean;
  defaultModel?: string;
  models: ProviderModelItem[];
  accentBg: string;
  accentFg: string;
  monogram: string;
}

export function inferModelCapabilities(modelId: string): ("tools" | "vision" | "reasoning")[] {
  const lower = modelId.toLowerCase();
  const caps: ("tools" | "vision" | "reasoning")[] = ["tools"];
  if (
    lower.includes("claude-3") ||
    lower.includes("claude-4") ||
    lower.includes("claude-sonnet") ||
    lower.includes("claude-opus") ||
    lower.includes("claude-haiku") ||
    lower.includes("gpt-4o") ||
    lower.includes("gpt-4.1") ||
    lower.includes("gpt-4.5") ||
    lower.includes("gpt-5") ||
    lower.includes("o1") ||
    lower.includes("o3") ||
    lower.includes("o4") ||
    lower.includes("vision") ||
    lower.includes("pixtral") ||
    lower.includes("gemini-") ||
    lower.includes("grok-2-vision") ||
    lower.includes("grok-3")
  ) {
    caps.push("vision");
  }
  if (
    lower.startsWith("o1") ||
    lower.startsWith("o3") ||
    lower.startsWith("o4") ||
    lower.includes("-r1") ||
    lower.includes("thinking") ||
    lower.includes("reasoning")
  ) {
    caps.push("reasoning");
  }
  return caps;
}

function normalizeModelCapabilities(
  modelId: string,
  rawCaps?: readonly string[],
): ("tools" | "vision" | "reasoning")[] {
  const set = new Set<"tools" | "vision" | "reasoning">(inferModelCapabilities(modelId));
  for (const c of rawCaps ?? []) {
    if (c === "tools" || c === "vision" || c === "reasoning") {
      set.add(c);
    }
  }
  return Array.from(set);
}

function isHttpUrl(url: string): boolean {
  return /^http:\/\//i.test(url.trim());
}

function isLocalhostHttp(url: string): boolean {
  return /^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?(\/[^\s]*)?$/i.test(url.trim());
}

function isUnencryptedRemoteHttp(url: string): boolean {
  return isHttpUrl(url) && !isLocalhostHttp(url);
}

function modelsFromIds(ids: string[]): ProviderModelItem[] {
  return ids.map((id) => ({
    id,
    capabilities: inferModelCapabilities(id),
  }));
}

export const PREDEFINED_PROVIDERS: ReadonlyArray<AiProviderDefinition> = [
  {
    id: "openai",
    name: "OpenAI",
    apiFormat: "openai",
    baseUrl: "https://api.openai.com/v1",
    apiKeysUrl: "https://platform.openai.com/api-keys",
    docsUrl: "https://platform.openai.com/docs/api-reference/chat",
    docsLabel: "OpenAI API documentation",
    enabled: true,
    defaultModel: "gpt-4o-mini",
    models: modelsFromIds([
      "gpt-4.1",
      "gpt-4.1-mini",
      "gpt-4o",
      "gpt-4o-mini",
      "o3-mini",
    ]),
    accentBg: "var(--accent-tint)",
    accentFg: "var(--accent-fg)",
    monogram: "OA",
  },
  {
    id: "anthropic",
    name: "Anthropic",
    apiFormat: "anthropic",
    baseUrl: "https://api.anthropic.com",
    apiKeysUrl: "https://console.anthropic.com/settings/keys",
    docsUrl: "https://docs.anthropic.com/en/api/getting-started",
    docsLabel: "Anthropic API documentation",
    enabled: true,
    defaultModel: "claude-sonnet-4-5",
    models: modelsFromIds([
      "claude-sonnet-4-5",
      "claude-haiku-4-5",
      "claude-opus-4-1",
      "claude-sonnet-4",
      "claude-opus-4",
      "claude-3-7-sonnet-20250219",
      "claude-3-5-haiku-20241022",
      "claude-3-haiku-20240307",
    ]),
    accentBg: "var(--bg-selected)",
    accentFg: "var(--fg-primary)",
    monogram: "AI",
  },
  {
    id: "xai",
    name: "xAI (Grok)",
    apiFormat: "openai",
    baseUrl: "https://api.x.ai/v1",
    apiKeysUrl: "https://console.x.ai/",
    docsUrl: "https://docs.x.ai/docs/overview",
    docsLabel: "xAI API documentation",
    enabled: true,
    defaultModel: "grok-2-latest",
    models: modelsFromIds([
      "grok-3-beta",
      "grok-3-mini-beta",
      "grok-2-latest",
      "grok-2-vision-1212",
    ]),
    accentBg: "var(--bg-selected)",
    accentFg: "var(--fg-primary)",
    monogram: "X",
  },
  {
    id: "openrouter",
    name: "OpenRouter",
    apiFormat: "openai",
    baseUrl: "https://openrouter.ai/api/v1",
    apiKeysUrl: "https://openrouter.ai/settings/keys",
    docsUrl: "https://openrouter.ai/docs/quick-start",
    docsLabel: "OpenRouter API documentation",
    enabled: false,
    defaultModel: "openai/gpt-4o-mini",
    models: modelsFromIds([
      "openai/gpt-4o-mini",
      "anthropic/claude-3.7-sonnet",
      "deepseek/deepseek-r1:free",
      "qwen/qwen3-30b-a3b:free",
    ]),
    accentBg: "var(--accent-tint)",
    accentFg: "var(--accent-fg)",
    monogram: "OR",
  },
  {
    id: "mistral",
    name: "Mistral",
    apiFormat: "openai",
    baseUrl: "https://api.mistral.ai/v1",
    apiKeysUrl: "https://console.mistral.ai/api-keys/",
    docsUrl: "https://docs.mistral.ai/getting-started/models/models_overview/",
    docsLabel: "Mistral API documentation",
    enabled: false,
    defaultModel: "mistral-small-latest",
    models: modelsFromIds([
      "mistral-large-latest",
      "mistral-medium-latest",
      "mistral-small-latest",
      "codestral-latest",
      "pixtral-large-latest",
      "ministral-8b-latest",
      "ministral-3b-latest",
      "open-mistral-nemo",
    ]),
    accentBg: "var(--bg-selected)",
    accentFg: "var(--fg-primary)",
    monogram: "M",
  },
  {
    id: "groq",
    name: "Groq",
    apiFormat: "openai",
    baseUrl: "https://api.groq.com/openai/v1",
    apiKeysUrl: "https://console.groq.com/keys",
    docsUrl: "https://console.groq.com/docs/models",
    docsLabel: "Groq API documentation",
    enabled: false,
    defaultModel: "llama-3.3-70b-versatile",
    models: modelsFromIds([
      "llama-3.3-70b-versatile",
      "llama-3.1-8b-instant",
      "deepseek-r1-distill-llama-70b",
      "qwen-qwq-32b",
      "gemma2-9b-it",
      "mixtral-8x7b-32768",
      "llama-3.2-90b-vision-preview",
      "llama-3.2-11b-vision-preview",
    ]),
    accentBg: "var(--accent-tint)",
    accentFg: "var(--accent-fg)",
    monogram: "G",
  },
  {
    id: "gemini",
    name: "Gemini",
    apiFormat: "openai",
    baseUrl: "https://generativelanguage.googleapis.com/v1beta/openai",
    apiKeysUrl: "https://aistudio.google.com/apikey",
    docsUrl: "https://ai.google.dev/gemini-api/docs/openai",
    docsLabel: "Gemini API documentation",
    enabled: false,
    defaultModel: "gemini-2.5-flash",
    models: modelsFromIds([
      "gemini-2.5-pro",
      "gemini-2.5-flash",
      "gemini-2.0-flash",
      "gemini-2.0-flash-lite",
      "gemini-1.5-pro",
      "gemini-1.5-flash",
      "gemma-3-27b-it",
    ]),
    accentBg: "var(--accent-tint)",
    accentFg: "var(--accent-fg)",
    monogram: "GM",
  },
  {
    id: "huggingface",
    name: "Hugging Face",
    apiFormat: "openai",
    baseUrl: "https://router.huggingface.co/v1",
    apiKeysUrl: "https://huggingface.co/settings/tokens",
    docsUrl: "https://huggingface.co/docs/api-inference/index",
    docsLabel: "Hugging Face API documentation",
    enabled: false,
    defaultModel: "deepseek-ai/DeepSeek-V3-0324",
    models: modelsFromIds([
      "moonshotai/Kimi-K2-Instruct:groq",
      "deepseek-ai/DeepSeek-R1-0528",
      "deepseek-ai/DeepSeek-V3-0324",
    ]),
    accentBg: "var(--bg-selected)",
    accentFg: "var(--fg-primary)",
    monogram: "HF",
  },
];

type StoredProviderPatch = {
  name?: string;
  apiFormat?: "openai" | "anthropic";
  baseUrl?: string;
  allowInsecureHttp?: boolean;
  enabled?: boolean;
  custom?: boolean;
  defaultModel?: string;
  models?: (string | ProviderModelItem)[];
};

function mergeProvidersConfig(
  rawConfig: unknown,
  byoConfigured?: Record<string, boolean>,
): AiProviderDefinition[] {
  const map: Record<string, StoredProviderPatch> =
    rawConfig && typeof rawConfig === "object" && !Array.isArray(rawConfig)
      ? (rawConfig as Record<string, StoredProviderPatch>)
      : {};

  const normalizeModels = (
    raw: (string | ProviderModelItem)[] | undefined,
    fallback: ProviderModelItem[],
  ): ProviderModelItem[] => {
    if (!Array.isArray(raw)) return fallback;
    return raw.map((m) =>
      typeof m === "string"
        ? { id: m, capabilities: inferModelCapabilities(m) }
        : {
            id: m.id,
            contextLength: m.contextLength ?? undefined,
            maxOutputTokens: m.maxOutputTokens ?? undefined,
            capabilities:
              Array.isArray(m.capabilities) && m.capabilities.length > 0
                ? normalizeModelCapabilities(m.id, m.capabilities)
                : inferModelCapabilities(m.id),
          },
    );
  };

  const merged: AiProviderDefinition[] = PREDEFINED_PROVIDERS.map((preset) => {
    const patch = map[preset.id];
    const hasKey = Boolean(byoConfigured?.[preset.id]);
    const models = normalizeModels(patch?.models, preset.models);
    return {
      ...preset,
      baseUrl: patch?.baseUrl?.trim() || preset.baseUrl,
      allowInsecureHttp: Boolean(patch?.allowInsecureHttp),
      apiFormat: patch?.apiFormat ?? preset.apiFormat,
      enabled: patch?.enabled ?? (preset.enabled || hasKey),
      defaultModel:
        patch?.defaultModel ||
        models[0]?.id ||
        preset.defaultModel,
      models,
    };
  });

  for (const [id, patch] of Object.entries(map)) {
    if (merged.some((p) => p.id === id)) continue;
    const name = patch.name?.trim() || id;
    const models = normalizeModels(patch.models, [
      { id: patch.defaultModel || "gpt-4o-mini", capabilities: ["tools"] },
    ]);
    merged.push({
      id,
      name,
      apiFormat: patch.apiFormat === "anthropic" ? "anthropic" : "openai",
      baseUrl: patch.baseUrl?.trim() || "https://api.openai.com/v1",
      allowInsecureHttp: Boolean(patch.allowInsecureHttp),
      enabled: patch.enabled ?? true,
      custom: true,
      defaultModel: patch.defaultModel || models[0]?.id || "gpt-4o-mini",
      models,
      accentBg: "var(--accent-tint)",
      accentFg: "var(--accent-fg)",
      monogram: name.slice(0, 2).toUpperCase(),
    });
  }

  return merged;
}

function serializeProvidersConfig(
  providers: AiProviderDefinition[],
): Record<string, StoredProviderPatch> {
  const out: Record<string, StoredProviderPatch> = {};
  for (const p of providers) {
    out[p.id] = {
      name: p.name,
      apiFormat: p.apiFormat,
      baseUrl: p.baseUrl,
      allowInsecureHttp: Boolean(p.allowInsecureHttp),
      enabled: p.enabled,
      custom: Boolean(p.custom),
      defaultModel: p.defaultModel || p.models[0]?.id,
      models: p.models,
    };
  }
  return out;
}

const SETTINGS_TABS: ReadonlyArray<{
  id: SettingsSectionId;
  label: string;
  subtitle: string;
}> = [
  {
    id: "accounts",
    label: S.settingsAccounts,
    subtitle: "Display name, tile color, initials, signatures, sync frequency, and account status.",
  },
  {
    id: "appearance",
    label: S.settingsAppearance,
    subtitle: "Theme palettes, list density, zoom, avatars, preview lines, and motion.",
  },
  {
    id: "layout",
    label: S.settingsLayout,
    subtitle: "Split-view preset, reading pane placement, conversation grouping, and reset.",
  },
  {
    id: "reading",
    label: S.settingsReading,
    subtitle: "Mark-as-read delay, remote image loading, dark adapt, and tracker blocking.",
  },
  {
    id: "compose",
    label: S.settingsCompose,
    subtitle: "Undo Send delay, reply quote placement, Reply all default, and templates.",
  },
  {
    id: "inbox_rules",
    label: S.settingsInboxRules,
    subtitle: "Follow-up timing, snooze defaults, arrival rules, and sender screener.",
  },
  {
    id: "notifications",
    label: S.settingsNotifications,
    subtitle: "Configure Windows toast notifications, quiet hours, VIP senders, and privacy.",
  },
  {
    id: "keyboard",
    label: S.settingsKeyboard,
    subtitle: "Shortcut master toggle, keymap scheme, global panel hotkey, and cheat sheet.",
  },
  {
    id: "privacy",
    label: S.settingsPrivacy,
    subtitle: "Allowed network endpoints, tracker updates, session logs, and cache cleanup.",
  },
  {
    id: "ai",
    label: S.settingsAi,
    subtitle: "Manage local on-device models, ChatGPT sign-in, and API providers.",
  },
  {
    id: "mcp",
    label: S.settingsMcp,
    subtitle: "Connect local coding agents with read-only defaults and explicit send approval.",
  },
  {
    id: "data",
    label: S.settingsData,
    subtitle: "Storage usage, server search, .mbox export, encrypted DB backup, and mailto.",
  },
  {
    id: "about",
    label: S.settingsAbout,
    subtitle: "Application version, signed update checks, and open-source notices.",
  },
];

function tabIcon(id: SettingsSectionId) {
  switch (id) {
    case "accounts":
      return <IconPerson size={16} />;
    case "appearance":
      return <IconColor size={16} />;
    case "layout":
      return <IconSplitVertical size={16} />;
    case "reading":
      return <IconMail size={16} />;
    case "compose":
      return <IconCompose size={16} />;
    case "inbox_rules":
      return <IconInbox size={16} />;
    case "notifications":
      return <IconAlert size={16} />;
    case "keyboard":
      return <IconKeyboard size={16} />;
    case "privacy":
      return <IconShield size={16} />;
    case "ai":
      return <IconSparkle size={16} />;
    case "mcp":
      return <IconPlug size={16} />;
    case "data":
      return <IconHardDrive size={16} />;
    case "about":
      return <IconDiagnostics size={16} />;
  }
}

export function SettingsView({
  open = true,
  onClose,
  focusTarget = null,
  onClearFocusTarget,
}: {
  open?: boolean;
  onClose?: () => void;
  focusTarget?: SettingsFocusTarget | null;
  onClearFocusTarget?: () => void;
} = {}) {
  const [activeTab, setActiveTab] = useState<SettingsSectionId>("appearance");
  const lastFocusedRef = useRef<HTMLElement | null>(null);
  const prevOpenRef = useRef(false);
  if (open && !prevOpenRef.current && typeof document !== "undefined") {
    const el = document.activeElement;
    if (
      el instanceof HTMLElement &&
      !el.closest('[data-testid="settings-view"]')
    ) {
      lastFocusedRef.current = el;
    }
  }
  useEffect(() => {
    prevOpenRef.current = open;
  }, [open]);

  const handleClose = useCallback(() => {
    const restore = lastFocusedRef.current;
    onClose?.();
    if (restore && restore.isConnected) {
      requestAnimationFrame(() => restore.focus());
    }
  }, [onClose]);
  const [chatgptBusy, setChatgptBusy] = useState(false);
  const [chatgptError, setChatgptError] = useState<string | null>(null);
  const [chatgptModels, setChatgptModels] = useState<string[]>([
    "gpt-4.1-mini",
    "gpt-4.1",
    "gpt-4o-mini",
    "gpt-4o",
  ]);
  const [ai, setAi] = useState<AiStatus | null>(null);
  const [settings, setSettings] = useState<Record<string, unknown>>({});
  const [audit, setAudit] = useState<AuditRow[]>([]);
  const [mcpAuditOpen, setMcpAuditOpen] = useState(false);
  const [mcpInfo, setMcpInfo] = useState<McpInfo | null>(null);
  const [downloadNote, setDownloadNote] = useState<string | null>(null);
  const [keys, setKeys] = useState<Record<string, string>>({});
  const [hosts, setHosts] = useState<string[] | null>(null);
  const [unreadDiag, setUnreadDiag] = useState<AccountUnreadDiag[] | null>(null);
  const [storage, setStorage] = useState<{ db_bytes: number; models_bytes: number } | null>(null);
  const [logs, setLogs] = useState<LogLine[]>([]);
  const [diagLogsOpen, setDiagLogsOpen] = useState(false);

  // Provider Settings Drawer/Modal & Custom Provider Dialog states
  const [activeProviderId, setActiveProviderId] = useState<string | null>(null);
  const [keyRevealed, setKeyRevealed] = useState(false);
  const [keyCopied, setKeyCopied] = useState(false);
  const [keySavedNote, setKeySavedNote] = useState<string | null>(null);
  const [refreshingModels, setRefreshingModels] = useState(false);
  const [providerStatusNote, setProviderStatusNote] = useState<string | null>(null);
  const [aiDiagnosticError, setAiDiagnosticError] = useState<{
    provider: string;
    message: string;
    endpoint?: string;
  } | null>(null);
  const [diagCopied, setDiagCopied] = useState(false);

  // Add/Edit Model inside Provider Settings Modal
  const [showAddModelBar, setShowAddModelBar] = useState(false);
  const [newModelIdInput, setNewModelIdInput] = useState("");
  const [editingModelId, setEditingModelId] = useState<string | null>(null);
  const [editingModelDraft, setEditingModelDraft] = useState("");
  const [baseUrlDraft, setBaseUrlDraft] = useState("");
  const settingEpochRef = useRef(0);
  const settingsRef = useRef<Record<string, unknown>>({});
  settingsRef.current = settings;

  // Add Custom Provider Dialog (`+ Add Provider`)
  const [addProviderOpen, setAddProviderOpen] = useState(false);
  const [customName, setCustomName] = useState("");
  const [customFormat, setCustomFormat] = useState<"openai" | "anthropic">("openai");
  const [customBaseUrl, setCustomBaseUrl] = useState("");
  const [customAllowHttp, setCustomAllowHttp] = useState(false);
  const [customApiKey, setCustomApiKey] = useState("");
  const [customInitialModel, setCustomInitialModel] = useState("");
  const [customError, setCustomError] = useState<string | null>(null);
  const [httpConfirmTarget, setHttpConfirmTarget] = useState<null | "custom" | { providerId: string }>(null);
  const [accountsList, setAccountsList] = useState<AccountSummary[]>([]);
  const [accountDrafts, setAccountDrafts] = useState<Record<number, AccountDraft>>({});

  const reload = useCallback(() => {
    const startEpoch = settingEpochRef.current;
    ipc
      .aiStatus()
      .then((status) => {
        setAi(status);
        if (status?.chatgpt_email) {
          ipc
            .aiFetchModels("chatgpt", "")
            .then((models: ModelInfo[]) => {
              if (Array.isArray(models) && models.length > 0) {
                setChatgptModels(models.map((m) => m.id));
              }
            })
            .catch(() => {});
        }
      })
      .catch(() => {});
    ipc
      .listAccounts()
      .then((accs) => {
        const list = Array.isArray(accs) ? accs : [];
        setAccountsList(list);
        setAccountDrafts((prev) => {
          const next = { ...prev };
          for (const a of list) {
            next[a.id] = {
              display_name: a.display_name ?? "",
              color: a.color ?? ACCOUNT_COLOR_PALETTE[0],
              initials: a.initials ?? "",
              signature: a.signature ?? "",
            };
          }
          return next;
        });
      })
      .catch(() => {});
    ipc
      .getSettings()
      .then((s) => {
        if (settingEpochRef.current === startEpoch) {
          setSettings(s && typeof s === "object" ? s : {});
        }
      })
      .catch(() => {});
    ipc
      .diagnosticsHosts()
      .then((h) => setHosts(Array.isArray(h) ? h : []))
      .catch(() => {});
    ipc
      .diagnosticsUnread()
      .then((u) => setUnreadDiag(Array.isArray(u) ? u : []))
      .catch(() => {});
    ipc
      .storageUsage()
      .then((st) =>
        setStorage(st && typeof st === "object" ? st : null),
      )
      .catch(() => {});
    ipc
      .mcpInfo()
      .then((info) => {
        if (info && typeof info === "object") setMcpInfo(info);
      })
      .catch(() => {});
  }, []);

  const reloadLogs = useCallback(() => {
    ipc
      .diagnosticsLogs()
      .then((rows) => setLogs(Array.isArray(rows) ? rows : []))
      .catch(() => {});
  }, []);

  const reloadAudit = useCallback(() => {
    ipc
      .mcpAuditTail(50)
      .then((rows) => setAudit(Array.isArray(rows) ? rows : []))
      .catch(() => {});
  }, []);

  useEffect(() => {
    reload();
  }, [reload]);

  useEffect(() => {
    if (!open || activeTab !== "mcp" || !mcpAuditOpen) return;
    reloadAudit();
  }, [open, activeTab, mcpAuditOpen, reloadAudit]);

  useEffect(() => {
    if (!open || activeTab !== "privacy" || !diagLogsOpen) return;
    reloadLogs();
    const t = setInterval(reloadLogs, 3000);
    return () => clearInterval(t);
  }, [open, activeTab, diagLogsOpen, reloadLogs]);

  // Direct jump routing from TopSearchBar (#in:settings): switch to the target
  // tab, expand collapsed disclosures when requested, scroll into view, focus,
  // and briefly highlight the matched control row.
  useEffect(() => {
    if (!focusTarget || !open) return;
    const registryHit = SETTINGS_REGISTRY.find(
      (entry) => entry.focusSelector === focusTarget.selector,
    );
    const targetSection = focusTarget.section ?? registryHit?.section;
    if (targetSection) {
      setActiveTab(targetSection);
    }
    if (focusTarget.expandDisclosure === "mcp-audit") {
      setMcpAuditOpen(true);
    } else if (focusTarget.expandDisclosure === "diag-logs") {
      setDiagLogsOpen(true);
    }
    const timer = window.setTimeout(() => {
      const el = document.querySelector(
        focusTarget.selector,
      ) as HTMLElement | null;
      if (el) {
        el.scrollIntoView?.({ block: "center" });
        el.focus?.();
        const row = el.closest(".settings-row-item") as HTMLElement | null;
        el.classList.add("is-setting-highlight");
        row?.classList.add("is-setting-highlight");
        window.setTimeout(() => {
          el.classList.remove("is-setting-highlight");
          row?.classList.remove("is-setting-highlight");
        }, 1800);
      }
      onClearFocusTarget?.();
    }, 80);
    return () => window.clearTimeout(timer);
  }, [focusTarget, open, onClearFocusTarget]);

  const set = (key: string, value: unknown) => {
    settingEpochRef.current += 1;
    const nextSnapshot = { ...settingsRef.current, [key]: value };
    settingsRef.current = nextSnapshot;
    const done = ipc.setSetting(key, value).catch(() => {});
    setSettings(nextSnapshot);
    return done;
  };

  const enableAiMaster = () => {
    settingEpochRef.current += 1;
    setAi((prev) => (prev ? { ...prev, enabled: true } : prev));
    void ipc.aiSetEnabled(true).catch(() => {});
  };

  const bool = (key: string) => settings[key] === true;
  const str = (key: string) =>
    typeof settingsRef.current[key] === "string"
      ? (settingsRef.current[key] as string)
      : "";

  const sanitizeEndpointUrl = (raw?: string): string | undefined => {
    if (!raw) return undefined;
    try {
      const parsed = new URL(raw.trim());
      parsed.username = "";
      parsed.password = "";
      parsed.search = "";
      parsed.hash = "";
      return parsed.toString();
    } catch {
      return "<redacted-url>";
    }
  };

  const providers = useMemo(
    () => mergeProvidersConfig(settings["ai.providers_config"], ai?.byo_configured),
    [settings, ai?.byo_configured],
  );

  const reconcileAiRoutes = (
    nextProviders: AiProviderDefinition[],
    modelChange?: { providerId: string; oldModelId: string; newModelId?: string },
  ) => {
    const currentEngine = str("ai.engine") || ai?.engine || "local";
    const currentModel = str("ai.byo_model");

    if (currentEngine !== "local" && currentEngine !== "chatgpt") {
      const prov = nextProviders.find((p) => p.id === currentEngine && p.enabled);
      if (!prov || prov.models.length === 0) {
        set("ai.engine", "local");
        set("ai.byo_model", "");
        setAi((prev) => (prev ? { ...prev, engine: "local" } : prev));
      } else if (
        modelChange &&
        modelChange.providerId === currentEngine &&
        (currentModel === modelChange.oldModelId || !currentModel)
      ) {
        const nextM =
          modelChange.newModelId || prov.defaultModel || prov.models[0]?.id || "";
        set("ai.byo_model", nextM);
      } else if (currentModel && !prov.models.some((m) => m.id === currentModel)) {
        set("ai.byo_model", prov.defaultModel || prov.models[0]?.id || "");
      }
    }

    const writingEng = str("ai.writing_engine") || "same";
    const writingMod = str("ai.writing_model");
    if (writingEng !== "same" && writingEng !== "local" && writingEng !== "chatgpt") {
      const wProv = nextProviders.find((p) => p.id === writingEng && p.enabled);
      if (!wProv || wProv.models.length === 0) {
        set("ai.writing_engine", "same");
        set("ai.writing_model", "");
      } else if (
        modelChange &&
        modelChange.providerId === writingEng &&
        (writingMod === modelChange.oldModelId || !writingMod)
      ) {
        const nextM =
          modelChange.newModelId || wProv.defaultModel || wProv.models[0]?.id || "";
        if (nextM) {
          set("ai.writing_model", nextM);
        } else {
          set("ai.writing_engine", "same");
          set("ai.writing_model", "");
        }
      } else if (writingMod && !wProv.models.some((m) => m.id === writingMod)) {
        const nextM = wProv.defaultModel || wProv.models[0]?.id || "";
        if (nextM) {
          set("ai.writing_model", nextM);
        } else {
          set("ai.writing_engine", "same");
          set("ai.writing_model", "");
        }
      }
    }

    const fbEng = str("ai.fallback_engine") || "local";
    if (fbEng !== "local" && fbEng !== "none" && fbEng !== "chatgpt") {
      const fbProv = nextProviders.find((p) => p.id === fbEng && p.enabled);
      if (!fbProv || fbProv.models.length === 0) {
        set("ai.fallback_engine", "local");
      }
    }
  };

  const saveProviders = (
    next: AiProviderDefinition[],
    modelChange?: { providerId: string; oldModelId: string; newModelId?: string },
  ) => {
    const serialized = serializeProvidersConfig(next);
    set("ai.providers_config", serialized);
    reconcileAiRoutes(next, modelChange);
  };

  const activeProvider = useMemo(
    () => providers.find((p) => p.id === activeProviderId) ?? null,
    [providers, activeProviderId],
  );

  useEffect(() => {
    setBaseUrlDraft(activeProvider?.baseUrl ?? "");
    setEditingModelId(null);
    setEditingModelDraft("");
  }, [activeProviderId]);

  useEffect(() => {
    if (activeProvider) {
      setBaseUrlDraft(activeProvider.baseUrl);
    }
  }, [activeProvider?.baseUrl]);

  const updateProvider = (
    id: string,
    updater: (prev: AiProviderDefinition) => AiProviderDefinition,
    modelChange?: { providerId: string; oldModelId: string; newModelId?: string },
  ) => {
    const next = providers.map((p) => (p.id === id ? updater(p) : p));
    saveProviders(next, modelChange);
  };

  const commitBaseUrlDraft = (provider: AiProviderDefinition): AiProviderDefinition => {
    const cleaned = baseUrlDraft.trim().replace(/\/+$/, "");
    if (!cleaned || cleaned === provider.baseUrl) return provider;
    const updated = { ...provider, baseUrl: cleaned };
    updateProvider(provider.id, (prev) => ({ ...prev, baseUrl: cleaned }));
    return updated;
  };

  const download = () => {
    setDownloadNote(S.aiModelDownloading);
    ipc
      .aiDownloadModel(
        (t) => setDownloadNote(`${S.aiModelDownloading} ${t}`),
        () => {
          setDownloadNote(null);
          reload();
        },
      )
      .catch((e) => {
        const msg = String(e);
        setDownloadNote(msg);
        setAiDiagnosticError({
          provider: "Local On-Device Model",
          message: msg,
        });
      });
  };

  const handleSaveProviderKey = async (providerId: string) => {
    const draftKey = (keys[providerId] ?? "").trim();
    try {
      await ipc.aiSetKey(providerId, draftKey || null);
      if (draftKey) {
        enableAiMaster();
      }
      setKeys((k) => ({ ...k, [providerId]: "" }));
      setKeySavedNote(draftKey ? "API key saved to Windows Credential Manager" : "API key cleared");
      setTimeout(() => setKeySavedNote(null), 2500);
      reload();
    } catch (e) {
      setAiDiagnosticError({
        provider: providerId,
        message: String(e),
      });
    }
  };

  const handleRefreshModelsFromEndpoint = async (p: AiProviderDefinition) => {
    setRefreshingModels(true);
    setProviderStatusNote(null);
    setAiDiagnosticError(null);
    try {
      const draftKey = (keys[p.id] ?? "").trim();
      if (draftKey) {
        await ipc.aiSetKey(p.id, draftKey);
        setKeys((k) => ({ ...k, [p.id]: "" }));
      }
      const discovered = await ipc.aiFetchModels(
        p.id,
        p.baseUrl,
        draftKey || null,
        p.apiFormat,
        Boolean(p.allowInsecureHttp),
      );
      if (discovered.length > 0) {
        const infoById = new Map(discovered.map((d) => [d.id, d]));
        const refreshedExisting: ProviderModelItem[] = p.models.map((m) => {
          const info = infoById.get(m.id);
          if (!info) return m;
          return {
            id: m.id,
            contextLength: info.context_length ?? m.contextLength,
            maxOutputTokens: info.max_output_tokens ?? m.maxOutputTokens,
            capabilities: normalizeModelCapabilities(m.id, info.capabilities),
          };
        });
        const existingIds = new Set(p.models.map((m) => m.id));
        const added: ProviderModelItem[] = discovered
          .filter((info) => !existingIds.has(info.id))
          .slice(0, 25)
          .map((info) => ({
            id: info.id,
            contextLength: info.context_length,
            maxOutputTokens: info.max_output_tokens,
            capabilities: normalizeModelCapabilities(info.id, info.capabilities),
          }));
        const mergedModels = [...refreshedExisting, ...added];
        const discoveredSet = new Set(discovered.map((d) => d.id));
        const shouldReplaceDefault =
          !p.defaultModel ||
          (!discoveredSet.has(p.defaultModel) &&
            (Boolean(p.custom) || !p.models.some((m) => m.id === p.defaultModel)));
        const resolvedDefault = shouldReplaceDefault
          ? discovered[0]!.id
          : p.defaultModel;
        updateProvider(p.id, (prev) => ({
          ...prev,
          models: mergedModels,
          defaultModel: resolvedDefault,
        }));
        if (str("ai.engine") === p.id) {
          const curByo = str("ai.byo_model");
          if (!curByo || !discoveredSet.has(curByo)) {
            set("ai.byo_model", resolvedDefault);
          }
        }
        if (str("ai.writing_engine") === p.id) {
          const curWrite = str("ai.writing_model");
          if (!curWrite || !discoveredSet.has(curWrite)) {
            set("ai.writing_model", resolvedDefault);
          }
        }
        setProviderStatusNote(
          added.length > 0
            ? `Connected · Added ${added.length} new models (${discovered.length} available)`
            : `Connected · ${discovered.length} models verified`,
        );
        enableAiMaster();
      } else {
        setProviderStatusNote("Endpoint reachable (0 models listed; add model IDs manually)");
      }
      reload();
    } catch (e) {
      const msg = String(e);
      setAiDiagnosticError({
        provider: p.name,
        message: msg,
        endpoint: sanitizeEndpointUrl(p.baseUrl),
      });
      reloadLogs();
    } finally {
      setRefreshingModels(false);
    }
  };

  const handleCreateCustomProvider = async () => {
    const trimmedName = customName.trim();
    const trimmedUrl = customBaseUrl.trim().replace(/\/+$/, "");
    const trimmedKey = customApiKey.trim();
    if (!trimmedName || !trimmedUrl) {
      setCustomError("Provider name and Base URL are required.");
      return;
    }
    if (
      !/^https:\/\/[^\s]+$/i.test(trimmedUrl) &&
      !isLocalhostHttp(trimmedUrl) &&
      !(customAllowHttp && /^http:\/\/[^\s]+$/i.test(trimmedUrl))
    ) {
      setCustomError(
        "Base URL must start with https:// (or enable Allow unencrypted HTTP for plain http://).",
      );
      return;
    }
    const slug = `custom_${trimmedName
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "_")
      .replace(/^_+|_+$/g, "")
      .slice(0, 36) || Date.now()}`;
    if (providers.some((p) => p.id === slug || p.name.toLowerCase() === trimmedName.toLowerCase())) {
      setCustomError(`A provider named "${trimmedName}" already exists.`);
      return;
    }
    const firstModel = customInitialModel.trim() || (customFormat === "anthropic" ? "claude-sonnet-4-5" : "gpt-4o-mini");
    const newProvider: AiProviderDefinition = {
      id: slug,
      name: trimmedName,
      apiFormat: customFormat,
      baseUrl: trimmedUrl,
      allowInsecureHttp: customAllowHttp,
      enabled: true,
      custom: true,
      defaultModel: firstModel,
      models: [{ id: firstModel, capabilities: inferModelCapabilities(firstModel) }],
      accentBg: "var(--accent-tint)",
      accentFg: "var(--accent-fg)",
      monogram: trimmedName.slice(0, 2).toUpperCase(),
    };
    const next = [...providers, newProvider];
    saveProviders(next);
    if (trimmedKey) {
      try {
        await ipc.aiSetKey(slug, trimmedKey);
      } catch (e) {
        setAiDiagnosticError({
          provider: trimmedName,
          message: String(e),
          endpoint: sanitizeEndpointUrl(trimmedUrl),
        });
      }
    }
    await set("ai.engine", slug);
    await set("ai.byo_model", firstModel);
    enableAiMaster();
    setAi((prev) => (prev ? { ...prev, engine: slug, enabled: true } : prev));
    // Refresh ai_status immediately so the provider modal we open below sees
    // the freshly stored key as `supplied` instead of unset until next reload.
    reload();
    setAddProviderOpen(false);
    setCustomName("");
    setCustomBaseUrl("");
    setCustomAllowHttp(false);
    setCustomApiKey("");
    setCustomInitialModel("");
    setCustomError(null);
    setActiveProviderId(slug);
  };

  // Options for Engine, Default Model, Writing Model, and Fallback Engine
  const engineOptions = useMemo(() => {
    const base = [
      { value: "local", label: "Local On-Device (llama.cpp)" },
      { value: "chatgpt", label: "ChatGPT (OAuth Plan)" },
      ...providers.map((p) => ({
        value: p.id,
        label: p.name,
        badge: p.enabled ? "Enabled" : undefined,
      })),
    ];
    return base;
  }, [providers]);

  const allModelRouteOptions = useMemo(() => {
    const list: { value: string; label: string; badge?: string }[] = [
      {
        value: "local::local",
        label: "Local On-Device · Hardware-matched GGUF",
        badge: "Offline",
      },
    ];
    if (ai?.chatgpt_email) {
      for (const m of chatgptModels) {
        list.push({
          value: `chatgpt::${m}`,
          label: `ChatGPT Plan · ${m}`,
          badge: "Plan",
        });
      }
    }
    for (const p of providers) {
      if (!p.enabled) continue;
      for (const m of p.models) {
        list.push({
          value: `${p.id}::${m.id}`,
          label: `${p.name} · ${m.id}`,
          badge: p.apiFormat === "anthropic" ? "Anthropic" : "OpenAI",
        });
      }
    }
    return list;
  }, [providers, ai?.chatgpt_email, chatgptModels]);

  const currentDefaultComposite = useMemo(() => {
    const eng = str("ai.engine") || ai?.engine || "local";
    if (eng === "local") return "local::local";
    if (eng === "chatgpt") {
      const mod =
        str("ai.byo_model") ||
        ai?.chatgpt_model ||
        chatgptModels[0] ||
        "gpt-4.1-mini";
      return `chatgpt::${mod}`;
    }
    const mod =
      str("ai.byo_model") ||
      providers.find((p) => p.id === eng)?.defaultModel ||
      providers.find((p) => p.id === eng)?.models[0]?.id ||
      "gpt-4o-mini";
    return `${eng}::${mod}`;
  }, [ai?.engine, ai?.chatgpt_model, chatgptModels, settings, providers]);

  const currentWritingComposite = useMemo(() => {
    const wEng = str("ai.writing_engine");
    const wMod = str("ai.writing_model");
    if (!wEng || wEng === "same") return "same";
    if (wEng === "local") return "local::local";
    return `${wEng}::${wMod || "gpt-4o-mini"}`;
  }, [settings]);

  const openGitHubIssueWithLogs = () => {
    const recentLogs = logs
      .slice(-15)
      .map((l) => `[${new Date(l.ts).toISOString()}] [${l.level.toUpperCase()}] ${l.msg}`)
      .join("\n");
    const title = encodeURIComponent(
      `[AI Provider Error] ${aiDiagnosticError?.provider ?? "Custom Endpoint"}: ${
        aiDiagnosticError?.message.slice(0, 70) ?? "Connection failure"
      }`,
    );
    const body = encodeURIComponent(
      `### Provider & Endpoint\n- **Provider**: ${
        aiDiagnosticError?.provider ?? "Unknown"
      }\n- **Base URL**: ${aiDiagnosticError?.endpoint ?? "N/A"}\n- **Error**: \`${
        aiDiagnosticError?.message ?? ""
      }\`\n\n### Recent Debug Logs\n\`\`\`text\n${
        recentLogs || "No recent logs recorded."
      }\n\`\`\``,
    );
    void ipc.openExternalUrl(
      `https://github.com/chirag-gamer/cracktivity/issues/new?title=${title}&body=${body}`,
    );
  };

  const currentTabMeta =
    SETTINGS_TABS.find((t) => t.id === activeTab) ?? SETTINGS_TABS[0]!;

  const sectionProps: SettingsSectionProps = {
    title: currentTabMeta.label,
    subtitle: currentTabMeta.subtitle,
    settings,
    set: (key, value) => Promise.resolve(set(key, value)),
    bool,
    str,
    accounts: accountsList,
    accountDrafts,
    setAccountDrafts,
    reload,
    hosts,
    unreadDiag,
    storage,
    audit,
    logs,
    mcpInfo,
    mcpAuditOpen,
    setMcpAuditOpen,
    diagLogsOpen,
    setDiagLogsOpen,
    reloadLogs,
  };

  return (
    <>
    <Dialog
      modalType="modal"
      open={open}
      onOpenChange={(_, d) => {
        if (!d.open && !activeProvider && !addProviderOpen && httpConfirmTarget === null) {
          handleClose();
        }
      }}
    >
      <DialogSurface
        className="settings-modal-surface"
        backdrop={{ appearance: "dimmed", className: "dialog-blur-backdrop" }}
        data-testid="settings-view"
        aria-label={S.settings}
      >
        <div className="settings-modal-layout">
          <aside className="settings-modal-rail">
            <div className="settings-modal-rail-head">
              <DialogTitle as="h2" className="settings-modal-rail-title">
                {S.settings}
              </DialogTitle>
            </div>
            <nav
              className="settings-modal-nav"
              role="tablist"
              aria-orientation="vertical"
              aria-label="Settings sections"
            >
              {SETTINGS_TABS.map((tab) => {
                const selected = activeTab === tab.id;
                return (
                  <button
                    key={tab.id}
                    type="button"
                    role="tab"
                    aria-selected={selected}
                    data-testid={`settings-tab-${tab.id}`}
                    className={`settings-modal-nav-item${selected ? " is-active" : ""}`}
                    onClick={() => setActiveTab(tab.id)}
                  >
                    <span className="settings-modal-nav-icon" aria-hidden="true">
                      {tabIcon(tab.id)}
                    </span>
                    <span>{tab.label}</span>
                  </button>
                );
              })}
            </nav>
            <div className="settings-modal-rail-foot">
              <span>Encrypted local store · Zero telemetry</span>
            </div>
          </aside>

          <div className="settings-modal-main">
            <button
              type="button"
              className="settings-modal-close"
              aria-label="Close settings"
              data-testid="settings-close"
              title="Close (Esc)"
              onClick={handleClose}
            >
              <IconDismiss size={16} />
            </button>

            <div className="settings-modal-body">
              {activeTab === "accounts" && <AccountsSettings {...sectionProps} />}
              {activeTab === "appearance" && <AppearanceSettings {...sectionProps} />}
              {activeTab === "layout" && <LayoutSettings {...sectionProps} />}
              {activeTab === "reading" && <ReadingSettings {...sectionProps} />}
              {activeTab === "compose" && <ComposeSettings {...sectionProps} />}
              {activeTab === "inbox_rules" && <InboxRulesSettings {...sectionProps} />}
              {activeTab === "notifications" && <NotificationsSettings {...sectionProps} />}
              {activeTab === "keyboard" && <KeyboardSettings {...sectionProps} />}
              {activeTab === "privacy" && <PrivacySettings {...sectionProps} />}

              {activeTab === "ai" && (
                <section
                  role="tabpanel"
                  aria-label={S.settingsAi}
                  className="settings-page-section"
                >
                  <header className="settings-page-header">
                    <h2 className="settings-page-title">{currentTabMeta.label}</h2>
                    <p className="settings-page-subtitle">{currentTabMeta.subtitle}</p>
                  </header>

                  {ai && (
                    <div className="settings-group-block">
                      <div className="settings-row-item">
                        <div className="settings-row-info">
                          <span className="settings-row-label">{S.aiMasterSwitch}</span>
                          <span className="settings-row-desc">
                            Enable thread summaries, draft replies, and compose rewrites.
                          </span>
                        </div>
                        <div className="settings-row-control">
                          <Switch
                            checked={ai.enabled}
                            aria-label={S.aiMasterSwitch}
                            data-testid="ai-master-switch"
                            onChange={(_, d) => {
                              ipc.aiSetEnabled(d.checked).then(reload).catch(() => {});
                            }}
                          />
                        </div>
                      </div>
                      {!ai.enabled && (
                        <div className="jan-inline-warn" role="status" data-testid="ai-disabled-warning">
                          <span>
                            AI features are currently disabled. Turn AI on to use Compose drafting, tone rewrites, and summaries.
                          </span>
                          <UiButton
                            size="sm"
                            variant="primary"
                            data-testid="ai-turn-on-btn"
                            onClick={enableAiMaster}
                          >
                            Turn AI On
                          </UiButton>
                        </div>
                      )}
                    </div>
                  )}

                  {ai && (
                    <>
                      {/* 1. Local AI Model Row (with slide switch + tier + download/delete) */}
                      <div className="jan-card" data-testid="local-ai-card">
                        <div className="jan-card-header">
                          <span className="jan-card-title">Local AI Model (On-Device)</span>
                          <BadgePill
                            variant={
                              ai.engine_present === false
                                ? "warning"
                                : ai.model_downloaded
                                  ? "success"
                                  : "neutral"
                            }
                            size="xs"
                          >
                            <span data-testid="ai-model-state">
                              {ai.engine_present === false
                                ? S.aiEngineMissing
                                : ai.model_downloaded
                                  ? S.aiModelReady
                                  : S.aiModelDownload}
                            </span>
                          </BadgePill>
                        </div>

                        <div className="jan-provider-row">
                          <div className="jan-provider-left">
                            <span
                              className="jan-provider-avatar"
                              style={{
                                background: "var(--accent-tint)",
                                color: "var(--accent-fg)",
                              }}
                            >
                              <IconBot size={15} />
                            </span>
                  <div className="jan-provider-meta">
                    <div className="jan-provider-name">
                      llama.cpp Local Engine ({ai.tier.toUpperCase()} tier)
                    </div>
                    <div className="jan-provider-sub">
                      {ai.tier_reason} · {Math.round(ai.model_disk_bytes / 1e6)} MB on disk
                    </div>
                  </div>
                </div>

                <div className="jan-provider-actions">
                  {!ai.model_downloaded ? (
                    <UiButton
                      variant="primary"
                      size="xs"
                      onClick={download}
                      data-testid="ai-download"
                    >
                      {downloadNote ?? S.aiModelDownload}
                    </UiButton>
                  ) : (
                    <UiButton
                      variant="ghost"
                      size="xs"
                      onClick={() => ipc.aiDeleteModel().then(reload).catch(() => {})}
                    >
                      {S.aiModelDelete}
                    </UiButton>
                  )}
                  <UiSwitch
                    checked={ai.enabled && ai.engine === "local"}
                    label="Use Local AI Model"
                    testId="local-ai-switch"
                    onChange={(checked) => {
                      if (checked) {
                        void ipc.aiSetEnabled(true).then(() => {
                          set("ai.engine", "local");
                          reload();
                        });
                      } else if (ai.engine === "local") {
                        const firstActive = providers.find((p) => p.enabled)?.id ?? "openai";
                        set("ai.engine", firstActive);
                        reload();
                      }
                    }}
                  />
                </div>
              </div>

              <div className="jan-local-controls">
                <div className="jan-control-col">
                  <label htmlFor="ai-tier">
                    {S.aiTier} ({ai.tier_reason})
                  </label>
                  <UiSelect
                    id="ai-tier"
                    testId="ai-tier"
                    value={ai.tier_is_override ? ai.tier : "auto"}
                    options={[
                      { value: "auto", label: `${S.aiTierAuto} (${ai.tier})` },
                      ...TIERS.map((t) => ({
                        value: t,
                        label: `${t.toUpperCase()} tier`,
                      })),
                    ]}
                    onChange={(val) => {
                      set("ai.tier_override", val === "auto" ? null : val);
                      setTimeout(reload, 60);
                    }}
                  />
                </div>

                <div className="jan-control-col">
                  <label htmlFor="ai-engine">{S.aiEngine}</label>
                  <UiSelect
                    id="ai-engine"
                    testId="ai-engine"
                    value={ai.engine}
                    options={engineOptions}
                    onChange={(val) => {
                      set("ai.engine", val);
                      if (val !== "local") enableAiMaster();
                      setAi((prev) =>
                        prev ? { ...prev, engine: val, enabled: val !== "local" ? true : prev.enabled } : prev,
                      );
                    }}
                  />
                </div>
              </div>
            </div>

            {/* 2. Default Model, Writing Model & Fallback Routing Card */}
            <div className="jan-card" data-testid="ai-routing-card">
              <div className="jan-card-header">
                <span className="jan-card-title">
                  Model Routing & Automatic Fallback
                </span>
                <Text size={200} className="hint">
                  Pick a default model for summarization, a dedicated model for writing/replies, and a fallback engine.
                </Text>
              </div>
              <div className="jan-routing-grid">
                <div className="jan-control-col">
                  <label htmlFor="ai-default-model">
                    Default Model (Summaries & General)
                  </label>
                  <UiSelect
                    id="ai-default-model"
                    testId="ai-default-model"
                    value={currentDefaultComposite}
                    options={allModelRouteOptions}
                    onChange={(composite) => {
                      const [engId, modId] = composite.split("::");
                      if (engId) {
                        set("ai.engine", engId);
                        if (engId !== "local") enableAiMaster();
                        setAi((prev) =>
                          prev
                            ? { ...prev, engine: engId, enabled: engId !== "local" ? true : prev.enabled }
                            : prev,
                        );
                      }
                      if (modId && engId !== "local") {
                        set("ai.byo_model", modId);
                      }
                    }}
                  />
                </div>

                <div className="jan-control-col">
                  <label htmlFor="ai-writing-route">
                    Writing & Draft Reply Model
                  </label>
                  <UiSelect
                    id="ai-writing-route"
                    testId="ai-writing-route"
                    value={currentWritingComposite}
                    options={[
                      {
                        value: "same",
                        label: "Same as Default Model",
                        badge: "Auto",
                      },
                      ...allModelRouteOptions,
                    ]}
                    onChange={(composite) => {
                      if (composite === "same") {
                        set("ai.writing_engine", "same");
                        set("ai.writing_model", "");
                      } else {
                        const [engId, modId] = composite.split("::");
                        set("ai.writing_engine", engId || "same");
                        set("ai.writing_model", modId || "");
                        enableAiMaster();
                      }
                    }}
                  />
                </div>

                <div className="jan-control-col">
                  <label htmlFor="ai-fallback-engine">
                    Fallback Engine (on API error)
                  </label>
                  <UiSelect
                    id="ai-fallback-engine"
                    testId="ai-fallback-engine"
                    value={str("ai.fallback_engine") || "local"}
                    options={[
                      {
                        value: "local",
                        label: "Local On-Device Model (llama.cpp)",
                        badge: "Recommended",
                      },
                      ...providers
                        .filter((p) => p.enabled)
                        .map((p) => ({
                          value: p.id,
                          label: `${p.name} (${p.defaultModel || p.models[0]?.id || "default"})`,
                        })),
                      { value: "none", label: "Disabled (never fall back)" },
                    ]}
                    onChange={(val) => set("ai.fallback_engine", val)}
                  />
                </div>
              </div>
            </div>

            {/* 3. External APIs Card (matching Jan's Model Providers list in image 1) */}
            <div className="jan-card" data-testid="external-apis-card">
              <div className="jan-card-header">
                <div>
                  <span className="jan-card-title">External APIs</span>
                  <p className="jan-card-desc">
                    Enable any provider and click the gear icon to configure its API Key, Base URL, and Models.
                  </p>
                </div>
                <UiButton
                  variant="secondary"
                  size="sm"
                  icon={<IconAdd size={14} />}
                  data-testid="add-provider-trigger"
                  onClick={() => {
                    setCustomError(null);
                    setAddProviderOpen(true);
                  }}
                >
                  Add Provider
                </UiButton>
              </div>

              <div className="jan-provider-list">
                {providers.map((p) => {
                  const hasKey = Boolean(ai.byo_configured[p.id]);
                  const isCurrentDefault = ai.engine === p.id;
                  return (
                    <div
                      key={p.id}
                      className={`jan-provider-row${p.enabled ? " is-enabled" : ""}`}
                      data-testid={`provider-row-${p.id}`}
                    >
                      <div className="jan-provider-left">
                        <span
                          className="jan-provider-avatar"
                          style={{
                            background: p.accentBg,
                            color: p.accentFg,
                          }}
                        >
                          {p.monogram}
                        </span>
                        <div className="jan-provider-meta">
                          <div className="jan-provider-name-line">
                            <span className="jan-provider-name">{p.name}</span>
                            {p.custom && (
                              <BadgePill variant="ai" size="xs">
                                Custom
                              </BadgePill>
                            )}
                            {hasKey && (
                              <BadgePill variant="success" size="xs">
                                {S.aiKeySet}
                              </BadgePill>
                            )}
                            {isCurrentDefault && (
                              <BadgePill variant="brand" size="xs">
                                Active Default
                              </BadgePill>
                            )}
                            {isUnencryptedRemoteHttp(p.baseUrl) && (
                              <BadgePill
                                variant="warning"
                                size="xs"
                                data-testid={`provider-not-encrypted-${p.id}`}
                              >
                                {S.aiNotEncryptedBadge}
                              </BadgePill>
                            )}
                          </div>
                          <div className="jan-provider-sub">
                            {p.models.length} Models · <code>{p.baseUrl}</code>
                          </div>
                        </div>
                      </div>

                      <div className="jan-provider-actions">
                        {p.enabled && (
                          <IconButton
                            label={`Configure ${p.name}`}
                            size="sm"
                            variant="ghost"
                            data-testid={`provider-settings-btn-${p.id}`}
                            onClick={() => {
                              setProviderStatusNote(null);
                              setKeySavedNote(null);
                              setKeyRevealed(false);
                              setShowAddModelBar(false);
                              setActiveProviderId(p.id);
                            }}
                          >
                            <IconSettings size={15} />
                          </IconButton>
                        )}
                        <UiSwitch
                          checked={p.enabled}
                          label={`Enable ${p.name}`}
                          testId={`provider-toggle-${p.id}`}
                          onChange={(nextEnabled) => {
                            updateProvider(p.id, (prev) => ({
                              ...prev,
                              enabled: nextEnabled,
                            }));
                            if (nextEnabled) {
                              enableAiMaster();
                              setProviderStatusNote(null);
                              setKeySavedNote(null);
                              setActiveProviderId(p.id);
                            }
                          }}
                        />
                      </div>
                    </div>
                  );
                })}

                {/* Sign in with ChatGPT OAuth Row */}
                <div
                  className="jan-provider-row"
                  data-testid="ai-chatgpt-row"
                >
                  <div className="jan-provider-left">
                    <span
                      className="jan-provider-avatar"
                      style={{
                        background: "var(--accent-tint)",
                        color: "var(--accent-fg)",
                      }}
                    >
                      <IconSparkle size={14} />
                    </span>
                    <div className="jan-provider-meta">
                      <div className="jan-provider-name-line">
                        <span className="jan-provider-name">
                          ChatGPT Subscription (OAuth)
                        </span>
                        {ai.chatgpt_email && (
                          <BadgePill variant="success" size="xs">
                            Connected
                          </BadgePill>
                        )}
                      </div>
                      <div className="jan-provider-sub">
                        {ai.chatgpt_email
                          ? `${S.aiChatgptConnected} ${ai.chatgpt_email} · ${S.aiChatgptPlanActive}`
                          : S.aiChatgptHint}
                      </div>
                    </div>
                  </div>
                  <div className="jan-provider-actions">
                    {ai.chatgpt_email && (
                      <UiSelect
                        id="ai-chatgpt-model"
                        testId="ai-chatgpt-model"
                        ariaLabel="ChatGPT Plan Model"
                        value={
                          str("ai.byo_model") ||
                          ai.chatgpt_model ||
                          chatgptModels[0] ||
                          "gpt-4.1-mini"
                        }
                        options={chatgptModels.map((m) => ({ value: m, label: m }))}
                        onChange={(val) => {
                          set("ai.engine", "chatgpt");
                          set("ai.byo_model", val);
                          setAi((prev) =>
                            prev ? { ...prev, engine: "chatgpt", chatgpt_model: val } : prev,
                          );
                        }}
                      />
                    )}
                    {ai.chatgpt_email ? (
                      <button
                        type="button"
                        className="link-button"
                        disabled={chatgptBusy}
                        onClick={() => {
                          setChatgptError(null);
                          setChatgptBusy(true);
                          ipc
                            .aiChatgptDisconnect()
                            .then(reload)
                            .catch((e) => setChatgptError(String(e)))
                            .finally(() => setChatgptBusy(false));
                        }}
                        data-testid="ai-chatgpt-disconnect"
                      >
                        {S.aiChatgptDisconnect}
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="primary-button"
                        disabled={chatgptBusy}
                        onClick={() => {
                          setChatgptError(null);
                          setChatgptBusy(true);
                          ipc
                            .aiChatgptConnect()
                            .then(() => {
                              set("ai.engine", "chatgpt");
                              enableAiMaster();
                              reload();
                            })
                            .catch((e) => setChatgptError(String(e)))
                            .finally(() => setChatgptBusy(false));
                        }}
                        data-testid="ai-chatgpt-connect"
                      >
                        {chatgptBusy ? S.aiChatgptBusy : S.aiChatgptConnect}
                      </button>
                    )}
                    {chatgptBusy && (
                      <button
                        type="button"
                        className="link-button"
                        onClick={() => void ipc.aiChatgptCancel().catch(() => {})}
                        data-testid="ai-chatgpt-cancel"
                      >
                        {S.aiCancel}
                      </button>
                    )}
                    <UiSwitch
                      checked={ai.engine === "chatgpt"}
                      label="Use ChatGPT OAuth"
                      onChange={(checked) => {
                        set("ai.engine", checked ? "chatgpt" : "local");
                        if (checked) enableAiMaster();
                        setAi((prev) =>
                          prev
                            ? {
                                ...prev,
                                engine: checked ? "chatgpt" : "local",
                                enabled: checked ? true : prev.enabled,
                              }
                            : prev,
                        );
                      }}
                    />
                  </div>
                </div>
              </div>

              {chatgptError && (
                <div
                  className="error-text"
                  role="alert"
                  data-testid="ai-chatgpt-error"
                >
                  {chatgptError}
                </div>
              )}

              <Text size={200} className="hint" style={{ marginTop: 8, display: "block" }}>
                {S.aiCostNote}
              </Text>
            </div>

            {/* 4. Diagnostic Error & GitHub Issue Reporter Banner */}
            {aiDiagnosticError && (
              <div
                className="jan-diag-error-card"
                role="alert"
                data-testid="ai-error-diagnostic"
              >
                <div className="jan-diag-error-head">
                  <span className="jan-diag-error-title">
                    <IconWarning size={15} />
                    <span>
                      AI Endpoint Error ({aiDiagnosticError.provider})
                    </span>
                  </span>
                  <IconButton
                    label="Dismiss error"
                    size="xs"
                    onClick={() => setAiDiagnosticError(null)}
                  >
                    <IconDismiss size={13} />
                  </IconButton>
                </div>
                <p className="jan-diag-error-msg">{aiDiagnosticError.message}</p>
                <div className="jan-diag-log-preview">
                  {logs.slice(-5).map((l, idx) => (
                    <div key={idx} className="jan-diag-log-line">
                      [{new Date(l.ts).toLocaleTimeString()}] {l.level}: {l.msg}
                    </div>
                  ))}
                </div>
                <div className="jan-diag-actions">
                  <UiButton
                    variant="secondary"
                    size="xs"
                    icon={diagCopied ? <IconCheck size={13} /> : <IconCopy size={13} />}
                    onClick={() => {
                      const payload = `Provider: ${aiDiagnosticError.provider}\nEndpoint: ${
                        aiDiagnosticError.endpoint ?? ""
                      }\nError: ${aiDiagnosticError.message}\nLogs:\n${logs
                        .slice(-15)
                        .map((l) => `${new Date(l.ts).toISOString()} [${l.level}] ${l.msg}`)
                        .join("\n")}`;
                      void navigator.clipboard?.writeText(payload);
                      setDiagCopied(true);
                      setTimeout(() => setDiagCopied(false), 2000);
                    }}
                  >
                    {diagCopied ? "Copied Debug Logs" : "Copy Debug Logs"}
                  </UiButton>
                  <UiButton
                    variant="primary"
                    size="xs"
                    icon={<IconBug size={13} />}
                    trailingIcon={<IconExternal size={12} />}
                    data-testid="ai-report-issue-btn"
                    onClick={openGitHubIssueWithLogs}
                  >
                    Open Issue on GitHub
                  </UiButton>
                </div>
              </div>
            )}
          </>
        )}
      </section>
              )}

      {/* Provider Detail Popup Modal & Custom Provider Dialog live outside settings-view Dialog to avoid nested FocusTrap/inert conflicts */}
              {activeTab === "mcp" && <McpSettings {...sectionProps} />}
              {activeTab === "data" && <DataSettings {...sectionProps} />}
              {activeTab === "about" && <AboutSettings {...sectionProps} />}
            </div>
          </div>
        </div>
      </DialogSurface>
    </Dialog>

      <Dialog
        open={Boolean(activeProvider)}
        onOpenChange={(_, d) => {
          if (!d.open) {
            if (activeProvider) commitBaseUrlDraft(activeProvider);
            setEditingModelId(null);
            setActiveProviderId(null);
          }
        }}
      >
        <DialogSurface
          className="jan-provider-modal-surface"
          backdrop={{ className: "dialog-blur-backdrop" }}
          data-testid="provider-detail-modal"
        >
          {activeProvider && (
            <DialogBody>
              <DialogTitle>
                <div className="jan-modal-header">
                  <div className="jan-provider-left">
                    <span
                      className="jan-provider-avatar"
                      style={{
                        background: activeProvider.accentBg,
                        color: activeProvider.accentFg,
                      }}
                    >
                      {activeProvider.monogram}
                    </span>
                    <span>{activeProvider.name}</span>
                    {ai?.byo_configured[activeProvider.id] && (
                      <BadgePill variant="success" size="xs">
                        {S.aiKeySet}
                      </BadgePill>
                    )}
                  </div>
                  <div className="jan-provider-actions">
                    <UiSwitch
                      checked={activeProvider.enabled}
                      label={`Enable ${activeProvider.name}`}
                      onChange={(checked) => {
                        updateProvider(activeProvider.id, (prev) => ({
                          ...prev,
                          enabled: checked,
                        }));
                        if (checked) enableAiMaster();
                      }}
                    />
                    <IconButton
                      label="Close provider settings"
                      size="xs"
                      data-testid="provider-modal-close"
                      onClick={() => {
                        commitBaseUrlDraft(activeProvider);
                        setEditingModelId(null);
                        setActiveProviderId(null);
                      }}
                    >
                      <IconDismiss size={15} />
                    </IconButton>
                  </div>
                </div>
              </DialogTitle>
              <DialogContent className="jan-modal-body">
                {/* API Key & Base URL Card (exact layout from image 2) */}
                <div className="jan-detail-card">
                  <div className="jan-detail-block">
                    <div className="jan-detail-label">API Key</div>
                    <p className="jan-detail-desc">
                      The {activeProvider.name} API uses API keys for authentication.
                      {activeProvider.apiKeysUrl && (
                        <>
                          {" "}
                          Visit your{" "}
                          <a
                            href={activeProvider.apiKeysUrl}
                            className="jan-accent-link"
                            onClick={(e) => {
                              e.preventDefault();
                              void ipc.openExternalUrl(activeProvider.apiKeysUrl!);
                            }}
                          >
                            API Keys
                          </a>{" "}
                          page to retrieve the API key you&apos;ll use in your requests.
                        </>
                      )}
                    </p>
                    <div className="jan-secret-input-row">
                      <div className="jan-secret-input-wrap">
                        <input
                          type={keyRevealed ? "text" : "password"}
                          className="jan-secret-input"
                          placeholder={
                            ai?.byo_configured[activeProvider.id]
                              ? "•••••••••••••••• (Stored in Windows Credential Manager)"
                              : "Insert API Key"
                          }
                          value={keys[activeProvider.id] ?? ""}
                          data-testid="byo-key-input"
                          aria-label={S.aiKeyPlaceholder}
                          onChange={(e) =>
                            setKeys((k) => ({
                              ...k,
                              [activeProvider.id]: e.target.value,
                            }))
                          }
                          onKeyDown={(e) => {
                            if (e.key === "Enter") {
                              e.preventDefault();
                              e.stopPropagation();
                              void handleSaveProviderKey(activeProvider.id);
                            }
                          }}
                        />
                        <div className="jan-secret-inline-btns">
                          <button
                            type="button"
                            className="jan-inline-icon-btn"
                            aria-label={keyRevealed ? "Hide API Key" : "Reveal API Key"}
                            onClick={() => setKeyRevealed((v) => !v)}
                          >
                            {keyRevealed ? <IconEyeOff size={14} /> : <IconEye size={14} />}
                          </button>
                          <button
                            type="button"
                            className="jan-inline-icon-btn"
                            aria-label="Copy API Key"
                            disabled={!keys[activeProvider.id]}
                            onClick={() => {
                              const val = keys[activeProvider.id];
                              if (!val) return;
                              void navigator.clipboard?.writeText(val);
                              setKeyCopied(true);
                              setTimeout(() => setKeyCopied(false), 1800);
                            }}
                          >
                            {keyCopied ? <IconCheck size={14} /> : <IconCopy size={14} />}
                          </button>
                        </div>
                      </div>
                      <UiButton
                        variant="primary"
                        size="sm"
                        data-testid="provider-save-key"
                        onClick={() => void handleSaveProviderKey(activeProvider.id)}
                      >
                        {S.aiSaveKey}
                      </UiButton>
                    </div>
                    {keySavedNote && (
                      <div className="jan-status-ok" role="status">
                        {keySavedNote}
                      </div>
                    )}
                  </div>

                  <div className="jan-detail-block">
                    <div className="jan-detail-label">Base URL</div>
                    <p className="jan-detail-desc">
                      The base endpoint to use.
                      {activeProvider.docsUrl && (
                        <>
                          {" "}
                          See the{" "}
                          <a
                            href={activeProvider.docsUrl}
                            className="jan-accent-link"
                            onClick={(e) => {
                              e.preventDefault();
                              void ipc.openExternalUrl(activeProvider.docsUrl!);
                            }}
                          >
                            {activeProvider.docsLabel ??
                              `${activeProvider.name} API documentation`}
                          </a>{" "}
                          for more information.
                        </>
                      )}
                    </p>
                    <div className="jan-secret-input-row">
                      <input
                        type="text"
                        className="jan-baseurl-input"
                        value={baseUrlDraft}
                        placeholder="https://api.openai.com/v1"
                        data-testid="provider-baseurl-input"
                        onChange={(e) => setBaseUrlDraft(e.target.value)}
                        onBlur={() => commitBaseUrlDraft(activeProvider)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            e.preventDefault();
                            e.stopPropagation();
                            const committed = commitBaseUrlDraft(activeProvider);
                            void handleRefreshModelsFromEndpoint(committed);
                          }
                        }}
                      />
                      <UiButton
                        variant="secondary"
                        size="sm"
                        loading={refreshingModels}
                        data-testid="provider-test-btn"
                        onClick={() => {
                          const committed = commitBaseUrlDraft(activeProvider);
                          void handleRefreshModelsFromEndpoint(committed);
                        }}
                      >
                        Test &amp; Sync
                      </UiButton>
                    </div>
                    <div
                      style={{
                        display: "flex",
                        alignItems: "center",
                        justifyContent: "space-between",
                        gap: 10,
                        marginTop: 8,
                      }}
                    >
                      <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                        <span className="settings-row-label" style={{ fontSize: 12 }}>
                          {S.aiAllowHttpLabel}
                        </span>
                        {(isUnencryptedRemoteHttp(baseUrlDraft) ||
                          (Boolean(activeProvider.allowInsecureHttp) &&
                            isHttpUrl(baseUrlDraft))) && (
                          <BadgePill variant="warning" size="xs" data-testid="modal-not-encrypted">
                            {S.aiNotEncryptedBadge}
                          </BadgePill>
                        )}
                      </div>
                      <Switch
                        checked={Boolean(activeProvider.allowInsecureHttp)}
                        aria-label={S.aiAllowHttpLabel}
                        data-testid="provider-allow-http"
                        onChange={(_, d) => {
                          commitBaseUrlDraft(activeProvider);
                          if (d.checked) {
                            setHttpConfirmTarget({ providerId: activeProvider.id });
                          } else {
                            updateProvider(activeProvider.id, (prev) => ({
                              ...prev,
                              allowInsecureHttp: false,
                            }));
                          }
                        }}
                      />
                    </div>
                    {providerStatusNote && (
                      <div className="jan-status-ok" role="status">
                        {providerStatusNote}
                      </div>
                    )}
                  </div>
                </div>

                {/* Models Card (exact layout from image 2: Refresh ↻, Add +, capabilities Wrench/Eye, Edit, Delete) */}
                <div className="jan-detail-card">
                  <div className="jan-models-header">
                    <span className="jan-detail-label">Models</span>
                    <div className="jan-models-header-actions">
                      <IconButton
                        label="Refresh models from endpoint"
                        size="xs"
                        variant="secondary"
                        data-testid="provider-refresh-models"
                        disabled={refreshingModels}
                        onClick={() => {
                          const committed = commitBaseUrlDraft(activeProvider);
                          void handleRefreshModelsFromEndpoint(committed);
                        }}
                      >
                        <IconSync
                          size={14}
                          className={refreshingModels ? "spin-icon" : ""}
                        />
                      </IconButton>
                      <IconButton
                        label="Add model ID"
                        size="xs"
                        variant="secondary"
                        data-testid="provider-add-model-toggle"
                        onClick={() => {
                          setEditingModelId(null);
                          setShowAddModelBar((v) => !v);
                        }}
                      >
                        <IconAdd size={14} />
                      </IconButton>
                    </div>
                  </div>

                  {showAddModelBar && (
                    <div className="jan-add-model-bar">
                      <input
                        type="text"
                        autoFocus
                        className="jan-baseurl-input"
                        placeholder="Enter model ID (e.g. gpt-4.1, claude-sonnet-4-5, deepseek-chat)"
                        value={newModelIdInput}
                        data-testid="provider-new-model-input"
                        onChange={(e) => setNewModelIdInput(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" && newModelIdInput.trim()) {
                            e.preventDefault();
                            e.stopPropagation();
                            const id = newModelIdInput.trim();
                            if (!activeProvider.models.some((m) => m.id === id)) {
                              updateProvider(activeProvider.id, (prev) => ({
                                ...prev,
                                models: [
                                  { id, capabilities: inferModelCapabilities(id) },
                                  ...prev.models,
                                ],
                              }));
                            }
                            setNewModelIdInput("");
                            setShowAddModelBar(false);
                          } else if (e.key === "Escape") {
                            e.preventDefault();
                            e.stopPropagation();
                            setNewModelIdInput("");
                            setShowAddModelBar(false);
                          }
                        }}
                      />
                      <UiButton
                        variant="primary"
                        size="xs"
                        data-testid="provider-new-model-submit"
                        disabled={!newModelIdInput.trim()}
                        onClick={() => {
                          const id = newModelIdInput.trim();
                          if (!id) return;
                          if (!activeProvider.models.some((m) => m.id === id)) {
                            updateProvider(activeProvider.id, (prev) => ({
                              ...prev,
                              models: [
                                { id, capabilities: inferModelCapabilities(id) },
                                ...prev.models,
                              ],
                            }));
                          }
                          setNewModelIdInput("");
                          setShowAddModelBar(false);
                        }}
                      >
                        Add Model
                      </UiButton>
                      <IconButton
                        label="Cancel add model"
                        size="xs"
                        variant="ghost"
                        onClick={() => {
                          setNewModelIdInput("");
                          setShowAddModelBar(false);
                        }}
                      >
                        <IconDismiss size={13} />
                      </IconButton>
                    </div>
                  )}

                  <div className="jan-models-list">
                    {activeProvider.models.map((m) => {
                      const isDefault =
                        ai?.engine === activeProvider.id &&
                        (str("ai.byo_model") || activeProvider.defaultModel) === m.id;
                      const isWriting =
                        str("ai.writing_engine") === activeProvider.id &&
                        str("ai.writing_model") === m.id;
                      const isEditing = editingModelId === m.id;
                      const commitModelRename = () => {
                        const nextId = editingModelDraft.trim();
                        if (!nextId) return;
                        updateProvider(
                          activeProvider.id,
                          (prev) => ({
                            ...prev,
                            defaultModel:
                              prev.defaultModel === m.id
                                ? nextId
                                : prev.defaultModel,
                            models: prev.models.map((item) =>
                              item.id === m.id
                                ? {
                                    ...item,
                                    id: nextId,
                                    capabilities: normalizeModelCapabilities(
                                      nextId,
                                      item.capabilities,
                                    ),
                                  }
                                : item,
                            ),
                          }),
                          {
                            providerId: activeProvider.id,
                            oldModelId: m.id,
                            newModelId: nextId,
                          },
                        );
                        setEditingModelId(null);
                        setEditingModelDraft("");
                      };

                      return (
                        <div
                          key={m.id}
                          className="jan-model-row"
                          data-testid={`provider-model-${m.id}`}
                        >
                          <div className="jan-model-left">
                            {isEditing ? (
                              <input
                                type="text"
                                autoFocus
                                aria-label="Edit model ID"
                                className="jan-baseurl-input"
                                data-testid={`provider-model-edit-input-${m.id}`}
                                value={editingModelDraft}
                                onChange={(e) => setEditingModelDraft(e.target.value)}
                                onKeyDown={(e) => {
                                  if (e.key === "Enter" && editingModelDraft.trim()) {
                                    e.preventDefault();
                                    e.stopPropagation();
                                    commitModelRename();
                                  } else if (e.key === "Escape") {
                                    e.preventDefault();
                                    e.stopPropagation();
                                    setEditingModelId(null);
                                    setEditingModelDraft("");
                                  }
                                }}
                              />
                            ) : (
                              <>
                                <span className="jan-model-id">{m.id}</span>
                                <span className="jan-model-caps">
                                  {m.capabilities.includes("tools") && (
                                    <span
                                      className="jan-cap-icon"
                                      title="Tool calling & structured output"
                                    >
                                      <IconWrench size={13} />
                                    </span>
                                  )}
                                  {m.capabilities.includes("vision") && (
                                    <span
                                      className="jan-cap-icon"
                                      title="Vision & multimodal input"
                                    >
                                      <IconEye size={13} />
                                    </span>
                                  )}
                                </span>
                                {m.contextLength ? (
                                  <BadgePill
                                    variant="neutral"
                                    size="xs"
                                    data-testid={`model-ctx-${m.id}`}
                                  >
                                    {m.contextLength >= 1000
                                      ? `${Math.round(m.contextLength / 1000)}k ctx`
                                      : `${m.contextLength} ctx`}
                                  </BadgePill>
                                ) : null}
                                {m.capabilities.includes("reasoning") && (
                                  <BadgePill variant="ai" size="xs">
                                    Reasoning
                                  </BadgePill>
                                )}
                                {isDefault && (
                                  <BadgePill variant="brand" size="xs">
                                    Default
                                  </BadgePill>
                                )}
                                {isWriting && (
                                  <BadgePill variant="ai" size="xs">
                                    Writing
                                  </BadgePill>
                                )}
                              </>
                            )}
                          </div>

                          <div className="jan-model-actions">
                            {isEditing ? (
                              <>
                                <IconButton
                                  label={`Save ${m.id}`}
                                  size="xs"
                                  variant="primary"
                                  data-testid={`provider-model-save-${m.id}`}
                                  disabled={!editingModelDraft.trim()}
                                  onClick={commitModelRename}
                                >
                                  <IconCheck size={13} />
                                </IconButton>
                                <IconButton
                                  label={`Cancel editing ${m.id}`}
                                  size="xs"
                                  variant="ghost"
                                  data-testid={`provider-model-cancel-${m.id}`}
                                  onClick={() => {
                                    setEditingModelId(null);
                                    setEditingModelDraft("");
                                  }}
                                >
                                  <IconDismiss size={13} />
                                </IconButton>
                              </>
                            ) : (
                              <>
                                <button
                                  type="button"
                                  className={`jan-mini-pill-btn${isDefault ? " is-active" : ""}`}
                                  title="Set as Default AI Model"
                                  onClick={() => {
                                    set("ai.engine", activeProvider.id);
                                    set("ai.byo_model", m.id);
                                    enableAiMaster();
                                    updateProvider(activeProvider.id, (prev) => ({
                                      ...prev,
                                      enabled: true,
                                      defaultModel: m.id,
                                    }));
                                    setAi((prev) =>
                                      prev
                                        ? { ...prev, engine: activeProvider.id, enabled: true }
                                        : prev,
                                    );
                                  }}
                                >
                                  Default
                                </button>
                                <button
                                  type="button"
                                  className={`jan-mini-pill-btn${isWriting ? " is-active" : ""}`}
                                  title="Use specifically for Writing / Draft Reply"
                                  onClick={() => {
                                    set("ai.writing_engine", activeProvider.id);
                                    set("ai.writing_model", m.id);
                                    enableAiMaster();
                                    updateProvider(activeProvider.id, (prev) => ({
                                      ...prev,
                                      enabled: true,
                                    }));
                                  }}
                                >
                                  Writing
                                </button>
                                <IconButton
                                  label={`Edit ${m.id}`}
                                  size="xs"
                                  variant="ghost"
                                  data-testid={`provider-model-edit-${m.id}`}
                                  onClick={() => {
                                    setShowAddModelBar(false);
                                    setEditingModelId(m.id);
                                    setEditingModelDraft(m.id);
                                  }}
                                >
                                  <IconEdit size={13} />
                                </IconButton>
                                <IconButton
                                  label={`Delete ${m.id}`}
                                  size="xs"
                                  variant="ghost"
                                  data-testid={`provider-model-delete-${m.id}`}
                                  onClick={() =>
                                    updateProvider(
                                      activeProvider.id,
                                      (prev) => {
                                        const remaining = prev.models.filter(
                                          (item) => item.id !== m.id,
                                        );
                                        return {
                                          ...prev,
                                          defaultModel:
                                            prev.defaultModel === m.id
                                              ? remaining[0]?.id
                                              : prev.defaultModel,
                                          models: remaining,
                                        };
                                      },
                                      {
                                        providerId: activeProvider.id,
                                        oldModelId: m.id,
                                      },
                                    )
                                  }
                                >
                                  <IconTrash size={13} />
                                </IconButton>
                              </>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>

                {activeProvider.custom && (
                  <div className="jan-delete-provider-bar">
                    <UiButton
                      variant="danger"
                      size="xs"
                      icon={<IconTrash size={13} />}
                      data-testid="delete-custom-provider-btn"
                      onClick={() => {
                        const next = providers.filter((p) => p.id !== activeProvider.id);
                        saveProviders(next);
                        void ipc.aiSetKey(activeProvider.id, null);
                        setActiveProviderId(null);
                      }}
                    >
                      Delete Custom Provider
                    </UiButton>
                  </div>
                )}
              </DialogContent>
            </DialogBody>
          )}
        </DialogSurface>
      </Dialog>

      {/* Add Custom Provider Dialog (matching Jan's AddProviderDialog.tsx) */}
      <Dialog
        open={addProviderOpen}
        onOpenChange={(_, d) => !d.open && setAddProviderOpen(false)}
      >
        <DialogSurface
          className="jan-add-provider-surface"
          backdrop={{ className: "dialog-blur-backdrop" }}
          data-testid="add-provider-dialog"
        >
          <DialogBody>
            <DialogTitle>
              <div className="jan-modal-header">
                <span>Add Custom AI Provider</span>
                <IconButton
                  label="Close dialog"
                  size="xs"
                  onClick={() => setAddProviderOpen(false)}
                >
                  <IconDismiss size={15} />
                </IconButton>
              </div>
            </DialogTitle>
            <DialogContent className="jan-modal-body">
              <div className="jan-detail-block">
                <label className="jan-detail-label" htmlFor="custom-provider-name">
                  Provider Name
                </label>
                <input
                  id="custom-provider-name"
                  type="text"
                  autoFocus
                  className="jan-baseurl-input"
                  placeholder="e.g. Ollama, DeepSeek, Together AI, LM Studio, Azure"
                  value={customName}
                  data-testid="provider-name-input"
                  onChange={(e) => setCustomName(e.target.value)}
                />
              </div>

              <div className="jan-detail-block">
                <label className="jan-detail-label" htmlFor="custom-provider-format">
                  API Wire Format
                </label>
                <UiSelect
                  id="custom-provider-format"
                  testId="provider-format-select"
                  value={customFormat}
                  options={[
                    {
                      value: "openai",
                      label: "OpenAI-Compatible (/v1/chat/completions)",
                      badge: "Standard",
                    },
                    {
                      value: "anthropic",
                      label: "Anthropic Messages (/v1/messages)",
                      badge: "Claude",
                    },
                  ]}
                  onChange={(val) => setCustomFormat(val as "openai" | "anthropic")}
                />
              </div>

              <div className="jan-detail-block">
                <label className="jan-detail-label" htmlFor="custom-provider-url">
                  Base URL
                </label>
                <input
                  id="custom-provider-url"
                  type="text"
                  className="jan-baseurl-input"
                  placeholder={
                    customFormat === "anthropic"
                      ? "https://api.anthropic.com"
                      : "https://api.deepseek.com/v1 or http://127.0.0.1:11434/v1"
                  }
                  value={customBaseUrl}
                  data-testid="provider-base-url-input"
                  onChange={(e) => {
                    setCustomBaseUrl(e.target.value);
                    if (customError) setCustomError(null);
                  }}
                />
              </div>

              <div className="jan-detail-block">
                <div
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 10,
                  }}
                >
                  <div>
                    <div className="jan-detail-label">{S.aiAllowHttpLabel}</div>
                    <div className="hint" style={{ fontSize: 11.5 }}>
                      {S.aiAllowHttpDesc}
                    </div>
                  </div>
                  <Switch
                    checked={customAllowHttp}
                    aria-label={S.aiAllowHttpLabel}
                    data-testid="custom-allow-http"
                    onChange={(_, d) => {
                      if (d.checked) {
                        setHttpConfirmTarget("custom");
                      } else {
                        setCustomAllowHttp(false);
                      }
                    }}
                  />
                </div>
              </div>

              <div className="jan-detail-block">
                <label className="jan-detail-label" htmlFor="custom-provider-key">
                  API Key
                </label>
                <input
                  id="custom-provider-key"
                  type="password"
                  className="jan-baseurl-input"
                  placeholder="Insert API Key (optional for local 127.0.0.1 servers)"
                  value={customApiKey}
                  data-testid="provider-api-key-input"
                  onChange={(e) => setCustomApiKey(e.target.value)}
                />
              </div>

              <div className="jan-detail-block">
                <label className="jan-detail-label" htmlFor="custom-provider-model">
                  Default Model ID
                </label>
                <input
                  id="custom-provider-model"
                  type="text"
                  className="jan-baseurl-input"
                  placeholder="e.g. deepseek-chat, llama3.2, qwen2.5-coder"
                  value={customInitialModel}
                  data-testid="provider-initial-model-input"
                  onChange={(e) => setCustomInitialModel(e.target.value)}
                />
              </div>

              {customError && (
                <div className="dialog-error-banner" role="alert">
                  <Text size={200} className="error-text">
                    {customError}
                  </Text>
                </div>
              )}

              <div className="jan-dialog-footer">
                <UiButton
                  variant="ghost"
                  size="sm"
                  onClick={() => setAddProviderOpen(false)}
                >
                  {S.cancel}
                </UiButton>
                <UiButton
                  variant="primary"
                  size="sm"
                  data-testid="add-provider-submit"
                  disabled={!customName.trim() || !customBaseUrl.trim()}
                  onClick={() => void handleCreateCustomProvider()}
                >
                  Create Provider
                </UiButton>
              </div>
            </DialogContent>
          </DialogBody>
        </DialogSurface>
      </Dialog>

    <Dialog
      open={httpConfirmTarget !== null}
      onOpenChange={(_, d) => !d.open && setHttpConfirmTarget(null)}
    >
      <DialogSurface backdrop={{ className: "dialog-blur-backdrop" }}>
        <DialogBody data-testid="http-confirm-dialog">
          <DialogTitle>{S.aiHttpConfirmTitle}</DialogTitle>
          <DialogContent>
            <Text size={300}>{S.aiHttpConfirmBody}</Text>
          </DialogContent>
          <DialogActions>
            <UiButton variant="ghost" size="sm" onClick={() => setHttpConfirmTarget(null)}>
              {S.cancel}
            </UiButton>
            <UiButton
              variant="primary"
              size="sm"
              data-testid="confirm-allow-http"
              onClick={() => {
                if (httpConfirmTarget === "custom") {
                  setCustomAllowHttp(true);
                } else if (httpConfirmTarget && typeof httpConfirmTarget === "object") {
                  const targetId = httpConfirmTarget.providerId;
                  updateProvider(targetId, (prev) => ({
                    ...prev,
                    allowInsecureHttp: true,
                  }));
                }
                setHttpConfirmTarget(null);
              }}
            >
              Allow HTTP
            </UiButton>
          </DialogActions>
        </DialogBody>
      </DialogSurface>
    </Dialog>
    </>
  );
}
