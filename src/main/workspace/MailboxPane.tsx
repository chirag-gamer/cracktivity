import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Text } from "@fluentui/react-components";
import { relativeTime } from "../../shared/format";
import { IconArrowLeft } from "../../shared/icons";
import { S } from "../../shared/strings";
import type {
  AccountStatus,
  AccountSummary,
  CustomFolderNode,
  DraftRow,
  FolderCount,
  FolderRole,
  ImportanceFilter,
  ThreadRow,
  ViewScope,
} from "../../shared/types";
import { CleanupView } from "../CleanupView";
import type { ComposerTarget } from "../Composer";
import { FollowupsView } from "../FollowupsView";
import { MessageList } from "../MessageList";
import { Reader } from "../Reader";
import { Toolbar } from "../Toolbar";
import { activeFolderOfScope, scopeKeyOf, useThreadView } from "../useMail";
import { PaneHeader } from "./PaneHeader";
import { Splitter } from "./Splitter";
import type { WorkspacePane } from "./useWorkspace";

const DEFAULT_LIST_WIDTH = 388;
const MIN_LIST_WIDTH = 280;
const MAX_LIST_WIDTH = 640;

const FOLDER_TITLES: Record<FolderRole, string> = {
  inbox: S.folderInbox,
  sent: S.folderSent,
  drafts: S.folderDrafts,
  snoozed: S.folderSnoozed,
  archive: S.folderArchive,
  junk: S.folderSpam,
  trash: S.folderTrash,
};

export interface MailboxPaneProps {
  pane: WorkspacePane;
  mode: "normal" | "split";
  focused: boolean;
  /** Non-mail scopes in normal mode (followups / cleanup). */
  normalScope: ViewScope;
  accounts: AccountSummary[];
  statuses: AccountStatus[];
  threads: ThreadRow[];
  localDrafts: DraftRow[];
  folderCounts: FolderCount[];
  customFolders: CustomFolderNode[];
  loading: boolean;
  msgTick: number;
  aiEnabled: boolean;
  foldersCollapsed: boolean;
  bannerFeedback: string | null;
  accountMenuSignal: number;
  folderMenuSignal: number;
  onDismissBanner: () => void;
  onFocus: () => void;
  onSetScope: (scope: ViewScope) => void;
  onSetFilter: (filter: ImportanceFilter) => void;
  onSelectThread: (thrid: string | null) => void;
  onToggleFolders: () => void;
  onSyncNow: () => void;
  onReauthAccount: (accountId: number) => void;
  onEditAccount: (acc: AccountSummary) => void;
  onDisableAccount: (accountId: number) => void;
  onRemoveAccount: (id: number, email: string) => void;
  onAddAccount: () => void;
  onSeedTempPreview?: () => void;
  onOpenShortcuts: () => void;
  onOpenPalette: () => void;
  onOpenAiSettings: () => void;
  onOpenComposer: (target: ComposerTarget) => void;
  onOpenFollowUp: (row: {
    account_id: number;
    to: { email: string } | null;
    subject: string;
    thrid: string;
  }) => void;
  onOpenAiReply: (threadId: string, instruction: string) => void;
  onReply: () => void;
  onArchiveThread: (thrid?: string) => void;
  onToggleStarThread: (thrid?: string, nextStarred?: boolean) => void;
  onSnoozeThread: (thrid?: string) => void;
  onUnsnoozeThread: (thrid: string) => void;
  onDismissSnoozeChip: (thrid: string) => void;
  onBlockSender: (accountId: number, email: string) => void;
  showAvatars: boolean;
  previewLines: number;
  onMarkRead: (m: { id: number; unread: boolean }) => void;
  onRefresh: () => void;
  onCompose: () => void;
  onFocusSearch: () => void;
  onContextMenuThread: (thrid: string, x: number, y: number) => void;
  onMovePane: (direction: "left" | "right" | "above" | "below") => void;
  onDuplicatePane: () => void;
  onExitSplit: () => void;
  onResetLayout: () => void;
  onClosePane: () => void;
  listWidth: number;
  showEscHint?: boolean;
  onListWidthChange: (w: number) => void;
  onDragStateChange: (dragging: boolean) => void;
  onEnsureScope: (scope: ViewScope, filter: ImportanceFilter) => void;
}

export function MailboxPane({
  pane,
  mode,
  focused,
  normalScope,
  accounts,
  statuses,
  threads,
  localDrafts,
  folderCounts,
  customFolders,
  loading,
  msgTick,
  aiEnabled,
  foldersCollapsed,
  bannerFeedback,
  accountMenuSignal,
  folderMenuSignal,
  onDismissBanner,
  onFocus,
  onSetScope,
  onSetFilter,
  onSelectThread,
  onToggleFolders,
  onSyncNow,
  onReauthAccount,
  onEditAccount,
  onDisableAccount,
  onRemoveAccount,
  onAddAccount,
  onSeedTempPreview,
  onOpenShortcuts,
  onOpenPalette,
  onOpenAiSettings,
  onOpenComposer,
  onOpenFollowUp,
  onOpenAiReply,
  onReply,
  onArchiveThread,
  onToggleStarThread,
  onSnoozeThread,
  onUnsnoozeThread,
  onDismissSnoozeChip,
  onBlockSender,
  showAvatars,
  previewLines,
  onMarkRead,
  onRefresh,
  onCompose,
  onFocusSearch,
  onContextMenuThread,
  onMovePane,
  onDuplicatePane,
  onExitSplit,
  onResetLayout,
  onClosePane,
  listWidth,
  showEscHint = false,
  onListWidthChange,
  onDragStateChange,
  onEnsureScope,
}: MailboxPaneProps) {
  const paneRef = useRef<HTMLDivElement>(null);
  const [paneWidth, setPaneWidth] = useState<number>(
    typeof window !== "undefined" && window.innerWidth > 0 ? window.innerWidth : 1000,
  );
  const [splitReaderOpen, setSplitReaderOpen] = useState(
    () => mode === "split" && pane.selectedThrid !== null,
  );
  const [paneSearch, setPaneSearch] = useState("");

  useEffect(() => {
    if (pane.selectedThrid === null) {
      setSplitReaderOpen(false);
    } else if (mode === "split") {
      setSplitReaderOpen(true);
    }
  }, [mode, pane.selectedThrid]);

  const effectiveScope = mode === "normal" ? normalScope : pane.scope;
  const activeFolder = activeFolderOfScope(effectiveScope);

  useEffect(() => {
    onEnsureScope(pane.scope, pane.filter);
  }, [pane.scope, pane.filter, onEnsureScope]);

  useEffect(() => {
    const el = paneRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const measure = () => {
      if (el.clientWidth > 0) setPaneWidth(el.clientWidth);
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const messages = useThreadView(pane.selectedThrid, effectiveScope, msgTick);

  const visibleThreads = useMemo(() => {
    const q = paneSearch.trim().toLowerCase();
    if (!q) return threads;
    return threads.filter((t) => {
      const hay = `${t.subject} ${t.snippet} ${t.from?.name ?? ""} ${t.from?.email ?? ""}`.toLowerCase();
      return hay.includes(q);
    });
  }, [threads, paneSearch]);

  const handleSelectThread = useCallback(
    (thrid: string) => {
      onFocus();
      onSelectThread(thrid);
      if (mode === "split") {
        setSplitReaderOpen(true);
      }
    },
    [mode, onFocus, onSelectThread],
  );

  const handleShowAll = useCallback(() => onSetFilter("all"), [onSetFilter]);

  const handleSelectAccountInPane = useCallback(
    (accountId: number | null) => {
      if (accountId === null) {
        onSetScope({ kind: "unified", folder: activeFolder });
      } else {
        onSetScope({ kind: "account", id: accountId, folder: activeFolder });
      }
      setSplitReaderOpen(false);
    },
    [activeFolder, onSetScope],
  );

  const handleSelectFolderInPane = useCallback(
    (folder: FolderRole, nextFilter?: ImportanceFilter) => {
      if (pane.scope.kind === "account") {
        onSetScope({ kind: "account", id: pane.scope.id, folder });
      } else if (pane.scope.kind === "custom_folder") {
        onSetScope({ kind: "account", id: pane.scope.accountId, folder });
      } else {
        onSetScope({ kind: "unified", folder });
      }
      if (nextFilter) onSetFilter(nextFilter);
      setSplitReaderOpen(false);
    },
    [onSetFilter, onSetScope, pane.scope],
  );

  const handleSelectCustomFolderInPane = useCallback(
    (node: CustomFolderNode) => {
      onSetScope({
        kind: "custom_folder",
        accountId: node.account_id,
        folderId: node.id,
        name: node.name,
        isGmail: node.is_gmail,
      });
      onSetFilter("all");
      setSplitReaderOpen(false);
    },
    [onSetFilter, onSetScope],
  );

  // Normal mode (1 pane): preserve existing four-region UI verbatim.
  if (mode === "normal") {
    const isFolderScope =
      effectiveScope.kind === "unified" ||
      effectiveScope.kind === "account" ||
      effectiveScope.kind === "custom_folder";
    const isInboxScope =
      (effectiveScope.kind === "unified" || effectiveScope.kind === "account") &&
      activeFolder === "inbox";
    const activeAccountId =
      effectiveScope.kind === "account"
        ? effectiveScope.id
        : effectiveScope.kind === "custom_folder"
          ? effectiveScope.accountId
          : undefined;
    const activeAccount =
      activeAccountId != null
        ? accounts.find((a) => a.id === activeAccountId)
        : undefined;
    const toolbarTitle =
      effectiveScope.kind === "followups"
        ? S.followups
        : effectiveScope.kind === "cleanup"
          ? S.cleanup
          : effectiveScope.kind === "custom_folder"
            ? effectiveScope.name.split("/").pop() ?? effectiveScope.name
            : FOLDER_TITLES[activeFolder];
    const accountScopeLabel =
      isFolderScope && activeAccountId != null
        ? (activeAccount?.display_name ?? activeAccount?.email)
        : undefined;
    const scopeUnread =
      effectiveScope.kind === "account"
        ? (activeAccount?.unread ?? 0)
        : accounts.reduce((sum, a) => sum + a.unread, 0);

    return (
      <div
        ref={paneRef}
        className="main-panes"
        data-testid={`mailbox-pane-${pane.id}`}
        data-scope-key={scopeKeyOf(effectiveScope, pane.filter)}
        onMouseDown={onFocus}
      >
        <div className="pane-middle">
          <Toolbar
            filter={pane.filter}
            onFilter={onSetFilter}
            statuses={statuses}
            accounts={accounts}
            scopedAccountId={
              effectiveScope.kind === "account"
                ? effectiveScope.id
                : effectiveScope.kind === "followups"
                  ? (effectiveScope.accountId ?? null)
                  : null
            }
            title={toolbarTitle}
            accountScopeLabel={accountScopeLabel}
            foldersCollapsed={foldersCollapsed}
            onToggleFolders={onToggleFolders}
            onClearAccountScope={
              accountScopeLabel
                ? () => onSetScope({ kind: "unified", folder: activeFolder })
                : undefined
            }
            showImportanceTabs={isInboxScope}
            threadCount={isFolderScope ? threads.length : undefined}
            unreadCount={isInboxScope ? scopeUnread : undefined}
            onSyncNow={onSyncNow}
            onRetryStatus={onSyncNow}
            onReauthAccount={onReauthAccount}
            onEditAccount={onEditAccount}
            onDisableAccount={onDisableAccount}
            onRemoveAccount={onRemoveAccount}
          />
          {bannerFeedback && (
            <div className="dialog-error-banner" role="alert" style={{ margin: "6px 12px 0" }}>
              <Text size={200} className="error-text">
                {bannerFeedback}
              </Text>
              <button
                type="button"
                className="link-button"
                onClick={onDismissBanner}
                style={{ marginLeft: 8 }}
              >
                Dismiss
              </button>
            </div>
          )}
          {effectiveScope.kind === "followups" ? (
            <FollowupsView scope={effectiveScope} onFollowUp={onOpenFollowUp} />
          ) : effectiveScope.kind === "cleanup" ? (
            <CleanupView />
          ) : (
            <>
              {activeFolder === "drafts" && localDrafts.length > 0 && (
                <div className="drafts-unsent-list" data-testid="local-drafts-list">
                  <div className="drafts-unsent-header">
                    Unsent local drafts ({localDrafts.length})
                  </div>
                  {localDrafts.map((d) => {
                    const locked = d.status === "sending" || d.status === "queued";
                    const statusLabel =
                      d.status === "sending"
                        ? "Sending…"
                        : d.status === "queued"
                          ? "Queued"
                          : d.status === "failed"
                            ? "Send failed"
                            : null;
                    return (
                      <button
                        key={d.id}
                        type="button"
                        className={`drafts-unsent-item${locked ? " is-locked" : ""}`}
                        disabled={locked}
                        onClick={() =>
                          onOpenComposer({
                            draftId: d.id,
                            accountId: d.account_id,
                            to: d.to,
                            cc: d.cc,
                            subject: d.subject ?? "",
                            inReplyTo: d.in_reply_to,
                            threadId: d.thread_id != null ? String(d.thread_id) : null,
                            sendAfter: d.send_after ?? null,
                            initialBody: d.body_text ?? "",
                            skipAutoStream: true,
                          })
                        }
                      >
                        <div className="drafts-unsent-top">
                          <span className="drafts-unsent-to">
                            {d.to.map((a) => a.email).join(", ") || "(No recipient)"}
                          </span>
                          <span className="drafts-unsent-time">
                            {statusLabel && (
                              <span
                                className={`drafts-unsent-status is-${d.status}`}
                                title={d.error ?? undefined}
                              >
                                {statusLabel}
                              </span>
                            )}
                            {relativeTime(d.updated_at)}
                          </span>
                        </div>
                        <div className="drafts-unsent-subj">
                          {d.subject || "(no subject)"}
                        </div>
                        {d.status === "failed" && d.error ? (
                          <div className="drafts-unsent-snip">{d.error}</div>
                        ) : (
                          d.body_text && (
                            <div className="drafts-unsent-snip">{d.body_text}</div>
                          )
                        )}
                      </button>
                    );
                  })}
                </div>
              )}
              {!(
                activeFolder === "drafts" &&
                threads.length === 0 &&
                localDrafts.length > 0
              ) && (
                <MessageList
                  threads={threads}
                  selectedThrid={pane.selectedThrid}
                  onSelect={handleSelectThread}
                  loading={loading}
                  hasAccounts={accounts.length > 0}
                  onAddAccount={onAddAccount}
                  onSeedTempPreview={onSeedTempPreview}
                  onSyncNow={onSyncNow}
                  onShowAll={pane.filter !== "all" ? handleShowAll : undefined}
                  onOpenShortcuts={onOpenShortcuts}
                  onArchiveThread={onArchiveThread}
                  onToggleStarThread={onToggleStarThread}
                  onSnoozeThread={onSnoozeThread}
                  onContextMenuThread={onContextMenuThread}
                  activeFolder={activeFolder}
                  showAvatars={showAvatars}
                  previewLines={previewLines}
                />
              )}
            </>
          )}
        </div>
        <Splitter
          label="Resize message list"
          value={listWidth}
          min={MIN_LIST_WIDTH}
          max={MAX_LIST_WIDTH}
          defaultValue={DEFAULT_LIST_WIDTH}
          className="pane-resizer--list"
          testId="resizer-list"
          onChange={onListWidthChange}
          onDragStateChange={onDragStateChange}
        />
        {(() => {
          const selThread = threads.find((t) => t.thrid === pane.selectedThrid);
          return (
            <Reader
              messages={messages}
              onMarkRead={onMarkRead}
              aiEnabled={aiEnabled}
              threadId={pane.selectedThrid}
              onDraftReply={onOpenAiReply}
              onReply={onReply}
              onArchiveThread={() => onArchiveThread()}
              onToggleStarThread={() => onToggleStarThread()}
              onSnoozeThread={
                pane.selectedThrid ? () => onSnoozeThread(pane.selectedThrid!) : undefined
              }
              onUnsnoozeThread={
                pane.selectedThrid ? () => onUnsnoozeThread(pane.selectedThrid!) : undefined
              }
              onDismissSnoozeChip={
                pane.selectedThrid ? () => onDismissSnoozeChip(pane.selectedThrid!) : undefined
              }
              snoozedUntil={selThread?.snoozed_until ?? null}
              returnedFromSnooze={selThread?.returned_from_snooze ?? false}
              onBlockSender={onBlockSender}
              onRefresh={onRefresh}
              onCompose={onCompose}
              onFocusSearch={onFocusSearch}
              onOpenPalette={onOpenPalette}
              onOpenShortcuts={onOpenShortcuts}
              onOpenAiSettings={onOpenAiSettings}
              onContextMenuThread={onContextMenuThread}
            />
          );
        })()}
      </div>
    );
  }

  // Split mode (2–5 panes): whole-mailbox pane with PaneHeader + stacked list/reader
  const sideBySide = false;
  const compactList = paneWidth > 0 && paneWidth < 360;
  const showReaderOnly = splitReaderOpen && pane.selectedThrid !== null;

  return (
    <div
      ref={paneRef}
      className={`split-mailbox-pane${focused ? " is-focused" : ""}${compactList ? " is-compact" : ""}`}
      data-testid={`mailbox-pane-${pane.id}`}
      data-focused={focused ? "true" : "false"}
      onMouseDown={() => {
        if (!focused) onFocus();
      }}
    >
      <PaneHeader
        paneId={pane.id}
        paneWidth={paneWidth}
        focused={focused}
        accounts={accounts}
        scope={pane.scope}
        filter={pane.filter}
        folderCounts={folderCounts}
        customFolders={customFolders}
        searchValue={paneSearch}
        accountMenuSignal={accountMenuSignal}
        folderMenuSignal={folderMenuSignal}
        onChangeSearch={setPaneSearch}
        onSelectAccount={handleSelectAccountInPane}
        onSelectFolder={handleSelectFolderInPane}
        onSelectCustomFolder={handleSelectCustomFolderInPane}
        onMovePane={onMovePane}
        onDuplicate={onDuplicatePane}
        onExitSplit={onExitSplit}
        onResetLayout={onResetLayout}
        onClose={onClosePane}
      />

      <div className={`split-mailbox-pane__body${sideBySide ? " is-side-by-side" : ""}`}>
        {!showReaderOnly && (
          <div className="split-mailbox-pane__list">
            <MessageList
              threads={visibleThreads}
              selectedThrid={pane.selectedThrid}
              onSelect={handleSelectThread}
              loading={loading}
              hasAccounts={accounts.length > 0}
              onAddAccount={onAddAccount}
              onSeedTempPreview={onSeedTempPreview}
              onSyncNow={onSyncNow}
              onShowAll={pane.filter !== "all" ? handleShowAll : undefined}
              onOpenShortcuts={onOpenShortcuts}
              onArchiveThread={onArchiveThread}
              onToggleStarThread={onToggleStarThread}
              onSnoozeThread={onSnoozeThread}
              onContextMenuThread={onContextMenuThread}
              activeFolder={activeFolder}
              compact={compactList}
              showAvatars={showAvatars}
              previewLines={previewLines}
            />
          </div>
        )}

        {(sideBySide || showReaderOnly) && (
          <div className="split-mailbox-pane__reader">
            {showReaderOnly && (
              <div className="split-pane-backbar">
                <button
                  type="button"
                  className="subtle-button split-pane-backbtn"
                  data-testid="pane-back-btn"
                  onClick={() => {
                    setSplitReaderOpen(false);
                    onSelectThread(null);
                  }}
                >
                  <IconArrowLeft size={13} />
                  <span>{S.backToList}</span>
                </button>
                {showEscHint && (
                  <span className="split-pane-eschint" data-testid="pane-esc-hint">
                    Press Esc again to go back
                  </span>
                )}
              </div>
            )}
            {(() => {
              const selThread = threads.find((t) => t.thrid === pane.selectedThrid);
              return (
                <Reader
                  messages={messages}
                  onMarkRead={onMarkRead}
                  aiEnabled={aiEnabled && focused}
                  threadId={pane.selectedThrid}
                  onDraftReply={onOpenAiReply}
                  onReply={onReply}
                  onArchiveThread={() => onArchiveThread()}
                  onToggleStarThread={() => onToggleStarThread()}
                  onSnoozeThread={
                    pane.selectedThrid ? () => onSnoozeThread(pane.selectedThrid!) : undefined
                  }
                  onUnsnoozeThread={
                    pane.selectedThrid ? () => onUnsnoozeThread(pane.selectedThrid!) : undefined
                  }
                  onDismissSnoozeChip={
                    pane.selectedThrid ? () => onDismissSnoozeChip(pane.selectedThrid!) : undefined
                  }
                  snoozedUntil={selThread?.snoozed_until ?? null}
                  returnedFromSnooze={selThread?.returned_from_snooze ?? false}
                  onBlockSender={onBlockSender}
                  onRefresh={onRefresh}
                  onCompose={onCompose}
                  onFocusSearch={onFocusSearch}
                  onOpenPalette={onOpenPalette}
                  onOpenShortcuts={onOpenShortcuts}
                  onOpenAiSettings={onOpenAiSettings}
                  onContextMenuThread={onContextMenuThread}
                />
              );
            })()}
          </div>
        )}
      </div>
    </div>
  );
}
