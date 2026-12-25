/** Left pane: unified inbox + accounts with Ctrl+slot hints (FR-4/FR-11). */
import {
  IconArchive,
  IconBroom,
  IconClock,
  IconCompose,
  IconDrafts,
  IconFolder,
  IconInbox,
  IconKeyboard,
  IconPanelLeft,
  IconSend,
  IconSpam,
  IconTag,
  IconTrash,
} from "../shared/icons";
import appLogo from "../assets/app-logo.png";
import { S } from "../shared/strings";
import { IconButton, Kbd } from "../shared/ui";
import type {
  AccountStatus,
  AccountSummary,
  CustomFolderNode,
  FolderCount,
  FolderRole,
  ViewScope,
} from "../shared/types";

export interface AccountPaneProps {
  accounts: AccountSummary[];
  statuses: AccountStatus[];
  scope: ViewScope;
  folderCounts?: FolderCount[];
  customFolders?: CustomFolderNode[];
  onToggleCollapse?: () => void;
  settingsOpen?: boolean;
  onScope: (s: ViewScope) => void;
  onOpenSettings?: () => void;
  onCompose?: () => void;
  onAddAccount?: () => void;
  onClearTempPreview?: () => void;
  onOpenPalette?: () => void;
  onOpenShortcuts?: () => void;
}

export function AccountPane({
  accounts,
  statuses,
  scope,
  folderCounts,
  customFolders,
  onToggleCollapse,
  onScope,
  onOpenSettings,
  onCompose,
  onClearTempPreview,
  onOpenShortcuts,
}: AccountPaneProps) {
  const totalUnread = accounts.reduce((n, a) => n + a.unread, 0);
  const hasAuthError = statuses.some((s) => s.state === "auth_failed");
  const hasOffline = statuses.some((s) => s.state === "offline");
  const isSyncing = statuses.some((s) => s.state === "syncing");
  const isConnecting = statuses.some((s) => s.state === "connecting");
  const isConnected =
    statuses.length > 0 &&
    !hasAuthError &&
    !hasOffline &&
    !isSyncing &&
    !isConnecting &&
    statuses.some((s) => s.state === "ok");

  const statusSummary = hasAuthError
    ? {
        dotClass: " is-error",
        sub: "Auth attention",
        label: "Account authentication needs attention",
      }
    : hasOffline
      ? {
          dotClass: " is-offline",
          sub: "Offline",
          label: "Working offline from local cache",
        }
      : isSyncing
        ? {
            dotClass: " is-syncing",
            sub: "Syncing…",
            label: "Syncing mail with server",
          }
        : isConnecting
          ? {
              dotClass: " is-syncing",
              sub: "Connecting…",
              label: "Connecting to mail server",
            }
          : isConnected
            ? {
                dotClass: " is-ok",
                sub: "Connected",
                label: "Local direct IMAP/SMTP connection active",
              }
            : {
                dotClass: " is-idle",
                sub: accounts.length === 0 ? "No accounts" : "Ready",
                label:
                  accounts.length === 0
                    ? "No mail accounts connected yet"
                    : "Waiting for connection status",
              };

  const handleCompose = () => {
    if (onCompose) {
      onCompose();
    } else {
      window.dispatchEvent(
        new KeyboardEvent("keydown", { key: "c", bubbles: true }),
      );
    }
  };

  const scopedAccountId =
    scope.kind === "account"
      ? scope.id
      : scope.kind === "custom_folder"
        ? scope.accountId
        : scope.kind === "followups"
          ? (scope.accountId ?? null)
          : null;

  const activeFolder: FolderRole | null =
    scope.kind === "unified" || scope.kind === "account"
      ? (scope.folder ?? "inbox")
      : null;

  const countByRole = new Map((folderCounts ?? []).map((c) => [c.role, c]));
  const scopedAccount =
    scopedAccountId !== null ? accounts.find((a) => a.id === scopedAccountId) : undefined;
  const scopeUnread = scopedAccount ? scopedAccount.unread : totalUnread;
  const isGmailAccount =
    scopedAccount?.provider === "gmail" ||
    Boolean(customFolders?.some((f) => f.is_gmail));

  const openSmartFolder = (folder: FolderRole) => {
    if (scopedAccountId !== null) {
      onScope({ kind: "account", id: scopedAccountId, folder });
    } else {
      onScope({ kind: "unified", folder });
    }
  };

  const handleFolderKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
    const target = e.target as HTMLElement | null;
    if (!target) return;
    const items = Array.from(
      e.currentTarget.querySelectorAll<HTMLButtonElement>("button.nav-item"),
    );
    const idx = items.indexOf(target as HTMLButtonElement);
    if (idx === -1) return;
    e.preventDefault();
    const nextIdx =
      e.key === "ArrowDown"
        ? (idx + 1) % items.length
        : e.key === "ArrowUp"
          ? (idx - 1 + items.length) % items.length
          : e.key === "Home"
            ? 0
            : items.length - 1;
    items[nextIdx]?.focus();
  };

  return (
    <nav
      className="pane-accounts"
      aria-label="Accounts"
      data-testid="account-pane"
    >
      <div className="sidebar-header">
        <div className="brand-badge">
          <div className="brand-icon-box" aria-hidden="true">
            <img src={appLogo} alt="" className="brand-icon-img" />
          </div>
          <div className="brand-text-col">
            <span className="brand-name">{S.appName}</span>
            <span className="brand-sub">{S.appTagline}</span>
          </div>
        </div>
      </div>

      <div className="compose-row">
        <button
          type="button"
          className="compose-button"
          onClick={handleCompose}
          title="Compose new email (C)"
          aria-label="Compose new email"
        >
          <span className="compose-button__left">
            <IconCompose size={15} />
            <span>New Message</span>
          </span>
          <Kbd size="xs" className="compose-kbd">
            C
          </Kbd>
        </button>
      </div>

      <div className="sidebar-scroll" onKeyDown={handleFolderKeyDown}>
        <div className="folder-pane-header">
          <div
            className="folder-pane-title"
            data-testid="folder-pane-title"
            title={scopedAccount?.email}
          >
            {scopedAccount ? scopedAccount.display_name || scopedAccount.email : S.folderPaneAll}
          </div>
          {onToggleCollapse && (
            <button
              type="button"
              className="folder-collapse-btn"
              data-testid="folder-collapse-btn"
              title={`${S.collapseFolders} ([)`}
              aria-label={S.collapseFolders}
              onClick={onToggleCollapse}
            >
              <IconPanelLeft size={14} />
            </button>
          )}
        </div>
        <div className="sidebar-section">
          {(
            [
              { folder: "inbox" as const, testId: "nav-inbox", label: S.folderInbox, Icon: IconInbox },
              { folder: "drafts" as const, testId: "nav-drafts", label: S.folderDrafts, Icon: IconDrafts },
              { folder: "sent" as const, testId: "nav-sent", label: S.folderSent, Icon: IconSend },
              { folder: "snoozed" as const, testId: "nav-snoozed", label: S.folderSnoozed, Icon: IconClock },
              { folder: "archive" as const, testId: "nav-archive", label: S.folderArchive, Icon: IconArchive },
              { folder: "junk" as const, testId: "nav-spam", label: S.folderSpam, Icon: IconSpam },
              { folder: "trash" as const, testId: "nav-trash", label: S.folderTrash, Icon: IconTrash },
            ] as const
          ).map(({ folder, testId, label, Icon }) => {
            const active = activeFolder === folder;
            const entry = countByRole.get(folder);
            const count =
              folder === "inbox"
                ? (entry?.unread ?? scopeUnread)
                : folder === "drafts" || folder === "archive" || folder === "snoozed"
                  ? (entry?.total ?? 0)
                  : folder === "junk" || folder === "trash" || folder === "sent"
                    ? (entry?.unread ?? 0)
                    : 0;
            return (
              <button
                type="button"
                key={folder}
                className={`nav-item${active ? " active" : ""}`}
                onClick={() => openSmartFolder(folder)}
                aria-current={active ? "page" : undefined}
                data-testid={testId}
                draggable
                onDragStart={(e) => {
                  e.dataTransfer.effectAllowed = "copy";
                  e.dataTransfer.setData(
                    "application/x-cracktivity-folder",
                    JSON.stringify({ accountId: scopedAccountId, folder, label }),
                  );
                  e.dataTransfer.setData("text/plain", label);
                }}
              >
                <span className="nav-icon">
                  <Icon size={15} filled={active} />
                </span>
                <span className="nav-label">{label}</span>
                {count > 0 && <span className="nav-count">{count}</span>}
              </button>
            );
          })}
        </div>

        {scopedAccountId !== null && customFolders && customFolders.length > 0 && (
          <div className="sidebar-section" data-testid="custom-folders-section">
            <div className="sidebar-section-header">
              <span className="sidebar-section-title">
                {isGmailAccount ? S.folderSectionLabels : S.folderSectionFolders}
              </span>
            </div>
            {customFolders.map((node) => {
              const active =
                scope.kind === "custom_folder" &&
                scope.accountId === node.account_id &&
                scope.folderId === node.id;
              const leaf = node.path[node.path.length - 1] ?? node.name;
              const depth = Math.max(0, node.path.length - 1);
              return (
                <button
                  type="button"
                  key={node.id}
                  className={`nav-item${active ? " active" : ""}`}
                  style={depth > 0 ? { paddingLeft: 10 + depth * 12 } : undefined}
                  onClick={() =>
                    onScope({
                      kind: "custom_folder",
                      accountId: node.account_id,
                      folderId: node.id,
                      name: node.name,
                      isGmail: node.is_gmail,
                    })
                  }
                  aria-current={active ? "page" : undefined}
                  data-testid={`nav-custom-${node.id}`}
                  title={node.name}
                  draggable
                  onDragStart={(e) => {
                    e.dataTransfer.effectAllowed = "copy";
                    e.dataTransfer.setData(
                      "application/x-cracktivity-folder",
                      JSON.stringify({
                        accountId: node.account_id,
                        customFolderId: node.id,
                        name: node.name,
                        isGmail: node.is_gmail,
                        label: leaf,
                      }),
                    );
                    e.dataTransfer.setData("text/plain", leaf);
                  }}
                >
                  <span className="nav-icon">
                    {isGmailAccount ? (
                      <IconTag size={14} filled={active} />
                    ) : (
                      <IconFolder size={14} filled={active} />
                    )}
                  </span>
                  <span className="nav-label">{leaf}</span>
                  {node.unread > 0 && <span className="nav-count">{node.unread}</span>}
                </button>
              );
            })}
          </div>
        )}

        <div className="sidebar-section">
          <div className="sidebar-section-header">
            <span className="sidebar-section-title">Smart Views</span>
          </div>
          <button
            type="button"
            className={`nav-item${scope.kind === "followups" ? " active" : ""}`}
            onClick={() =>
              onScope(
                scopedAccountId !== null
                  ? { kind: "followups", accountId: scopedAccountId }
                  : { kind: "followups" },
              )
            }
            aria-current={scope.kind === "followups" ? "page" : undefined}
            data-testid="nav-followups"
          >
            <span className="nav-icon">
              <IconClock size={15} filled={scope.kind === "followups"} />
            </span>
            <span className="nav-label">{S.followups}</span>
            {(countByRole.get("followups")?.total ?? 0) > 0 && (
              <span className="nav-count">{countByRole.get("followups")?.total}</span>
            )}
          </button>
          <button
            type="button"
            className={`nav-item${scope.kind === "cleanup" ? " active" : ""}`}
            onClick={() => onScope({ kind: "cleanup" })}
            aria-current={scope.kind === "cleanup" ? "page" : undefined}
            data-testid="nav-cleanup"
          >
            <span className="nav-icon">
              <IconBroom size={15} filled={scope.kind === "cleanup"} />
            </span>
            <span className="nav-label">{S.cleanup}</span>
          </button>
        </div>
      </div>

      <div className="nav-tools">
        {onClearTempPreview &&
          accounts.some((a) => a.email.endsWith("@temp.example")) && (
            <div className="temp-preview-pill" data-testid="temp-preview-pill">
              <span className="temp-preview-pill__label">Temporary emails</span>
              <button
                type="button"
                className="link-button temp-preview-pill__clear"
                data-testid="clear-temp-preview-btn"
                onClick={onClearTempPreview}
              >
                Clear
              </button>
            </div>
          )}
        <button
          type="button"
          className="rail-status-pill"
          data-testid="rail-status-pill"
          onClick={() => onOpenSettings?.()}
          title={statusSummary.label}
          aria-label={statusSummary.label}
        >
          <span className="rail-status-pill__left">
            <span
              className={`brand-status-dot${statusSummary.dotClass}`}
              aria-hidden="true"
            />
            <span className="rail-status-pill__label">{statusSummary.sub}</span>
          </span>
        </button>
        <div className="nav-footer-row">
          {onOpenShortcuts && (
            <IconButton
              label="Keyboard shortcuts (?)"
              size="sm"
              variant="ghost"
              onClick={onOpenShortcuts}
            >
              <IconKeyboard size={15} />
            </IconButton>
          )}
        </div>
      </div>
    </nav>
  );
}
