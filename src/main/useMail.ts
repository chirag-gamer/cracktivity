/**
 * Mail store hook: the single source of UI truth. Loads from the local
 * encrypted cache via IPC (FR-8: fully offline reads) and refreshes on the
 * Rust-emitted `store-changed` / `account-status` events.
 *
 * Phase C1: adds `scopeKeyOf`, `useThreadView`, and a shared `scopeCache`
 * keyed by `scopeKey` so multiple split panes showing the same mailbox share
 * one IPC fetch.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { ipc } from "../shared/ipc";
import type {
  AccountStatus,
  AccountSummary,
  CustomFolderNode,
  DraftRow,
  FolderCount,
  FolderRole,
  ImportanceFilter,
  MessageRow,
  ThreadRow,
  ViewScope,
} from "../shared/types";

export function activeFolderOfScope(scope: ViewScope): FolderRole {
  if (scope.kind === "unified" || scope.kind === "account") {
    return scope.folder ?? "inbox";
  }
  return "inbox";
}

export function scopeKeyOf(
  scope: ViewScope,
  filter: ImportanceFilter,
): string {
  if (scope.kind === "unified") {
    return `unified:${scope.folder ?? "inbox"}:${filter}`;
  }
  if (scope.kind === "account") {
    return `account:${scope.id}:${scope.folder ?? "inbox"}:${filter}`;
  }
  if (scope.kind === "custom_folder") {
    return `custom:${scope.accountId}:${scope.folderId}`;
  }
  if (scope.kind === "followups") {
    return `followups:${scope.accountId ?? "all"}`;
  }
  return scope.kind;
}

export function useThreadView(
  thrid: string | null,
  scope: ViewScope,
  msgTick: number,
): MessageRow[] {
  const [messages, setMessages] = useState<MessageRow[]>([]);
  const activeFolder = activeFolderOfScope(scope);

  useEffect(() => {
    if (!thrid) {
      setMessages([]);
      return;
    }
    let live = true;
    ipc
      .threadMessages(
        thrid,
        scope.kind === "custom_folder" ? undefined : activeFolder,
      )
      .then((m) => {
        if (live) setMessages(m ?? []);
      })
      .catch(() => {
        if (live) setMessages([]);
      });
    return () => {
      live = false;
    };
  }, [thrid, activeFolder, scope.kind, msgTick]);

  return messages;
}

export interface MailState {
  accounts: AccountSummary[];
  statuses: AccountStatus[];
  threads: ThreadRow[];
  localDrafts: DraftRow[];
  folderCounts: FolderCount[];
  customFolders: CustomFolderNode[];
  customFoldersByAccount: Record<number, CustomFolderNode[]>;
  folderCountsByAccount: Record<string, FolderCount[]>;
  scopeThreads: Record<string, ThreadRow[]>;
  scopeTicks: Record<string, number>;
  ensureScope: (scope: ViewScope, filter: ImportanceFilter) => void;
  selectedThrid: string | null;
  messages: MessageRow[];
  scope: ViewScope;
  activeFolder: FolderRole;
  filter: ImportanceFilter;
  loading: boolean;
  msgTick: number;
  setScope: (s: ViewScope) => void;
  setFilter: (f: ImportanceFilter) => void;
  select: (thrid: string | null) => void;
  refresh: () => void;
}

async function fetchThreadsForScope(
  scope: ViewScope,
  filter: ImportanceFilter,
): Promise<ThreadRow[]> {
  if (scope.kind === "custom_folder") {
    return (await ipc.threadListCustomFolder(scope.accountId, scope.folderId, 200, 0)) ?? [];
  }
  const accountId = scope.kind === "account" ? scope.id : null;
  const folder = activeFolderOfScope(scope);
  return (await ipc.threadList(accountId, filter, 200, 0, folder)) ?? [];
}

export function useMail(): MailState {
  const [accounts, setAccounts] = useState<AccountSummary[]>([]);
  const [statuses, setStatuses] = useState<AccountStatus[]>([]);
  const [threads, setThreads] = useState<ThreadRow[]>([]);
  const [localDrafts, setLocalDrafts] = useState<DraftRow[]>([]);
  const [folderCounts, setFolderCounts] = useState<FolderCount[]>([]);
  const [customFolders, setCustomFolders] = useState<CustomFolderNode[]>([]);
  const [customFoldersByAccount, setCustomFoldersByAccount] = useState<
    Record<number, CustomFolderNode[]>
  >({});
  const [folderCountsByAccount, setFolderCountsByAccount] = useState<
    Record<string, FolderCount[]>
  >({});
  const [scopeThreads, setScopeThreads] = useState<Record<string, ThreadRow[]>>({});
  const [scopeTicks, setScopeTicks] = useState<Record<string, number>>({});
  const [selectedThrid, setSelectedThrid] = useState<string | null>(null);
  const [scope, setScopeState] = useState<ViewScope>({ kind: "unified" });
  const [filter, setFilterState] = useState<ImportanceFilter>("all");
  const [loading, setLoading] = useState(true);
  const [msgTick, setMsgTick] = useState(0);
  const tick = useRef(0);
  const threadsRef = useRef<ThreadRow[]>([]);
  threadsRef.current = threads;
  const selectedThridRef = useRef<string | null>(null);
  selectedThridRef.current = selectedThrid;
  const selectedRowSigRef = useRef<string | null>(null);
  const trackedScopesRef = useRef<Map<string, { scope: ViewScope; filter: ImportanceFilter }>>(
    new Map(),
  );
  const inFlightScopesRef = useRef<Set<string>>(new Set());

  const activeFolder = activeFolderOfScope(scope);
  const accountId =
    scope.kind === "account"
      ? scope.id
      : scope.kind === "custom_folder"
        ? scope.accountId
        : scope.kind === "followups"
          ? (scope.accountId ?? null)
          : null;
  const customFolderId =
    scope.kind === "custom_folder" ? scope.folderId : null;

  const ensureScope = useCallback(
    (targetScope: ViewScope, targetFilter: ImportanceFilter) => {
      const key = scopeKeyOf(targetScope, targetFilter);
      trackedScopesRef.current.set(key, { scope: targetScope, filter: targetFilter });
      if (inFlightScopesRef.current.has(key)) return;
      inFlightScopesRef.current.add(key);
      void fetchThreadsForScope(targetScope, targetFilter)
        .then((rows) => {
          setScopeThreads((prev) => ({ ...prev, [key]: rows }));
          setScopeTicks((prev) => ({ ...prev, [key]: (prev[key] ?? 0) + 1 }));
        })
        .catch(() => {})
        .finally(() => {
          inFlightScopesRef.current.delete(key);
        });
      const accId =
        targetScope.kind === "account"
          ? targetScope.id
          : targetScope.kind === "custom_folder"
            ? targetScope.accountId
            : null;
      if (accId != null) {
        void ipc
          .customFolders(accId)
          .then((cfs) => {
            if (cfs) {
              setCustomFoldersByAccount((prev) => ({ ...prev, [accId]: cfs }));
            }
          })
          .catch(() => {});
      }
    },
    [],
  );

  const reloadLists = useCallback(async () => {
    const id = ++tick.current;
    const primaryKey = scopeKeyOf(scope, filter);
    trackedScopesRef.current.set(primaryKey, { scope, filter });

    const [acc, sts, list, drafts, fCounts, cFolders] = await Promise.all([
      ipc.listAccounts(),
      ipc.accountStatuses(),
      customFolderId != null && accountId != null
        ? ipc.threadListCustomFolder(accountId, customFolderId, 200, 0)
        : ipc.threadList(
            scope.kind === "account" ? scope.id : null,
            filter,
            200,
            0,
            activeFolder,
          ),
      activeFolder === "drafts" && customFolderId == null
        ? ipc.listDrafts(false).catch(() => [])
        : Promise.resolve([] as DraftRow[]),
      ipc.folderCounts(accountId).catch(() => [] as FolderCount[]),
      accountId != null
        ? ipc.customFolders(accountId).catch(() => [] as CustomFolderNode[])
        : Promise.resolve([] as CustomFolderNode[]),
    ]);
    if (id !== tick.current) return; // a newer load superseded this one
    const nextThreads = list ?? [];
    setAccounts(acc ?? []);
    setStatuses(sts ?? []);
    setThreads(nextThreads);
    setScopeThreads((prev) => ({ ...prev, [primaryKey]: nextThreads }));
    setScopeTicks((prev) => ({ ...prev, [primaryKey]: (prev[primaryKey] ?? 0) + 1 }));

    const sel = selectedThridRef.current;
    if (sel) {
      const row = nextThreads.find((t) => t.thrid === sel);
      const sig = row ? `${row.last_date}:${row.msg_count}:${row.unread_count}` : "missing";
      if (selectedRowSigRef.current !== null && selectedRowSigRef.current !== sig) {
        setMsgTick((n) => n + 1);
      }
      selectedRowSigRef.current = sig;
    }
    setFolderCounts(fCounts ?? []);
    setFolderCountsByAccount((prev) => ({
      ...prev,
      [accountId == null ? "all" : String(accountId)]: fCounts ?? [],
    }));
    setCustomFolders(cFolders ?? []);
    if (accountId != null) {
      setCustomFoldersByAccount((prev) => ({ ...prev, [accountId]: cFolders ?? [] }));
    }
    setLocalDrafts(
      (drafts ?? []).filter(
        (d) =>
          d.status !== "sent" &&
          (accountId === null || d.account_id === accountId),
      ),
    );
    setLoading(false);

    // Refetch any other distinct active split-pane scopes.
    for (const [k, entry] of trackedScopesRef.current.entries()) {
      if (k === primaryKey) continue;
      if (inFlightScopesRef.current.has(k)) continue;
      inFlightScopesRef.current.add(k);
      void fetchThreadsForScope(entry.scope, entry.filter)
        .then((rows) => {
          setScopeThreads((prev) => ({ ...prev, [k]: rows }));
          setScopeTicks((prev) => ({ ...prev, [k]: (prev[k] ?? 0) + 1 }));
        })
        .catch(() => {})
        .finally(() => {
          inFlightScopesRef.current.delete(k);
        });
    }
  }, [accountId, activeFolder, customFolderId, filter, scope]);

  // Initial load + reload on every store change / view switch.
  useEffect(() => {
    setLoading(true);
    reloadLists().catch(() => setLoading(false));
  }, [reloadLists]);

  useEffect(() => {
    if (!selectedThrid) {
      selectedRowSigRef.current = null;
      return;
    }
    const cur = threadsRef.current.find((t) => t.thrid === selectedThrid);
    selectedRowSigRef.current = cur
      ? `${cur.last_date}:${cur.msg_count}:${cur.unread_count}`
      : null;
  }, [selectedThrid]);

  const messages = useThreadView(selectedThrid, scope, msgTick);

  useEffect(() => {
    let storeChangedTimer: number | null = null;
    const unsubs: Promise<(() => void) | null>[] = [
      listen("store-changed", () => {
        if (storeChangedTimer !== null) window.clearTimeout(storeChangedTimer);
        storeChangedTimer = window.setTimeout(() => {
          storeChangedTimer = null;
          reloadLists().catch(() => {});
        }, 150);
      }),
      listen("account-status", () => {
        ipc.accountStatuses().then(setStatuses).catch(() => {});
      }),
      listen("sync-now", () => ipc.syncNow().catch(() => {})),
    ].map((p) => p.catch(() => null));
    return () => {
      if (storeChangedTimer !== null) window.clearTimeout(storeChangedTimer);
      unsubs.forEach((u) =>
        u.then((f) => void Promise.resolve(f?.()).catch(() => {})),
      );
    };
  }, [reloadLists]);

  const setScope = useCallback((s: ViewScope) => {
    setScopeState(s);
    setSelectedThrid(null);
  }, []);

  const select = useCallback((thrid: string | null) => setSelectedThrid(thrid), []);

  const refresh = useCallback(() => {
    reloadLists().catch(() => {});
  }, [reloadLists]);

  return {
    accounts,
    statuses,
    threads,
    localDrafts,
    folderCounts,
    customFolders,
    customFoldersByAccount,
    folderCountsByAccount,
    scopeThreads,
    scopeTicks,
    ensureScope,
    selectedThrid,
    messages,
    scope,
    activeFolder,
    filter,
    loading,
    msgTick,
    setScope,
    setFilter: setFilterState,
    select,
    refresh,
  };
}
