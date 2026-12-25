/**
 * Docked VS Code–style unified search bar + Quick Pick command & settings router.
 *
 * Single clean header input supporting contextual `#in:<scope>` pre-fill,
 * one-keystroke removable scope tokens, `#` filter autocomplete, and a
 * single-column grouped Quick Pick listbox (WAI-ARIA 1.2 combobox + listbox).
 */
import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  IconCommand,
  IconDismiss,
  IconHash,
  IconMail,
  IconOptions,
  IconPerson,
  IconSearch,
} from "../shared/icons";
import { ipc } from "../shared/ipc";
import { S } from "../shared/strings";
import type { AccountSummary, FolderRole, SearchRow } from "../shared/types";
import { Kbd } from "../shared/ui";
import {
  searchSettingsRegistry,
  type SettingRegistryEntry,
} from "./settingsRegistry";

export interface PaletteCommand {
  id: string;
  label: string;
  hint?: string;
  run: () => void;
}

export type SearchScopeFilter =
  | "all"
  | "email"
  | "inbox"
  | "sent"
  | "drafts"
  | "archive"
  | "trash"
  | "spam"
  | "settings"
  | "commands"
  | "accounts";

export interface SearchViewContext {
  inAllView: boolean;
  folder: FolderRole;
  accountId: number | null;
  accountEmail: string | null;
}

export interface ScopeTokenState {
  scope: SearchScopeFilter;
  accountId: number | null;
  accountEmail: string | null;
}

export interface ParsedUnifiedQuery {
  scope: SearchScopeFilter | null;
  from?: string;
  unreadOnly: boolean;
  importantOnly: boolean;
  text: string;
  hashPrefix: string | null;
}

export interface TopSearchBarHandle {
  focus: (mode?: "default" | "email" | "commands") => void;
}

interface FilterSuggestion {
  scope?: SearchScopeFilter;
  token: string;
  label: string;
  detail: string;
  kindHint: string;
}

const MAIL_SCOPES = new Set<SearchScopeFilter>([
  "email",
  "inbox",
  "sent",
  "drafts",
  "archive",
  "trash",
  "spam",
]);

const FILTER_SUGGESTIONS: readonly FilterSuggestion[] = [
  {
    scope: "all",
    token: "#in:all ",
    label: "#in:all",
    detail: "Search all mail folders, commands, and settings",
    kindHint: "Scope",
  },
  {
    scope: "email",
    token: "#in:email ",
    label: "#in:email",
    detail: "Search messages (excludes Spam & Trash)",
    kindHint: "Scope",
  },
  {
    scope: "inbox",
    token: "#in:inbox ",
    label: "#in:inbox",
    detail: "Search Inbox messages only",
    kindHint: "Scope",
  },
  {
    scope: "sent",
    token: "#in:sent ",
    label: "#in:sent",
    detail: "Search Sent messages",
    kindHint: "Scope",
  },
  {
    scope: "drafts",
    token: "#in:drafts ",
    label: "#in:drafts",
    detail: "Search Drafts",
    kindHint: "Scope",
  },
  {
    scope: "archive",
    token: "#in:archive ",
    label: "#in:archive",
    detail: "Search Archived messages",
    kindHint: "Scope",
  },
  {
    scope: "trash",
    token: "#in:trash ",
    label: "#in:trash",
    detail: "Search Trash",
    kindHint: "Scope",
  },
  {
    scope: "spam",
    token: "#in:spam ",
    label: "#in:spam",
    detail: "Search Spam / Junk",
    kindHint: "Scope",
  },
  {
    scope: "settings",
    token: "#in:settings ",
    label: "#in:settings",
    detail: "Jump directly to a setting",
    kindHint: "Scope",
  },
  {
    scope: "commands",
    token: "#in:commands ",
    label: "#in:commands",
    detail: "Run app actions & views",
    kindHint: "Scope",
  },
  {
    scope: "accounts",
    token: "#in:accounts ",
    label: "#in:accounts",
    detail: "Switch mailbox account",
    kindHint: "Scope",
  },
  {
    token: "#from:",
    label: "#from:<email>",
    detail: "Filter by sender address or name",
    kindHint: "Filter",
  },
  {
    token: "#unread ",
    label: "#unread",
    detail: "Only unread messages",
    kindHint: "Filter",
  },
  {
    token: "#important ",
    label: "#important",
    detail: "Only important messages",
    kindHint: "Filter",
  },
];

const SCOPE_ALIAS_MAP: Record<string, SearchScopeFilter> = {
  all: "all",
  email: "email",
  mail: "email",
  emails: "email",
  inbox: "inbox",
  sent: "sent",
  draft: "drafts",
  drafts: "drafts",
  archive: "archive",
  archieve: "archive",
  archived: "archive",
  trash: "trash",
  deleted: "trash",
  bin: "trash",
  spam: "spam",
  junk: "spam",
  settings: "settings",
  setting: "settings",
  commands: "commands",
  command: "commands",
  accounts: "accounts",
  account: "accounts",
};

export function parseScopeToken(rawToken: string): SearchScopeFilter | null {
  const m = /^#in:([a-z]+)$/i.exec(rawToken.trim());
  if (!m) return null;
  return SCOPE_ALIAS_MAP[m[1]!.toLowerCase()] ?? null;
}

export function deriveInitialScopeToken(
  ctx?: SearchViewContext,
): ScopeTokenState {
  if (!ctx || ctx.inAllView) {
    return { scope: "all", accountId: null, accountEmail: null };
  }
  const hasAccount = ctx.accountId !== null && Boolean(ctx.accountEmail);
  if (ctx.folder === "inbox") {
    if (hasAccount) {
      return {
        scope: "email",
        accountId: ctx.accountId,
        accountEmail: ctx.accountEmail,
      };
    }
    return { scope: "all", accountId: null, accountEmail: null };
  }
  const normalizedScope: SearchScopeFilter =
    ctx.folder === "junk"
      ? "spam"
      : ctx.folder === "snoozed"
        ? "all"
        : ctx.folder;
  return {
    scope: normalizedScope,
    accountId: hasAccount ? ctx.accountId : null,
    accountEmail: hasAccount ? ctx.accountEmail : null,
  };
}

export function formatScopeToken(token: ScopeTokenState): string {
  const base = `#in:${token.scope}`;
  if (token.accountEmail && MAIL_SCOPES.has(token.scope)) {
    return `${base} ${token.accountEmail}`;
  }
  return base;
}

function folderTagLabel(role?: string | null): string | null {
  if (!role || role === "inbox") return null;
  if (role === "junk" || role === "spam") return "Spam";
  if (role === "sent") return "Sent";
  if (role === "drafts") return "Drafts";
  if (role === "archive") return "Archive";
  if (role === "trash") return "Trash";
  return null;
}

export function parseUnifiedSearch(raw: string): ParsedUnifiedQuery {
  let scope: SearchScopeFilter | null = null;
  let from: string | undefined;
  let unreadOnly = false;
  let importantOnly = false;
  let hashPrefix: string | null = null;

  const trimmedRight = raw.replace(/\s+$/, "");
  const hasTrailingSpace = raw.length > trimmedRight.length;

  const parts = raw.split(/\s+/).filter(Boolean);
  const textTokens: string[] = [];

  for (let i = 0; i < parts.length; i++) {
    const tok = parts[i]!;
    const lower = tok.toLowerCase();
    const isLastWithoutSpace = i === parts.length - 1 && !hasTrailingSpace;

    const parsedScope = parseScopeToken(lower);
    if (parsedScope) {
      scope = parsedScope;
      continue;
    }
    if (lower.startsWith("#from:") && tok.length > "#from:".length) {
      from = tok.slice("#from:".length);
      continue;
    }
    if (lower === "#unread") {
      unreadOnly = true;
      continue;
    }
    if (lower === "#important") {
      importantOnly = true;
      continue;
    }
    if (isLastWithoutSpace && tok.startsWith("#")) {
      hashPrefix = lower;
      continue;
    }
    textTokens.push(tok);
  }

  return {
    scope,
    from,
    unreadOnly,
    importantOnly,
    text: textTokens.join(" ").trim(),
    hashPrefix,
  };
}

type FlatItem =
  | { kind: "filter"; suggestion: FilterSuggestion }
  | { kind: "command"; command: PaletteCommand }
  | { kind: "setting"; entry: SettingRegistryEntry }
  | { kind: "account"; account: AccountSummary }
  | { kind: "email"; row: SearchRow };

export interface TopSearchBarProps {
  commands: PaletteCommand[];
  accounts: AccountSummary[];
  alsoServer: boolean;
  searchContext?: SearchViewContext;
  onPickEmail: (hit: SearchRow) => void;
  onRouteSetting: (entry: SettingRegistryEntry) => void;
  onSelectAccount: (accountId: number) => void;
}

export const TopSearchBar = forwardRef<TopSearchBarHandle, TopSearchBarProps>(
  function TopSearchBar(
    {
      commands,
      accounts,
      alsoServer,
      searchContext,
      onPickEmail,
      onRouteSetting,
      onSelectAccount,
    },
    ref,
  ) {
    const [raw, setRaw] = useState("");
    const [scopeToken, setScopeToken] = useState<ScopeTokenState | null>(null);
    const [open, setOpen] = useState(false);
    const [modeBias, setModeBias] = useState<"default" | "email" | "commands">(
      "default",
    );
    const [cursor, setCursor] = useState(0);
    const [emailHits, setEmailHits] = useState<SearchRow[]>([]);
    const [searchingMail, setSearchingMail] = useState(false);

    const wrapRef = useRef<HTMLDivElement | null>(null);
    const inputRef = useRef<HTMLInputElement | null>(null);
    const itemRefs = useRef<Array<HTMLButtonElement | null>>([]);
    const timerRef = useRef<number | null>(null);
    const reqIdRef = useRef(0);
    const userClearedScopeRef = useRef(false);

    const parsed = useMemo(() => parseUnifiedSearch(raw), [raw]);

    const effectiveScope: SearchScopeFilter | null =
      parsed.scope ?? scopeToken?.scope ?? null;

    const effectiveAccountId: number | null =
      parsed.scope && !MAIL_SCOPES.has(parsed.scope)
        ? null
        : effectiveScope && MAIL_SCOPES.has(effectiveScope)
          ? scopeToken?.accountId ?? null
          : null;

    const effectiveFolderRole: string | null =
      effectiveScope && MAIL_SCOPES.has(effectiveScope) ? effectiveScope : null;

    const openWithContext = useCallback(
      (mode: "default" | "email" | "commands" = "default", selectInput = false) => {
        const wasOpen = open;
        setModeBias(mode);
        setOpen(true);
        setCursor(0);
        if (!wasOpen) {
          userClearedScopeRef.current = false;
        }
        if (mode === "commands") {
          setScopeToken({ scope: "commands", accountId: null, accountEmail: null });
        } else if (
          (!wasOpen || (!scopeToken && !userClearedScopeRef.current)) &&
          !raw.trim()
        ) {
          setScopeToken(deriveInitialScopeToken(searchContext));
        }
        const elNow = inputRef.current;
        if (elNow) {
          elNow.focus();
          if (selectInput) {
            elNow.select();
          } else {
            const len = elNow.value.length;
            elNow.setSelectionRange?.(len, len);
          }
        }
        requestAnimationFrame(() => {
          const el = inputRef.current;
          if (!el) return;
          if (selectInput) {
            el.select();
          } else {
            const len = el.value.length;
            el.setSelectionRange?.(len, len);
          }
        });
      },
      [open, raw, scopeToken, searchContext],
    );

    useImperativeHandle(
      ref,
      () => ({
        focus(mode = "default") {
          openWithContext(mode, true);
        },
      }),
      [openWithContext],
    );

    const closeDropdown = useCallback(() => {
      setOpen(false);
      if (!raw.trim()) {
        setScopeToken(null);
        userClearedScopeRef.current = false;
      }
    }, [raw]);

    // Close dropdown cleanly when clicking outside the search box.
    useEffect(() => {
      if (!open) return;
      const onPointerDown = (e: PointerEvent) => {
        if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
          closeDropdown();
        }
      };
      document.addEventListener("pointerdown", onPointerDown);
      return () => document.removeEventListener("pointerdown", onPointerDown);
    }, [open, closeDropdown]);

    const hasMailFilterFlags =
      Boolean(parsed.from) || parsed.unreadOnly || parsed.importantOnly;

    const canSearchMailScope =
      effectiveScope === null ||
      effectiveScope === "all" ||
      MAIL_SCOPES.has(effectiveScope);

    const shouldSearchMail =
      open &&
      canSearchMailScope &&
      (parsed.text.length > 0 || hasMailFilterFlags);

    useEffect(() => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }

      if (!shouldSearchMail) {
        reqIdRef.current += 1;
        setEmailHits([]);
        setSearchingMail(false);
        return;
      }

      const id = ++reqIdRef.current;
      setSearchingMail(true);
      timerRef.current = window.setTimeout(() => {
        const needsFiltersObj =
          hasMailFilterFlags ||
          effectiveAccountId !== null ||
          (effectiveFolderRole !== null && effectiveFolderRole !== "all");

        const call = needsFiltersObj
          ? ipc.searchMessages(parsed.text, alsoServer, {
              from: parsed.from,
              unreadOnly: parsed.unreadOnly,
              importantOnly: parsed.importantOnly,
              accountId: effectiveAccountId,
              folderRole: effectiveFolderRole,
            })
          : ipc.searchMessages(parsed.text, alsoServer);

        call
          .then((rows) => {
            if (reqIdRef.current === id) {
              setEmailHits(rows.slice(0, 12));
              setSearchingMail(false);
            }
          })
          .catch(() => {
            if (reqIdRef.current === id) {
              setEmailHits([]);
              setSearchingMail(false);
            }
          });
      }, 40);

      return () => {
        if (timerRef.current !== null) {
          window.clearTimeout(timerRef.current);
          timerRef.current = null;
        }
      };
    }, [
      shouldSearchMail,
      parsed.text,
      parsed.from,
      parsed.unreadOnly,
      parsed.importantOnly,
      effectiveAccountId,
      effectiveFolderRole,
      alsoServer,
      hasMailFilterFlags,
    ]);

    const filterHints = useMemo(() => {
      if (!parsed.hashPrefix) return [];
      return FILTER_SUGGESTIONS.filter((s) =>
        s.label.toLowerCase().startsWith(parsed.hashPrefix!),
      );
    }, [parsed.hashPrefix]);

    const allowNonMail =
      effectiveScope === null ||
      effectiveScope === "all" ||
      effectiveScope === "commands" ||
      effectiveScope === "settings" ||
      effectiveScope === "accounts";

    const matchedCommands = useMemo(() => {
      if (!allowNonMail) return [];
      if (effectiveScope && effectiveScope !== "all" && effectiveScope !== "commands") {
        return [];
      }
      if (hasMailFilterFlags) return [];
      const q = parsed.text.toLowerCase();
      if (!q) {
        return effectiveScope === "commands" || modeBias === "commands" || open
          ? commands
          : [];
      }
      return commands.filter((c) => c.label.toLowerCase().includes(q));
    }, [commands, allowNonMail, effectiveScope, parsed.text, hasMailFilterFlags, modeBias, open]);

    const matchedSettings = useMemo(() => {
      if (!allowNonMail) return [];
      if (effectiveScope && effectiveScope !== "all" && effectiveScope !== "settings") {
        return [];
      }
      if (hasMailFilterFlags) return [];
      if (!parsed.text && effectiveScope !== "settings") {
        return modeBias === "commands" ? [] : searchSettingsRegistry("").slice(0, 5);
      }
      const hits = searchSettingsRegistry(parsed.text);
      return effectiveScope === "settings" ? hits : hits.slice(0, 6);
    }, [allowNonMail, effectiveScope, parsed.text, hasMailFilterFlags, modeBias]);

    const matchedAccounts = useMemo(() => {
      if (!allowNonMail) return [];
      if (effectiveScope && effectiveScope !== "all" && effectiveScope !== "accounts") {
        return [];
      }
      if (hasMailFilterFlags) return [];
      const q = parsed.text.toLowerCase();
      if (!q && effectiveScope !== "accounts") return [];
      return accounts.filter((a) => {
        if (!q) return true;
        const name = (a.display_name ?? "").toLowerCase();
        return name.includes(q) || a.email.toLowerCase().includes(q);
      });
    }, [accounts, allowNonMail, effectiveScope, parsed.text, hasMailFilterFlags]);

    const mailFirst =
      modeBias === "email" ||
      (effectiveScope !== null && MAIL_SCOPES.has(effectiveScope)) ||
      (effectiveScope === "all" && (parsed.text.length > 0 || hasMailFilterFlags));

    const flatItems: FlatItem[] = useMemo(() => {
      const items: FlatItem[] = [];
      for (const suggestion of filterHints) {
        items.push({ kind: "filter", suggestion });
      }
      if (mailFirst) {
        for (const row of emailHits) items.push({ kind: "email", row });
        for (const command of matchedCommands) items.push({ kind: "command", command });
        for (const entry of matchedSettings) items.push({ kind: "setting", entry });
        for (const account of matchedAccounts) items.push({ kind: "account", account });
      } else {
        for (const command of matchedCommands) items.push({ kind: "command", command });
        for (const entry of matchedSettings) items.push({ kind: "setting", entry });
        for (const account of matchedAccounts) items.push({ kind: "account", account });
        for (const row of emailHits) items.push({ kind: "email", row });
      }
      return items;
    }, [
      filterHints,
      mailFirst,
      emailHits,
      matchedCommands,
      matchedSettings,
      matchedAccounts,
    ]);

    useEffect(() => {
      setCursor(0);
    }, [raw, scopeToken, flatItems.length]);

    useEffect(() => {
      if (!open) return;
      const el = itemRefs.current[cursor];
      el?.scrollIntoView?.({ block: "nearest" });
    }, [cursor, open]);

    const applyFilterSuggestion = useCallback(
      (suggestion: FilterSuggestion) => {
        if (suggestion.scope) {
          const nextScope = suggestion.scope;
          const keepAccount =
            MAIL_SCOPES.has(nextScope) && scopeToken?.accountId
              ? {
                  accountId: scopeToken.accountId,
                  accountEmail: scopeToken.accountEmail,
                }
              : searchContext &&
                  searchContext.accountId !== null &&
                  !searchContext.inAllView &&
                  MAIL_SCOPES.has(nextScope)
                ? {
                    accountId: searchContext.accountId,
                    accountEmail: searchContext.accountEmail,
                  }
                : { accountId: null, accountEmail: null };
          setScopeToken({ scope: nextScope, ...keepAccount });
          userClearedScopeRef.current = false;
          setRaw((prev) =>
            prev.replace(/#in:\S+/gi, "").replace(/#[^\s]*$/, "").trimStart(),
          );
        } else {
          setRaw((prev) => {
            const stripped = prev.replace(/#[^\s]*$/, "").trimEnd();
            return stripped ? `${stripped} ${suggestion.token}` : suggestion.token;
          });
        }
        setOpen(true);
        requestAnimationFrame(() => {
          const el = inputRef.current;
          if (!el) return;
          el.focus();
          const len = el.value.length;
          el.setSelectionRange(len, len);
        });
      },
      [scopeToken, searchContext],
    );

    const runItem = useCallback(
      (item: FlatItem) => {
        if (item.kind === "filter") {
          applyFilterSuggestion(item.suggestion);
          return;
        }
        closeDropdown();
        if (item.kind === "command") {
          item.command.run();
        } else if (item.kind === "setting") {
          onRouteSetting(item.entry);
        } else if (item.kind === "account") {
          onSelectAccount(item.account.id);
        } else if (item.kind === "email") {
          onPickEmail(item.row);
        }
        inputRef.current?.blur();
      },
      [
        applyFilterSuggestion,
        closeDropdown,
        onPickEmail,
        onRouteSetting,
        onSelectAccount,
      ],
    );

    const handleInputChange = useCallback(
      (e: React.ChangeEvent<HTMLInputElement>) => {
        const nextVal = e.target.value;
        // Promote an interactively completed `#in:<scope> ` token into a single
        // removable token when the user finishes typing its trailing space.
        const interactiveScopeMatch = /^(\s*)(#in:[a-z]+)\s+(.*)$/i.exec(nextVal);
        if (interactiveScopeMatch && raw.trim() === interactiveScopeMatch[2]) {
          const promoted = parseScopeToken(interactiveScopeMatch[2]!);
          if (promoted) {
            const keepAccount =
              MAIL_SCOPES.has(promoted) && scopeToken?.accountId
                ? {
                    accountId: scopeToken.accountId,
                    accountEmail: scopeToken.accountEmail,
                  }
                : { accountId: null, accountEmail: null };
            setScopeToken({ scope: promoted, ...keepAccount });
            setRaw(interactiveScopeMatch[3] ?? "");
            setOpen(true);
            return;
          }
        }
        setRaw(nextVal);
        setOpen(true);
      },
      [raw, scopeToken],
    );

    const onKeyDown = useCallback(
      (e: React.KeyboardEvent<HTMLInputElement>) => {
        if (e.key === "Backspace" && scopeToken) {
          const el = inputRef.current;
          const atStart =
            el !== null
              ? el.selectionStart === 0 && el.selectionEnd === 0
              : raw.length === 0;
          if (atStart) {
            e.preventDefault();
            setScopeToken(null);
            userClearedScopeRef.current = true;
            return;
          }
        }
        if (e.key === "Escape") {
          e.preventDefault();
          closeDropdown();
          inputRef.current?.blur();
          return;
        }
        if (e.key === "ArrowDown") {
          e.preventDefault();
          setOpen(true);
          if (flatItems.length > 0) {
            setCursor((c) => (c + 1) % flatItems.length);
          }
          return;
        }
        if (e.key === "ArrowUp") {
          e.preventDefault();
          setOpen(true);
          if (flatItems.length > 0) {
            setCursor((c) => (c - 1 + flatItems.length) % flatItems.length);
          }
          return;
        }
        if (e.key === "Enter" && open && flatItems.length > 0) {
          e.preventDefault();
          const item = flatItems[Math.min(cursor, flatItems.length - 1)];
          if (item) runItem(item);
        }
      },
      [closeDropdown, cursor, flatItems, open, raw.length, runItem, scopeToken],
    );

    itemRefs.current = [];
    let renderIdx = 0;

    const renderEmailGroup = () => {
      const scopeIsMailOnly =
        effectiveScope !== null && MAIL_SCOPES.has(effectiveScope);
      if (!shouldSearchMail && !scopeIsMailOnly) return null;
      const scopeHint = effectiveAccountId
        ? `${effectiveScope} (${scopeToken?.accountEmail})`
        : effectiveScope ?? "mail";

      return (
        <div key="group-email" className="palette-group">
          <div className="palette-group-header">
            Emails{searchingMail ? " (searching…)" : ""}
          </div>
          {emailHits.length > 0 ? (
            <div className="palette-list" data-testid="search-results">
              {emailHits.map((r) => {
                const idx = renderIdx++;
                const active = idx === cursor;
                const folderHint =
                  effectiveScope === "all" || !effectiveFolderRole
                    ? folderTagLabel(r.folder_role)
                    : null;
                const rightHint = [folderHint, r.unread ? "Unread" : null]
                  .filter(Boolean)
                  .join(" · ");
                return (
                  <button
                    type="button"
                    ref={(el) => {
                      itemRefs.current[idx] = el;
                    }}
                    id={`unified-opt-${idx}`}
                    role="option"
                    aria-selected={active}
                    key={`email-${r.message_id}`}
                    className={`palette-item row${active ? " active" : ""}`}
                    onMouseEnter={() => setCursor(idx)}
                    onClick={() => runItem({ kind: "email", row: r })}
                  >
                    <span className="palette-item-lead">
                      <span className="palette-item-icon" aria-hidden="true">
                        <IconMail size={15} />
                      </span>
                      <span className="palette-mail-copy">
                        <span className="palette-mail-subj">
                          {r.subject || "(no subject)"}
                        </span>
                        <span className="palette-mail-meta">
                          {r.from?.name || r.from?.email || ""} · {r.snippet}
                        </span>
                      </span>
                    </span>
                    {rightHint && (
                      <span className="palette-row-hint">{rightHint}</span>
                    )}
                  </button>
                );
              })}
            </div>
          ) : (
            !searchingMail && (
              <div className="palette-empty-state">
                {parsed.text || hasMailFilterFlags
                  ? S.noMatches
                  : `Type to search in ${scopeHint}, or press # for filters`}
              </div>
            )
          )}
        </div>
      );
    };

    const renderCommandsGroup = () => {
      if (matchedCommands.length === 0) return null;
      return (
        <div key="group-commands" className="palette-group">
          <div className="palette-group-header">{S.commands}</div>
          <div className="palette-list">
            {matchedCommands.map((c) => {
              const idx = renderIdx++;
              const active = idx === cursor;
              return (
                <button
                  type="button"
                  ref={(el) => {
                    itemRefs.current[idx] = el;
                  }}
                  id={`unified-opt-${idx}`}
                  role="option"
                  aria-selected={active}
                  key={`cmd-${c.id}`}
                  className={`palette-item${active ? " active" : ""}`}
                  onMouseEnter={() => setCursor(idx)}
                  onClick={() => runItem({ kind: "command", command: c })}
                >
                  <span className="palette-item-lead">
                    <span className="palette-item-icon" aria-hidden="true">
                      <IconCommand size={15} />
                    </span>
                    <span className="palette-mail-copy">
                      <span className="palette-mail-subj">{c.label}</span>
                    </span>
                  </span>
                  {c.hint && <span className="palette-row-hint">{c.hint}</span>}
                </button>
              );
            })}
          </div>
        </div>
      );
    };

    const renderSettingsGroup = () => {
      if (matchedSettings.length === 0) return null;
      return (
        <div key="group-settings" className="palette-group">
          <div className="palette-group-header">{S.settings}</div>
          <div className="palette-list">
            {matchedSettings.map((entry) => {
              const idx = renderIdx++;
              const active = idx === cursor;
              return (
                <button
                  type="button"
                  ref={(el) => {
                    itemRefs.current[idx] = el;
                  }}
                  id={`unified-opt-${idx}`}
                  role="option"
                  aria-selected={active}
                  key={`setting-${entry.id}`}
                  className={`palette-item${active ? " active" : ""}`}
                  onMouseEnter={() => setCursor(idx)}
                  onClick={() => runItem({ kind: "setting", entry })}
                >
                  <span className="palette-item-lead">
                    <span className="palette-item-icon" aria-hidden="true">
                      <IconOptions size={15} />
                    </span>
                    <span className="palette-mail-copy">
                      <span className="palette-mail-subj">{entry.label}</span>
                      <span className="palette-mail-meta">
                        {entry.description}
                      </span>
                    </span>
                  </span>
                  <span className="palette-row-hint">{entry.sectionLabel}</span>
                </button>
              );
            })}
          </div>
        </div>
      );
    };

    const renderAccountsGroup = () => {
      if (matchedAccounts.length === 0) return null;
      return (
        <div key="group-accounts" className="palette-group">
          <div className="palette-group-header">{S.settingsAccounts}</div>
          <div className="palette-list">
            {matchedAccounts.map((a) => {
              const idx = renderIdx++;
              const active = idx === cursor;
              return (
                <button
                  type="button"
                  ref={(el) => {
                    itemRefs.current[idx] = el;
                  }}
                  id={`unified-opt-${idx}`}
                  role="option"
                  aria-selected={active}
                  key={`acc-${a.id}`}
                  className={`palette-item${active ? " active" : ""}`}
                  onMouseEnter={() => setCursor(idx)}
                  onClick={() => runItem({ kind: "account", account: a })}
                >
                  <span className="palette-item-lead">
                    <span className="palette-item-icon" aria-hidden="true">
                      <IconPerson size={15} />
                    </span>
                    <span className="palette-mail-copy">
                      <span className="palette-mail-subj">
                        {a.display_name || a.email}
                      </span>
                      <span className="palette-mail-meta">{a.email}</span>
                    </span>
                  </span>
                  <span className="palette-row-hint">{a.provider}</span>
                </button>
              );
            })}
          </div>
        </div>
      );
    };

    const hasTokenOrQuery = Boolean(scopeToken || raw);
    const activeOptionId =
      open && flatItems.length > 0
        ? `unified-opt-${Math.min(cursor, flatItems.length - 1)}`
        : undefined;

    return (
      <header className="top-search-bar" role="search" aria-label="Unified search">
        <div
          className={`top-search-box${open ? " is-open" : ""}`}
          ref={wrapRef}
        >
          <span className="top-search-icon" aria-hidden="true">
            <IconSearch size={15} />
          </span>

          {scopeToken && (
            <span
              className="top-search-token"
              data-testid="search-scope-token"
              title="Backspace at start or click × to remove scope"
            >
              <span className="top-search-token__text">
                {formatScopeToken(scopeToken)}
              </span>
              <button
                type="button"
                className="top-search-token__remove"
                aria-label={`Remove ${formatScopeToken(scopeToken)} scope`}
                onClick={() => {
                  setScopeToken(null);
                  userClearedScopeRef.current = true;
                  inputRef.current?.focus();
                }}
              >
                <IconDismiss size={11} />
              </button>
            </span>
          )}

          <input
            ref={inputRef}
            id="unified-search"
            type="search"
            role="combobox"
            aria-autocomplete="list"
            aria-expanded={open}
            aria-controls={open ? "unified-search-listbox" : undefined}
            aria-activedescendant={activeOptionId}
            data-testid="palette-input"
            aria-label={S.searchUnifiedPlaceholder}
            placeholder={
              scopeToken ? "Type to filter or press #…" : S.searchUnifiedPlaceholder
            }
            value={raw}
            onFocus={() => openWithContext("default", false)}
            onChange={handleInputChange}
            onKeyDown={onKeyDown}
          />

          {hasTokenOrQuery ? (
            <button
              type="button"
              className="search-clear"
              aria-label="Clear search"
              onClick={() => {
                setRaw("");
                setScopeToken(null);
                userClearedScopeRef.current = true;
                setEmailHits([]);
                inputRef.current?.focus();
              }}
            >
              <IconDismiss size={13} />
            </button>
          ) : (
            <Kbd size="xs">Ctrl+K</Kbd>
          )}

          {open && (
            <div
              id="unified-search-listbox"
              className="top-search-dropdown"
              role="listbox"
              aria-label="Unified search results"
            >
              {filterHints.length > 0 && (
                <div className="palette-group">
                  <div className="palette-group-header">Filters & Scopes</div>
                  <div className="palette-list">
                    {filterHints.map((s) => {
                      const idx = renderIdx++;
                      const active = idx === cursor;
                      return (
                        <button
                          type="button"
                          ref={(el) => {
                            itemRefs.current[idx] = el;
                          }}
                          id={`unified-opt-${idx}`}
                          role="option"
                          aria-selected={active}
                          key={s.label}
                          className={`palette-item${active ? " active" : ""}`}
                          onMouseEnter={() => setCursor(idx)}
                          onClick={() =>
                            runItem({ kind: "filter", suggestion: s })
                          }
                        >
                          <span className="palette-item-lead">
                            <span
                              className="palette-item-icon"
                              aria-hidden="true"
                            >
                              <IconHash size={15} />
                            </span>
                            <span className="palette-mail-copy">
                              <span className="palette-mail-subj">
                                {s.label}
                              </span>
                              <span className="palette-mail-meta">
                                {s.detail}
                              </span>
                            </span>
                          </span>
                          <span className="palette-row-hint">{s.kindHint}</span>
                        </button>
                      );
                    })}
                  </div>
                </div>
              )}

              {mailFirst
                ? [
                    renderEmailGroup(),
                    renderCommandsGroup(),
                    renderSettingsGroup(),
                    renderAccountsGroup(),
                  ]
                : [
                    renderCommandsGroup(),
                    renderSettingsGroup(),
                    renderAccountsGroup(),
                    renderEmailGroup(),
                  ]}

              {flatItems.length === 0 && !searchingMail && !shouldSearchMail && (
                <div className="palette-empty-state">{S.noMatches}</div>
              )}

              <div className="palette-footer-bar">
                <span>↑↓ navigate</span>
                <span>Enter open</span>
                <span># filters</span>
                <span>Esc close</span>
              </div>
            </div>
          )}
        </div>
      </header>
    );
  },
);
