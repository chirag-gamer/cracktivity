/**
 * Toolbar: filter tabs (Important/All, FR-11), add-account entry (FR-1),
 * and connection status banner (FR-5).
 */
import {
  IconErrorCircle,
  IconPanelLeft,
  IconSearch,
  IconSync,
  IconWarning,
} from "../shared/icons";
import { S } from "../shared/strings";
import { Avatar, BadgePill, IconButton } from "../shared/ui";
import type {
  AccountStatus,
  AccountSummary,
  ImportanceFilter,
  SearchRow,
  ThreadRow,
} from "../shared/types";
import { relativeTime, senderName } from "../shared/format";

export interface ToolbarProps {
  filter: ImportanceFilter;
  onFilter: (f: ImportanceFilter) => void;
  onSearch?: (results: SearchRow[] | null) => void;
  statuses: AccountStatus[];
  accounts?: AccountSummary[];
  scopedAccountId?: number | null;
  alsoServer?: boolean;
  title?: string;
  accountScopeLabel?: string;
  onClearAccountScope?: () => void;
  foldersCollapsed?: boolean;
  onToggleFolders?: () => void;
  showImportanceTabs?: boolean;
  threadCount?: number;
  unreadCount?: number;
  onSyncNow?: () => void;
  onRetryStatus?: () => void;
  onReauthAccount?: (accountId: number) => void;
  onEditAccount?: (account: AccountSummary) => void;
  onDisableAccount?: (accountId: number) => void;
  onRemoveAccount?: (accountId: number, email: string) => void;
}

export function Toolbar({
  filter,
  onFilter,
  onSearch,
  statuses,
  accounts = [],
  scopedAccountId = null,
  title = "Inbox",
  accountScopeLabel,
  onClearAccountScope,
  foldersCollapsed,
  onToggleFolders,
  showImportanceTabs = true,
  threadCount,
  unreadCount,
  onSyncNow,
  onRetryStatus,
  onReauthAccount,
  onEditAccount,
  onDisableAccount,
  onRemoveAccount,
}: ToolbarProps) {
  const enabledIds =
    accounts.length > 0
      ? new Set(accounts.filter((a) => a.enabled).map((a) => a.id))
      : null;

  const failingStatuses = statuses.filter((s) => {
    if (enabledIds && !enabledIds.has(s.account_id)) return false;
    if (scopedAccountId != null && s.account_id !== scopedAccountId) return false;
    return s.state === "offline" || s.state === "auth_failed";
  });

  const authTrouble = failingStatuses.some(
    (s) => s.state === "auth_failed" || s.kind === "auth",
  );
  const syncing = statuses.some((s) => {
    if (enabledIds && !enabledIds.has(s.account_id)) return false;
    if (scopedAccountId != null && s.account_id !== scopedAccountId) return false;
    return s.state === "syncing";
  });

  return (
    <div className="toolbar" data-testid="toolbar">
      <div className="toolbar-top-row">
        <div className="toolbar-title-group">
          {foldersCollapsed && onToggleFolders && (
            <IconButton
              label={`${S.expandFolders} ([)`}
              size="xs"
              variant="subtle"
              data-testid="folder-expand-btn"
              onClick={onToggleFolders}
            >
              <IconPanelLeft size={14} />
            </IconButton>
          )}
          <h2 className="toolbar-view-title">{title}</h2>
          {accountScopeLabel && (
            <span className="toolbar-scope-label" title={`Filtered to ${accountScopeLabel}`}>
              <span>{accountScopeLabel}</span>
              {onClearAccountScope && (
                <button
                  type="button"
                  className="toolbar-scope-reset"
                  onClick={onClearAccountScope}
                  title="Show across all accounts"
                  aria-label="Show across all accounts"
                >
                  All
                </button>
              )}
            </span>
          )}
          {unreadCount !== undefined && unreadCount > 0 ? (
            <BadgePill variant="brand" size="xs">
              {unreadCount} unread
            </BadgePill>
          ) : threadCount !== undefined && threadCount > 0 ? (
            <span className="toolbar-count-caption">{threadCount}</span>
          ) : null}
        </div>

        <div className="toolbar-actions">
          {onSyncNow && (
            <IconButton
              label="Sync mail now"
              size="xs"
              variant="subtle"
              onClick={onSyncNow}
              className={syncing ? "is-spinning" : ""}
            >
              <IconSync size={13} />
            </IconButton>
          )}
        </div>
      </div>

      {showImportanceTabs && (
        <div className="toolbar-row">
          <div className="tabs" role="tablist" aria-label="Importance filter">
            {(["important", "all"] as const).map((f) => (
              <button
                type="button"
                key={f}
                role="tab"
                aria-selected={filter === f}
                className={`tab${filter === f ? " active" : ""}`}
                onClick={() => {
                  onFilter(f);
                  onSearch?.(null);
                }}
                data-testid={`filter-${f}`}
              >
                <span>{f === "important" ? S.important : S.all}</span>
              </button>
            ))}
          </div>
        </div>
      )}

      {failingStatuses.length > 0 && (
        <div
          role="status"
          data-testid="offline-banner"
          className={`toolbar-banner ${authTrouble ? "toolbar-banner--error" : "toolbar-banner--warning"}`}
        >
          <div className="toolbar-banner__rows">
            {failingStatuses.map((s) => {
              const acc = accounts.find((a) => a.id === s.account_id);
              const label = acc?.email ?? (failingStatuses.length > 1 ? `Account #${s.account_id}` : null);
              const isAuth = s.state === "auth_failed" || s.kind === "auth";
              const isConfig = s.kind === "config";
              const msg = s.error?.trim();
              const summary = label
                ? `${label}: ${msg || (isAuth ? S.authBanner : S.offlineBanner)}`
                : isAuth
                  ? msg || S.authBanner
                  : msg || S.offlineBanner;
              return (
                <div key={s.account_id} className="toolbar-banner__row">
                  <span className="toolbar-banner__icon" aria-hidden="true">
                    {isAuth ? (
                      <IconErrorCircle size={14} />
                    ) : (
                      <IconWarning size={14} />
                    )}
                  </span>
                  <span className="toolbar-banner__text" title={msg || summary}>
                    {summary}
                  </span>
                  <div className="toolbar-banner__actions">
                    {isAuth && acc?.auth_type === "oauth" && onReauthAccount ? (
                      <button
                        type="button"
                        className="banner-action-btn"
                        data-testid={`banner-reauth-${s.account_id}`}
                        onClick={() => onReauthAccount(s.account_id)}
                      >
                        {S.oauthSignInAgain}
                      </button>
                    ) : !isConfig && (onRetryStatus ?? onSyncNow) ? (
                      <button
                        type="button"
                        className="banner-action-btn"
                        data-testid={`banner-retry-${s.account_id}`}
                        onClick={() => (onRetryStatus ?? onSyncNow)?.()}
                      >
                        {S.bannerRetry}
                      </button>
                    ) : null}
                    {acc && onEditAccount && (
                      <button
                        type="button"
                        className="banner-action-btn"
                        data-testid={`banner-edit-${s.account_id}`}
                        onClick={() => onEditAccount(acc)}
                      >
                        {S.bannerEdit}
                      </button>
                    )}
                    {onDisableAccount && (
                      <button
                        type="button"
                        className="banner-action-btn"
                        data-testid={`banner-disable-${s.account_id}`}
                        onClick={() => onDisableAccount(s.account_id)}
                      >
                        {S.bannerDisable}
                      </button>
                    )}
                    {onRemoveAccount && (
                      <button
                        type="button"
                        className="banner-action-btn"
                        data-testid={`banner-remove-${s.account_id}`}
                        onClick={() => onRemoveAccount(s.account_id, acc?.email ?? `#${s.account_id}`)}
                      >
                        {S.bannerRemove}
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}

/** Search results replace the thread list content (FR-9 local-only v1). */
export function SearchResults({
  results,
  onOpen,
}: {
  results: SearchRow[];
  onOpen: (t: ThreadRow) => void;
}) {
  return (
    <div
      className="pane-list"
      role="listbox"
      aria-label={S.search}
      data-testid="search-results"
    >
      {results.length === 0 && (
        <div className="pane-list empty">
          <div className="empty-state-inner">
            <div className="empty-icon-tile">
              <IconSearch size={18} />
            </div>
            <div className="empty-title">{S.noMatches}</div>
            <div className="empty-subtitle">
              Try searching by sender name, subject keyword, or phrase.
            </div>
          </div>
        </div>
      )}
      {results.map((r) => {
        const sName = senderName(r.from);
        return (
          <button
            type="button"
            key={r.message_id}
            className="row search-row"
            onClick={() =>
              onOpen({
                thrid: r.thrid ?? `__msg-${r.message_id}`,
                account_id: r.account_id,
                account_email: "",
                subject: r.subject,
                snippet: r.snippet,
                from: r.from,
                last_date: r.date,
                msg_count: 1,
                unread_count: r.unread ? 1 : 0,
                starred: false,
                importance: null,
                muted: false,
              })
            }
          >
            <Avatar name={sName} seed={r.from?.email ?? sName} size="sm" />
            <div className="row-content">
              <div className="row-main">
                <span className="row-sender strong">{sName}</span>
                <span className="row-time">{relativeTime(r.date)}</span>
              </div>
              <div className="row-subject">{r.subject}</div>
              <div className="row-snippet">
                {r.snippet}
                {!r.has_body && (
                  <span className="row-uncached"> · {S.uncached}</span>
                )}
              </div>
            </div>
          </button>
        );
      })}
    </div>
  );
}
