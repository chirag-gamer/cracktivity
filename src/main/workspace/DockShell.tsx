import { createContext, useContext, useEffect, useRef, useState } from "react";
import {
  DockviewReact,
  type DockviewApi,
  type DockviewDidDropEvent,
  type DockviewReadyEvent,
  type DockviewWillDropEvent,
  type IDockviewPanelProps,
  type SerializedDockview,
} from "dockview-react";
import "dockview-react/dist/styles/dockview.css";
import { ErrorBoundary } from "../../shared/ErrorBoundary";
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
import type { ComposerTarget } from "../Composer";
import { scopeKeyOf } from "../useMail";
import { applyPresetLayout } from "./layoutPresets";
import { MailboxPane } from "./MailboxPane";
import { MAX_WORKSPACE_PANES, type WorkspacePane, type WorkspaceState } from "./useWorkspace";

export const WORKSPACE_STORAGE_KEY = "cracktivity.workspace.v1";

export const MIME_THRID = "application/x-cracktivity-thrid";
export const MIME_FOLDER = "application/x-cracktivity-folder";
export const MIME_ACCOUNT = "application/x-cracktivity-account";
export const MIME_PANE = "application/x-cracktivity-pane";

export interface DockShellContextValue {
  workspace: WorkspaceState;
  mode: "normal" | "split";
  normalScope: ViewScope;
  accounts: AccountSummary[];
  statuses: AccountStatus[];
  threads: ThreadRow[];
  scopeThreads: Record<string, ThreadRow[]>;
  localDrafts: DraftRow[];
  folderCounts: FolderCount[];
  folderCountsByAccount: Record<string, FolderCount[]>;
  customFolders: CustomFolderNode[];
  customFoldersByAccount: Record<number, CustomFolderNode[]>;
  loading: boolean;
  msgTick: number;
  aiEnabled: boolean;
  foldersCollapsed: boolean;
  bannerFeedback: string | null;
  accountMenuSignal: { paneId: string; nonce: number };
  folderMenuSignal: { paneId: string; nonce: number };
  escHintPaneId?: string | null;
  listWidth: number;
  onListWidthChange: (w: number) => void;
  onDragStateChange: (dragging: boolean) => void;
  onEnsureScope: (scope: ViewScope, filter: ImportanceFilter) => void;
  onDismissBanner: () => void;
  onFocusPane: (paneId: string) => void;
  onSetPaneScope: (paneId: string, scope: ViewScope) => void;
  onSetPaneFilter: (paneId: string, filter: ImportanceFilter) => void;
  onSelectThreadInPane: (paneId: string, thrid: string | null) => void;
  onToggleFolders: () => void;
  onSyncNow: () => void;
  onReauthAccount: (accountId: number) => void;
  onEditAccount: (acc: AccountSummary) => void;
  onDisableAccount: (accountId: number) => void;
  onRemoveAccount: (id: number, email: string) => void;
  onAddAccount: () => void;
  onSeedTempPreview: () => void;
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
  onMovePane: (paneId: string, direction: "left" | "right" | "above" | "below") => void;
  onDuplicatePane: (paneId: string) => void;
  onExitSplit: (keepPaneId?: string) => void;
  onResetLayout: () => void;
  onClosePane: (paneId: string) => void;
}

const DockShellContext = createContext<DockShellContextValue | null>(null);

function MailboxPanelHost(props: IDockviewPanelProps<{ paneId?: string }>) {
  const ctx = useContext(DockShellContext);
  if (!ctx) return null;
  const paneId = props.params?.paneId ?? props.api.id;
  const pane =
    ctx.workspace.panes.find((p) => p.id === paneId) ?? ctx.workspace.panes[0];
  if (!pane) return null;

  const focused = ctx.workspace.activePaneId === pane.id;
  const key = scopeKeyOf(pane.scope, pane.filter);
  const paneThreads =
    ctx.mode === "normal" ? ctx.threads : (ctx.scopeThreads[key] ?? ctx.threads);
  const accId =
    pane.scope.kind === "account"
      ? pane.scope.id
      : pane.scope.kind === "custom_folder"
        ? pane.scope.accountId
        : null;
  const paneCounts =
    ctx.mode === "normal"
      ? ctx.folderCounts
      : (ctx.folderCountsByAccount[accId == null ? "all" : String(accId)] ??
        ctx.folderCounts);
  const paneCustomFolders =
    accId != null ? (ctx.customFoldersByAccount[accId] ?? ctx.customFolders) : [];

  return (
    <ErrorBoundary fallbackTitle="Pane error">
      <MailboxPane
        pane={pane}
      mode={ctx.mode}
      focused={focused}
      normalScope={ctx.normalScope}
      accounts={ctx.accounts}
      statuses={ctx.statuses}
      threads={paneThreads}
      localDrafts={ctx.localDrafts}
      folderCounts={paneCounts}
      customFolders={paneCustomFolders}
      loading={ctx.loading}
      msgTick={ctx.msgTick}
      aiEnabled={ctx.aiEnabled}
      foldersCollapsed={ctx.foldersCollapsed}
      bannerFeedback={ctx.bannerFeedback}
      accountMenuSignal={
        ctx.accountMenuSignal.paneId === pane.id ? ctx.accountMenuSignal.nonce : 0
      }
      folderMenuSignal={
        ctx.folderMenuSignal.paneId === pane.id ? ctx.folderMenuSignal.nonce : 0
      }
      onDismissBanner={ctx.onDismissBanner}
      onFocus={() => {
        if (ctx.workspace.activePaneId !== pane.id) {
          ctx.onFocusPane(pane.id);
        }
        try {
          if (!props.api.isActive) props.api.setActive();
        } catch {
          // Ignore if Dockview panel is transitioning
        }
      }}
      onSetScope={(s) => ctx.onSetPaneScope(pane.id, s)}
      onSetFilter={(f) => ctx.onSetPaneFilter(pane.id, f)}
      onSelectThread={(thrid) => ctx.onSelectThreadInPane(pane.id, thrid)}
      onToggleFolders={ctx.onToggleFolders}
      onSyncNow={ctx.onSyncNow}
      onReauthAccount={ctx.onReauthAccount}
      onEditAccount={ctx.onEditAccount}
      onDisableAccount={ctx.onDisableAccount}
      onRemoveAccount={ctx.onRemoveAccount}
      onAddAccount={ctx.onAddAccount}
      onSeedTempPreview={ctx.onSeedTempPreview}
      onOpenShortcuts={ctx.onOpenShortcuts}
      onOpenPalette={ctx.onOpenPalette}
      onOpenAiSettings={ctx.onOpenAiSettings}
      onOpenComposer={ctx.onOpenComposer}
      onOpenFollowUp={ctx.onOpenFollowUp}
      onOpenAiReply={ctx.onOpenAiReply}
      onReply={ctx.onReply}
      onArchiveThread={ctx.onArchiveThread}
      onToggleStarThread={ctx.onToggleStarThread}
      onSnoozeThread={ctx.onSnoozeThread}
      onUnsnoozeThread={ctx.onUnsnoozeThread}
      onDismissSnoozeChip={ctx.onDismissSnoozeChip}
      onBlockSender={ctx.onBlockSender}
      showAvatars={ctx.showAvatars}
      previewLines={ctx.previewLines}
      onMarkRead={ctx.onMarkRead}
      onRefresh={ctx.onRefresh}
      onCompose={ctx.onCompose}
      onFocusSearch={ctx.onFocusSearch}
      onContextMenuThread={ctx.onContextMenuThread}
      onMovePane={(dir) => ctx.onMovePane(pane.id, dir)}
      onDuplicatePane={() => ctx.onDuplicatePane(pane.id)}
      onExitSplit={() => ctx.onExitSplit(pane.id)}
      onResetLayout={ctx.onResetLayout}
      onClosePane={() => ctx.onClosePane(pane.id)}
      listWidth={ctx.listWidth}
      showEscHint={ctx.escHintPaneId === pane.id}
      onListWidthChange={ctx.onListWidthChange}
      onDragStateChange={ctx.onDragStateChange}
      onEnsureScope={ctx.onEnsureScope}
    />
    </ErrorBoundary>
  );
}

const COMPONENTS = { mailbox: MailboxPanelHost };

function parseDropPayload(
  dt: DataTransfer | null | undefined,
): { scope: ViewScope; thrid?: string | null; dragPaneId?: string } | null {
  if (!dt) return null;
  const paneId = dt.getData(MIME_PANE);
  if (paneId) {
    return { scope: { kind: "unified", folder: "inbox" }, dragPaneId: paneId };
  }
  const thridRaw = dt.getData(MIME_THRID);
  if (thridRaw) {
    try {
      const p = JSON.parse(thridRaw) as {
        accountId?: number;
        folder?: FolderRole;
        thrid?: string;
      };
      const scope: ViewScope = p.accountId
        ? { kind: "account", id: p.accountId, folder: p.folder ?? "inbox" }
        : { kind: "unified", folder: p.folder ?? "inbox" };
      return { scope, thrid: p.thrid ?? null };
    } catch {
      return null;
    }
  }
  const folderRaw = dt.getData(MIME_FOLDER);
  if (folderRaw) {
    try {
      const p = JSON.parse(folderRaw) as {
        accountId?: number | null;
        folder?: FolderRole;
        customFolderId?: number;
        name?: string;
        isGmail?: boolean;
      };
      if (p.customFolderId && p.accountId && p.name) {
        return {
          scope: {
            kind: "custom_folder",
            accountId: p.accountId,
            folderId: p.customFolderId,
            name: p.name,
            isGmail: p.isGmail,
          },
        };
      }
      return {
        scope: p.accountId
          ? { kind: "account", id: p.accountId, folder: p.folder ?? "inbox" }
          : { kind: "unified", folder: p.folder ?? "inbox" },
      };
    } catch {
      return null;
    }
  }
  const accountRaw = dt.getData(MIME_ACCOUNT);
  if (accountRaw) {
    try {
      const p = JSON.parse(accountRaw) as { accountId?: number };
      if (typeof p.accountId === "number") {
        return { scope: { kind: "account", id: p.accountId, folder: "inbox" } };
      }
    } catch {
      return null;
    }
  }
  return null;
}

function hasCracktivityMime(dt: DataTransfer | null | undefined): boolean {
  if (!dt?.types) return false;
  const types = Array.from(dt.types);
  return (
    types.includes(MIME_THRID) ||
    types.includes(MIME_FOLDER) ||
    types.includes(MIME_ACCOUNT) ||
    types.includes(MIME_PANE)
  );
}

export function loadSavedWorkspace(): {
  panes: WorkspacePane[];
  activePaneId?: string;
  dock?: SerializedDockview;
} | null {
  try {
    const raw = localStorage.getItem(WORKSPACE_STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as {
      panes?: WorkspacePane[];
      activePaneId?: string;
      dock?: SerializedDockview;
    };
    if (!Array.isArray(parsed.panes) || parsed.panes.length === 0) return null;
    return {
      panes: parsed.panes,
      activePaneId: parsed.activePaneId,
      dock: parsed.dock,
    };
  } catch {
    return null;
  }
}

export interface DockShellProps {
  contextValue: DockShellContextValue;
  apiRef: React.MutableRefObject<DockviewApi | null>;
  savedDockLayout: SerializedDockview | null;
  initialSplitDirectionRef?: React.MutableRefObject<
    "left" | "right" | "top" | "bottom" | "center" | null
  >;
  onOpenDroppedPane: (
    next: { scope: ViewScope; thrid?: string | null },
    refPaneId?: string,
    position?: "left" | "right" | "top" | "bottom" | "center",
  ) => void;
  onToast: (message: string) => void;
}

type SplitDropZone = "left" | "right" | "top" | "bottom";

function resolveDropZone(
  clientX: number,
  clientY: number,
  rect: DOMRect,
): SplitDropZone {
  const w = Math.max(1, rect.width);
  const h = Math.max(1, rect.height);
  const rx = (clientX - rect.left) / w;
  const ry = (clientY - rect.top) / h;
  if (rx < 0.25) return "left";
  if (ry < 0.25) return "top";
  if (ry > 0.75) return "bottom";
  return "right";
}

export function NormalSplitWorkspace({
  contextValue,
  onOpenDroppedPane,
}: {
  contextValue: DockShellContextValue;
  onOpenDroppedPane: DockShellProps["onOpenDroppedPane"];
}) {
  const pane = contextValue.workspace.panes[0];
  const hostRef = useRef<HTMLDivElement | null>(null);
  const [dropZone, setDropZone] = useState<SplitDropZone | null>(null);

  if (!pane) return null;

  const accId =
    pane.scope.kind === "account"
      ? pane.scope.id
      : pane.scope.kind === "custom_folder"
        ? pane.scope.accountId
        : null;
  const paneCustomFolders =
    accId != null
      ? (contextValue.customFoldersByAccount[accId] ?? contextValue.customFolders)
      : contextValue.customFolders;

  const handleDragOver = (e: React.DragEvent<HTMLDivElement>) => {
    if (!hasCracktivityMime(e.dataTransfer)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    const rect = hostRef.current?.getBoundingClientRect();
    if (rect) {
      setDropZone(resolveDropZone(e.clientX, e.clientY, rect));
    }
  };

  const handleDragLeave = (e: React.DragEvent<HTMLDivElement>) => {
    const related = e.relatedTarget as Node | null;
    if (!related || !hostRef.current?.contains(related)) {
      setDropZone(null);
    }
  };

  const handleDrop = (e: React.DragEvent<HTMLDivElement>) => {
    const zone = dropZone ?? "right";
    setDropZone(null);
    if (!hasCracktivityMime(e.dataTransfer)) return;
    e.preventDefault();
    const payload = parseDropPayload(e.dataTransfer);
    if (!payload || payload.dragPaneId) return;
    onOpenDroppedPane(
      { scope: payload.scope, thrid: payload.thrid },
      pane.id,
      zone,
    );
  };

  return (
    <div
      ref={hostRef}
      className="normal-workspace"
      data-testid="normal-workspace"
      onDragEnter={handleDragOver}
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={handleDrop}
    >
      <MailboxPane
        pane={pane}
        mode="normal"
        focused
        normalScope={contextValue.normalScope}
        accounts={contextValue.accounts}
        statuses={contextValue.statuses}
        threads={contextValue.threads}
        localDrafts={contextValue.localDrafts}
        folderCounts={contextValue.folderCounts}
        customFolders={paneCustomFolders}
        loading={contextValue.loading}
        msgTick={contextValue.msgTick}
        aiEnabled={contextValue.aiEnabled}
        foldersCollapsed={contextValue.foldersCollapsed}
        bannerFeedback={contextValue.bannerFeedback}
        accountMenuSignal={
          contextValue.accountMenuSignal.paneId === pane.id
            ? contextValue.accountMenuSignal.nonce
            : 0
        }
        folderMenuSignal={
          contextValue.folderMenuSignal.paneId === pane.id
            ? contextValue.folderMenuSignal.nonce
            : 0
        }
        onDismissBanner={contextValue.onDismissBanner}
        onFocus={() => contextValue.onFocusPane(pane.id)}
        onSetScope={(s) => contextValue.onSetPaneScope(pane.id, s)}
        onSetFilter={(f) => contextValue.onSetPaneFilter(pane.id, f)}
        onSelectThread={(thrid) => contextValue.onSelectThreadInPane(pane.id, thrid)}
        onToggleFolders={contextValue.onToggleFolders}
        onSyncNow={contextValue.onSyncNow}
        onReauthAccount={contextValue.onReauthAccount}
        onEditAccount={contextValue.onEditAccount}
        onDisableAccount={contextValue.onDisableAccount}
        onRemoveAccount={contextValue.onRemoveAccount}
        onAddAccount={contextValue.onAddAccount}
        onSeedTempPreview={contextValue.onSeedTempPreview}
        onOpenShortcuts={contextValue.onOpenShortcuts}
        onOpenPalette={contextValue.onOpenPalette}
        onOpenAiSettings={contextValue.onOpenAiSettings}
        onOpenComposer={contextValue.onOpenComposer}
        onOpenFollowUp={contextValue.onOpenFollowUp}
        onOpenAiReply={contextValue.onOpenAiReply}
        onReply={contextValue.onReply}
        onArchiveThread={contextValue.onArchiveThread}
        onToggleStarThread={contextValue.onToggleStarThread}
        onSnoozeThread={contextValue.onSnoozeThread}
        onUnsnoozeThread={contextValue.onUnsnoozeThread}
        onDismissSnoozeChip={contextValue.onDismissSnoozeChip}
        onBlockSender={contextValue.onBlockSender}
        showAvatars={contextValue.showAvatars}
        previewLines={contextValue.previewLines}
        onMarkRead={contextValue.onMarkRead}
        onRefresh={contextValue.onRefresh}
        onCompose={contextValue.onCompose}
        onFocusSearch={contextValue.onFocusSearch}
        onContextMenuThread={contextValue.onContextMenuThread}
        onMovePane={(dir) => contextValue.onMovePane(pane.id, dir)}
        onDuplicatePane={() => contextValue.onDuplicatePane(pane.id)}
        onExitSplit={() => contextValue.onExitSplit(pane.id)}
        onResetLayout={contextValue.onResetLayout}
        onClosePane={() => contextValue.onClosePane(pane.id)}
        listWidth={contextValue.listWidth}
        onListWidthChange={contextValue.onListWidthChange}
        onDragStateChange={contextValue.onDragStateChange}
        onEnsureScope={contextValue.onEnsureScope}
      />
      {dropZone && (
        <div
          className={`normal-split-overlay normal-split-overlay--${dropZone}`}
          data-testid="normal-split-overlay"
          aria-hidden="true"
        >
          <span className="normal-split-badge">Split view</span>
        </div>
      )}
    </div>
  );
}

export function DockShell({
  contextValue,
  apiRef,
  savedDockLayout,
  initialSplitDirectionRef,
  onOpenDroppedPane,
  onToast,
}: DockShellProps) {
  const latestCtx = useRef(contextValue);
  latestCtx.current = contextValue;
  const shellRef = useRef<HTMLDivElement | null>(null);
  const persistTimerRef = useRef<number | null>(null);

  const schedulePersist = () => {
    if (persistTimerRef.current !== null) window.clearTimeout(persistTimerRef.current);
    persistTimerRef.current = window.setTimeout(() => {
      persistTimerRef.current = null;
      const api = apiRef.current;
      const ws = latestCtx.current.workspace;
      try {
        localStorage.setItem(
          WORKSPACE_STORAGE_KEY,
          JSON.stringify({
            panes: ws.panes,
            activePaneId: ws.activePaneId,
            dock: api ? api.toJSON() : undefined,
          }),
        );
      } catch {
        // Ignore storage errors
      }
    }, 200);
  };

  useEffect(() => {
    schedulePersist();
    return () => {
      if (persistTimerRef.current !== null) window.clearTimeout(persistTimerRef.current);
    };
  }, [contextValue.workspace.panes, contextValue.workspace.activePaneId]);

  useEffect(() => {
    const el = shellRef.current;
    if (!el || typeof ResizeObserver === "undefined") {
      return;
    }
    const ro = new ResizeObserver((entries) => {
      const api = apiRef.current;
      const rect = entries[0]?.contentRect;
      if (api && rect && rect.width > 0 && rect.height > 0) {
        try {
          api.layout(Math.floor(rect.width), Math.floor(rect.height));
        } catch {
          // Ignore transient layout calls during mount/dispose
        }
      }
    });
    ro.observe(el);
    return () => {
      ro.disconnect();
    };
  }, [apiRef]);

  useEffect(() => {
    return () => {
      apiRef.current = null;
    };
  }, [apiRef]);

  const onReady = (event: DockviewReadyEvent) => {
    const api = event.api;
    apiRef.current = api;
    const initDir = initialSplitDirectionRef?.current ?? null;

    const savedPanelIds = savedDockLayout?.panels
      ? Object.keys(savedDockLayout.panels)
      : [];
    const curPaneIds = latestCtx.current.workspace.panes.map((p) => p.id);
    const savedMatchesPanes =
      savedDockLayout &&
      curPaneIds.length > 1 &&
      savedPanelIds.length === curPaneIds.length &&
      curPaneIds.every((id) => savedPanelIds.includes(id));

    if (savedMatchesPanes && savedDockLayout) {
      try {
        api.fromJSON(savedDockLayout);
        for (const panel of api.panels) {
          panel.group.header.hidden = true;
        }
      } catch {
        applyPresetLayout(
          api,
          latestCtx.current.workspace.panes,
          latestCtx.current.workspace.activePaneId,
        );
      }
    } else if (
      initDir &&
      initDir !== "center" &&
      latestCtx.current.workspace.panes.length === 2
    ) {
      const [first, second] = latestCtx.current.workspace.panes;
      const dir =
        initDir === "top" ? "above" : initDir === "bottom" ? "below" : initDir;
      const p1 = api.addPanel({
        id: first.id,
        component: "mailbox",
        params: { paneId: first.id },
      });
      p1.group.header.hidden = true;
      const p2 = api.addPanel({
        id: second.id,
        component: "mailbox",
        params: { paneId: second.id },
        position: { referencePanel: first.id, direction: dir },
      });
      p2.group.header.hidden = true;
      api.getPanel(latestCtx.current.workspace.activePaneId)?.api.setActive();
    } else {
      applyPresetLayout(
        api,
        latestCtx.current.workspace.panes,
        latestCtx.current.workspace.activePaneId,
      );
    }

    requestAnimationFrame(() => {
      const el = shellRef.current;
      if (el && el.clientWidth > 0 && el.clientHeight > 0) {
        try {
          api.layout(el.clientWidth, el.clientHeight);
        } catch {
          // Ignore if disposed
        }
      }
    });

    api.onDidLayoutChange(() => {
      for (const panel of api.panels) {
        panel.group.header.hidden = true;
      }
      schedulePersist();
    });

    api.onDidActivePanelChange((ev) => {
      if (ev.panel) latestCtx.current.onFocusPane(ev.panel.id);
    });

    api.onUnhandledDragOver((e) => {
      const dt = "dataTransfer" in e.nativeEvent ? e.nativeEvent.dataTransfer : null;
      if (hasCracktivityMime(dt)) {
        e.accept();
      }
    });

    api.onWillShowOverlay((e) => {
      const paneCount = latestCtx.current.workspace.panes.length;
      const dt =
        e.nativeEvent && "dataTransfer" in e.nativeEvent
          ? e.nativeEvent.dataTransfer
          : null;
      const isPaneMove = Boolean(
        dt?.types && Array.from(dt.types).includes(MIME_PANE),
      );
      if (!isPaneMove) {
        if (paneCount >= MAX_WORKSPACE_PANES) {
          if (e.position !== "center") {
            e.preventDefault();
          }
        } else if (e.position === "center") {
          // No tabs / no center-drop stacking below the 5-pane cap (C0 rule 2).
          e.preventDefault();
        }
      }
    });
  };

  const handleDidDrop = (event: DockviewDidDropEvent) => {
    const dt = "dataTransfer" in event.nativeEvent ? event.nativeEvent.dataTransfer : null;
    const payload = parseDropPayload(dt);
    if (!payload) return;
    const refPanel = event.group?.activePanel ?? apiRef.current?.panels[0];
    const pos = event.position;
    if (payload.dragPaneId) {
      const api = apiRef.current;
      const srcPanel = api?.getPanel(payload.dragPaneId);
      const targetPanel = refPanel;
      if (api && srcPanel && targetPanel && srcPanel.id !== targetPanel.id) {
        if (pos === "center") {
          // Swap scopes between source and target pane
          const srcPane = latestCtx.current.workspace.panes.find(
            (p) => p.id === srcPanel.id,
          );
          const tgtPane = latestCtx.current.workspace.panes.find(
            (p) => p.id === targetPanel.id,
          );
          if (srcPane && tgtPane) {
            latestCtx.current.onSetPaneScope(srcPane.id, tgtPane.scope);
            latestCtx.current.onSetPaneScope(tgtPane.id, srcPane.scope);
          }
          return;
        }
        const movePos =
          pos === "left" || pos === "right" || pos === "top" || pos === "bottom"
            ? pos
            : "right";
        try {
          srcPanel.api.moveTo({ group: targetPanel.group, position: movePos });
          srcPanel.group.header.hidden = true;
        } catch {
          applyPresetLayout(
            api,
            latestCtx.current.workspace.panes,
            latestCtx.current.workspace.activePaneId,
          );
        }
      }
      return;
    }

    if (latestCtx.current.workspace.panes.length >= MAX_WORKSPACE_PANES) {
      onToast(S.splitMaxToast);
    }
    onOpenDroppedPane(
      { scope: payload.scope, thrid: payload.thrid },
      refPanel?.id,
      pos === "left" || pos === "right" || pos === "top" || pos === "bottom" || pos === "center"
        ? pos
        : "right",
    );
  };

  const handleWillDrop = (event: DockviewWillDropEvent) => {
    if (latestCtx.current.workspace.panes.length < MAX_WORKSPACE_PANES && event.position === "center") {
      event.preventDefault();
    }
  };

  return (
    <DockShellContext.Provider value={contextValue}>
      <div ref={shellRef} className="dock-shell" data-testid="dock-shell">
        <DockviewReact
          className="dockview-theme-cracktivity"
          components={COMPONENTS}
          disableFloatingGroups
          singleTabMode="default"
          onReady={onReady}
          onDidDrop={handleDidDrop}
          onWillDrop={handleWillDrop}
        />
      </div>
    </DockShellContext.Provider>
  );
}
