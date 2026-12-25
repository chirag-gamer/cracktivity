/**
 * Main window shell (FR-29): accounts/folders · list · reader, wired to the
 * keyboard model (FR-30), Ctrl+1..9 account switching (FR-4), Important/Other
 * filter (FR-11), local FTS search (FR-9), and the Phase-4 tool views
 * (follow-ups, cleanup, settings) plus the composer and first-run onboarding.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type { DockviewApi } from "dockview-react";
import {
  Button,
  Dialog,
  DialogActions,
  DialogBody,
  DialogContent,
  DialogSurface,
  DialogTitle,
  Text,
} from "@fluentui/react-components";
import { ipc } from "../shared/ipc";
import type { AccountSummary, FolderRole, ThreadRow, ViewScope } from "../shared/types";
import { activeFolderOfScope, scopeKeyOf, useMail } from "./useMail";
import { useKeyboard } from "./keyboard";
import { AccountPane } from "./AccountPane";
import { AccountRail } from "./AccountRail";
import { CalendarView } from "./CalendarView";
import { ShortcutsOverlay } from "./Overlays";
import { AddAccountDialog } from "./AddAccountDialog";
import { SettingsView, type SettingsFocusTarget } from "./SettingsView";
import { Composer, type ComposerTarget } from "./Composer";
import { OnboardingDialog } from "./Onboarding";
import { SnoozePicker } from "./SnoozePicker";
import { UndoSendToast } from "./UndoSendToast";
import { formatParsedTime } from "../shared/timeParse";
import {
  DockShell,
  NormalSplitWorkspace,
  WORKSPACE_STORAGE_KEY,
  loadSavedWorkspace,
  type DockShellContextValue,
} from "./workspace/DockShell";
import { GlobalBar } from "./workspace/GlobalBar";
import { Splitter } from "./workspace/Splitter";
import { applyPresetLayout } from "./workspace/layoutPresets";
import {
  MAX_WORKSPACE_PANES,
  initialWorkspaceState,
  isMailScope,
  newPaneId,
  useWorkspace,
} from "./workspace/useWorkspace";
import {
  TopSearchBar,
  type PaletteCommand,
  type SearchViewContext,
  type TopSearchBarHandle,
} from "./TopSearchBar";
import {
  onKeymapChange,
  readKeymapScheme,
  syncKeymapScheme,
  type KeymapScheme,
} from "./keymap";
import { S } from "../shared/strings";
import { ContextMenu, type ContextMenuEntry } from "../shared/ContextMenu";

const DEFAULT_RAIL_WIDTH = 252;
const MIN_RAIL_WIDTH = 200;
const MAX_RAIL_WIDTH = 360;

const DEFAULT_LIST_WIDTH = 388;
const MIN_LIST_WIDTH = 300;
const MAX_LIST_WIDTH = 640;

function readSavedWidth(key: string, fallback: number, min: number, max: number): number {
  try {
    const raw = Number(localStorage.getItem(key));
    if (Number.isFinite(raw) && raw >= min && raw <= max) {
      return raw;
    }
  } catch {
    // Ignore storage read errors
  }
  return fallback;
}

export function MainApp() {
  const mail = useMail();
  const [alsoServer, setAlsoServer] = useState(false);
  const [aiEnabled, setAiEnabled] = useState(false);
  const [overlay, setOverlay] = useState(false);
  const [adding, setAdding] = useState(false);
  const [editingAccount, setEditingAccount] = useState<AccountSummary | null>(null);
  const [removingAccount, setRemovingAccount] = useState<{ id: number; email: string } | null>(null);
  const [removeBusy, setRemoveBusy] = useState(false);
  const [bannerFeedback, setBannerFeedback] = useState<string | null>(null);
  const [foldersCollapsed, setFoldersCollapsed] = useState<boolean>(() =>
    typeof window !== "undefined" && window.innerWidth > 0 && window.innerWidth < 900,
  );
  const [undoSend, setUndoSend] = useState<{
    draftId: number;
    sendAfter: number;
    target: string;
    snapshot: ComposerTarget;
  } | null>(null);
  const [toastNote, setToastNote] = useState<{
    kind: string;
    message: string;
    thrid?: string;
    undoLabel?: string;
    onUndo?: () => void;
  } | null>(null);
  const [snoozeTarget, setSnoozeTarget] = useState<string | null>(null);
  const [snoozeReturnOnReply, setSnoozeReturnOnReply] = useState(true);
  const [snoozeWorkdayHour, setSnoozeWorkdayHour] = useState(8);
  const [showAvatars, setShowAvatars] = useState(true);
  const [previewLines, setPreviewLines] = useState(1);
  const [keyboardEnabled, setKeyboardEnabled] = useState(true);
  const [quitPendingCount, setQuitPendingCount] = useState<number | null>(null);
  const [quitBusy, setQuitBusy] = useState(false);
  const [contextMenu, setContextMenu] = useState<{
    x: number;
    y: number;
    items: ContextMenuEntry[];
    testId?: string;
    ariaLabel?: string;
  } | null>(null);
  const [composer, setComposer] = useState<ComposerTarget | null>(null);
  const [onboarding, setOnboarding] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [keymap, setKeymap] = useState<KeymapScheme>(() => readKeymapScheme());
  const topSearchRef = useRef<TopSearchBarHandle | null>(null);
  const [settingsFocusTarget, setSettingsFocusTarget] =
    useState<SettingsFocusTarget | null>(null);
  const [railWidth, setRailWidth] = useState<number>(() =>
    readSavedWidth("cracktivity.pane.railWidth", DEFAULT_RAIL_WIDTH, MIN_RAIL_WIDTH, MAX_RAIL_WIDTH),
  );
  const [listWidth, setListWidth] = useState<number>(() =>
    readSavedWidth("cracktivity.pane.listWidth", DEFAULT_LIST_WIDTH, MIN_LIST_WIDTH, MAX_LIST_WIDTH),
  );
  const [draggingSplitter, setDraggingSplitter] = useState<boolean>(false);
  const savedWorkspaceRef = useRef(loadSavedWorkspace());
  const workspace = useWorkspace(
    savedWorkspaceRef.current
      ? {
          panes: savedWorkspaceRef.current.panes,
          order: savedWorkspaceRef.current.panes.map((p) => p.id),
          activePaneId:
            savedWorkspaceRef.current.activePaneId ??
            savedWorkspaceRef.current.panes[0]!.id,
        }
      : initialWorkspaceState(),
  );
  const dockApiRef = useRef<DockviewApi | null>(null);
  const [splitCalendarOpen, setSplitCalendarOpen] = useState(false);
  const [accountMenuSignal, setAccountMenuSignal] = useState({ paneId: "", nonce: 0 });
  const [folderMenuSignal, setFolderMenuSignal] = useState({ paneId: "", nonce: 0 });

  const handleRailWidthChange = useCallback((next: number) => {
    setRailWidth(next);
    try {
      localStorage.setItem("cracktivity.pane.railWidth", String(next));
    } catch {
      // Ignore storage errors
    }
  }, []);

  const handleListWidthChange = useCallback((next: number) => {
    setListWidth(next);
    try {
      localStorage.setItem("cracktivity.pane.listWidth", String(next));
    } catch {
      // Ignore storage errors
    }
  }, []);

  // Keymap scheme (FR-30 AC): DB row is canonical, mirror seeds first paint;
  // in-window changes from Settings apply immediately (D-046).
  useEffect(() => {
    syncKeymapScheme(setKeymap);
    return onKeymapChange(setKeymap);
  }, []);

  // E-1: Always suppress the native browser context menu cleanly; inside text
  // fields open our styled Cut / Copy / Paste / Select All HTML menu.
  useEffect(() => {
    const replaceInputRange = (
      el: HTMLInputElement | HTMLTextAreaElement,
      text: string,
      start: number,
      end: number,
    ) => {
      const next = el.value.slice(0, start) + text + el.value.slice(end);
      const proto =
        el.tagName === "TEXTAREA"
          ? HTMLTextAreaElement.prototype
          : HTMLInputElement.prototype;
      const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
      setter?.call(el, next);
      el.dispatchEvent(new Event("input", { bubbles: true }));
      const caret = start + text.length;
      el.setSelectionRange?.(caret, caret);
    };

    const onContextMenu = (e: MouseEvent) => {
      if (import.meta.env.DEV && e.shiftKey) return;
      const target = e.target as HTMLElement | null;
      const field = target?.closest(
        "input, textarea, [contenteditable='true']",
      ) as HTMLElement | null;
      if (!field) {
        e.preventDefault();
        return;
      }
      e.preventDefault();
      const inputEl =
        field.tagName === "INPUT" || field.tagName === "TEXTAREA"
          ? (field as HTMLInputElement | HTMLTextAreaElement)
          : null;
      const readOnly = Boolean(
        inputEl?.readOnly || inputEl?.disabled || field.getAttribute("aria-readonly") === "true",
      );
      const start = inputEl?.selectionStart ?? 0;
      const end = inputEl?.selectionEnd ?? 0;
      const selected = inputEl
        ? inputEl.value.slice(start, end)
        : (window.getSelection()?.toString() ?? "");
      const hasSel = selected.length > 0;
      setContextMenu({
        x: e.clientX,
        y: e.clientY,
        testId: "text-context-menu",
        ariaLabel: "Text editing menu",
        items: [
          {
            id: "cut",
            label: "Cut",
            shortcut: "Ctrl+X",
            disabled: !hasSel || readOnly,
            onSelect: () => {
              if (!selected) return;
              void navigator.clipboard?.writeText(selected).catch(() => {});
              if (inputEl && !readOnly) {
                replaceInputRange(inputEl, "", start, end);
              }
            },
          },
          {
            id: "copy",
            label: "Copy",
            shortcut: "Ctrl+C",
            disabled: !hasSel,
            onSelect: () => {
              if (selected) void navigator.clipboard?.writeText(selected).catch(() => {});
            },
          },
          {
            id: "paste",
            label: "Paste",
            shortcut: "Ctrl+V",
            disabled: readOnly,
            onSelect: () => {
              void navigator.clipboard
                ?.readText()
                .then((clip) => {
                  if (!clip) return;
                  if (inputEl) {
                    replaceInputRange(inputEl, clip, start, end);
                  } else {
                    document.execCommand("insertText", false, clip);
                  }
                })
                .catch(() => {});
            },
          },
          {
            id: "select-all",
            label: "Select all",
            shortcut: "Ctrl+A",
            dividerBefore: true,
            onSelect: () => {
              if (inputEl) {
                inputEl.focus();
                inputEl.select();
              } else {
                document.execCommand("selectAll");
              }
            },
          },
        ],
      });
    };
    document.addEventListener("contextmenu", onContextMenu);
    return () => document.removeEventListener("contextmenu", onContextMenu);
  }, []);

  // First-run dialog (FR-20): exactly once, keyed by onboarding.completed.
  useEffect(() => {
    if (mail.loading) return;
    if (mail.accounts.length > 0) return;
    ipc
      .getSettings()
      .then((s) => {
        if (!s["onboarding.completed"]) setOnboarding(true);
      })
      .catch(() => {});
    // Only on the initial load.
  }, [mail.loading]);

  const refreshSettings = useCallback(() => {
    ipc
      .getSettings()
      .then((s) => {
        setAlsoServer(s["search.also_server"] === true);
        setAiEnabled(s["ai.enabled"] === true);
        setSnoozeReturnOnReply(s["snooze.return_on_reply"] !== false);
        if (typeof s["snooze.workday_start_hour"] === "number") {
          setSnoozeWorkdayHour(s["snooze.workday_start_hour"]);
        }
        setShowAvatars(s["appearance.show_avatars"] !== false);
        if (typeof s["appearance.preview_lines"] === "number") {
          setPreviewLines(Math.max(0, Math.min(3, s["appearance.preview_lines"])));
        }
        setKeyboardEnabled(s["keyboard.enabled"] !== false);
        const density = typeof s["appearance.density"] === "string" ? s["appearance.density"] : "comfortable";
        document.documentElement.dataset.density = density;
        document.documentElement.dataset.reduceMotion =
          s["appearance.reduce_motion"] === true ? "true" : "false";
        if (typeof s["appearance.zoom"] === "number") {
          document.documentElement.style.zoom = `${s["appearance.zoom"]}%`;
        } else {
          document.documentElement.style.zoom = "";
        }
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    refreshSettings();
  }, [refreshSettings, mail.scope, onboarding, settingsOpen]);

  const focusedScope =
    workspace.mode === "split" ? workspace.activePane.scope : mail.scope;
  const focusedFolder = activeFolderOfScope(focusedScope);
  const focusedThreads: ThreadRow[] =
    workspace.mode === "split"
      ? (mail.scopeThreads[
          scopeKeyOf(workspace.activePane.scope, workspace.activePane.filter)
        ] ?? mail.threads)
      : mail.threads;
  const focusedSelectedThrid =
    workspace.mode === "split"
      ? workspace.activePane.selectedThrid
      : mail.selectedThrid;

  const setActiveScope = useCallback(
    (s: ViewScope) => {
      if (workspace.mode === "split") {
        if (s.kind === "calendar") {
          setSplitCalendarOpen(true);
          return;
        }
        setSplitCalendarOpen(false);
        if (isMailScope(s)) {
          workspace.setPaneScope(workspace.activePane.id, s);
          mail.ensureScope(s, workspace.activePane.filter);
        }
        return;
      }
      mail.setScope(s);
      if (isMailScope(s)) {
        workspace.setPaneScope(workspace.activePane.id, s);
      }
    },
    [mail, workspace],
  );

  const selectInFocusedPane = useCallback(
    (thrid: string | null) => {
      workspace.selectInPane(workspace.activePane.id, thrid);
      if (workspace.mode === "normal") {
        mail.select(thrid);
      }
    },
    [mail, workspace],
  );

  const initialSplitDirectionRef = useRef<
    "left" | "right" | "top" | "bottom" | "center" | null
  >(null);
  const [escHintPaneId, setEscHintPaneId] = useState<string | null>(null);
  const escBackTimerRef = useRef<number | null>(null);

  const handleSeedTempPreview = useCallback(() => {
    void ipc
      .seedTempPreview()
      .then(() => {
        setToastNote({ kind: "info", message: "Loaded temporary preview emails" });
        mail.refresh();
      })
      .catch((e) => setBannerFeedback(String(e)));
  }, [mail]);

  const handleClearTempPreview = useCallback(() => {
    void ipc
      .clearTempPreview()
      .then(() => {
        setToastNote({ kind: "info", message: "Cleared temporary preview data" });
        mail.refresh();
      })
      .catch((e) => setBannerFeedback(String(e)));
  }, [mail]);

  const handleOpenSplitPane = useCallback(
    (
      next: { scope: ViewScope; filter?: "all" | "important"; selectedThrid?: string | null },
      refPaneId?: string,
      position: "left" | "right" | "top" | "bottom" | "center" = "right",
    ) => {
      const targetRef = refPaneId ?? workspace.activePane.id;
      if (
        workspace.state.panes.length >= MAX_WORKSPACE_PANES ||
        position === "center"
      ) {
        if (workspace.state.panes.length >= MAX_WORKSPACE_PANES) {
          setToastNote({ kind: "info", message: S.splitMaxToast });
        }
        workspace.replacePane(targetRef, next);
        mail.ensureScope(next.scope, next.filter ?? "all");
        return;
      }
      if (workspace.state.panes.length === 1) {
        initialSplitDirectionRef.current = position;
      }
      const api = dockApiRef.current;
      let id = newPaneId();
      while (
        workspace.state.panes.some((p) => p.id === id) ||
        api?.getPanel(id)
      ) {
        id = newPaneId();
      }
      const nextPane = {
        id,
        scope: isMailScope(next.scope)
          ? next.scope
          : ({ kind: "unified", folder: "inbox" } as const),
        filter: next.filter ?? ("all" as const),
        selectedThrid: next.selectedThrid ?? null,
      };
      const nextPanes = [...workspace.state.panes, nextPane];
      workspace.openPane({ id, ...next });
      mail.ensureScope(next.scope, next.filter ?? "all");
      if (api && !api.getPanel(id)) {
        if (workspace.state.panes.length === 2 && position === "bottom") {
          try {
            applyPresetLayout(api, nextPanes, id);
          } catch {
            // Fall back cleanly if layout resets mid-drag
          }
          return;
        }
        const direction =
          position === "top"
            ? "above"
            : position === "bottom"
              ? "below"
              : position;
        const resolvedRef = api.getPanel(targetRef)?.id ?? api.panels[0]?.id;
        try {
          const panel = api.addPanel({
            id,
            component: "mailbox",
            params: { paneId: id },
            position: resolvedRef
              ? { referencePanel: resolvedRef, direction }
              : undefined,
          });
          panel.group.header.hidden = true;
        } catch {
          try {
            applyPresetLayout(api, nextPanes, id);
          } catch {
            // Ignore transient dockview errors
          }
        }
      }
    },
    [mail, workspace],
  );

  const handleCloseSplitPane = useCallback(
    (paneId: string) => {
      if (workspace.state.panes.length <= 1) return;
      const remaining =
        workspace.state.panes.find((p) => p.id !== paneId) ?? workspace.activePane;
      workspace.closePane(paneId);
      if (workspace.state.panes.length === 2) {
        setSplitCalendarOpen(false);
        initialSplitDirectionRef.current = null;
        savedWorkspaceRef.current = null;
        try {
          localStorage.removeItem(WORKSPACE_STORAGE_KEY);
        } catch {
          // Ignore storage errors
        }
        mail.setScope(remaining.scope);
        mail.setFilter(remaining.filter);
        mail.select(remaining.selectedThrid);
      }
      const panel = dockApiRef.current?.getPanel(paneId);
      panel?.api.close();
    },
    [mail, workspace],
  );

  const handleExitSplit = useCallback(
    (keepPaneId?: string) => {
      const keepId = keepPaneId ?? workspace.activePane.id;
      const kept =
        workspace.state.panes.find((p) => p.id === keepId) ?? workspace.activePane;
      workspace.exitSplit(keepId);
      setSplitCalendarOpen(false);
      initialSplitDirectionRef.current = null;
      savedWorkspaceRef.current = null;
      try {
        localStorage.removeItem(WORKSPACE_STORAGE_KEY);
      } catch {
        // Ignore storage errors
      }
      mail.setScope(kept.scope);
      mail.setFilter(kept.filter);
      mail.select(kept.selectedThrid);
      const api = dockApiRef.current;
      if (api) {
        for (const p of [...api.panels]) {
          if (p.id !== keepId) p.api.close();
        }
      }
    },
    [mail, workspace],
  );

  const handleMovePane = useCallback(
    (paneId: string, direction: "left" | "right" | "above" | "below") => {
      const api = dockApiRef.current;
      const panel = api?.getPanel(paneId);
      if (!api || !panel) return;
      const otherGroup = api.groups.find((g) => g.id !== panel.group.id);
      if (!otherGroup) return;
      const pos =
        direction === "above" ? "top" : direction === "below" ? "bottom" : direction;
      panel.api.moveTo({ group: otherGroup, position: pos });
      panel.group.header.hidden = true;
    },
    [],
  );

  const handleDuplicatePane = useCallback(
    (paneId: string) => {
      const p = workspace.state.panes.find((x) => x.id === paneId);
      if (!p) return;
      handleOpenSplitPane(
        { scope: p.scope, filter: p.filter, selectedThrid: p.selectedThrid },
        paneId,
        "right",
      );
    },
    [handleOpenSplitPane, workspace.state.panes],
  );

  const handleResetLayout = useCallback(() => {
    const api = dockApiRef.current;
    if (!api) return;
    applyPresetLayout(api, workspace.state.panes, workspace.activePane.id);
  }, [workspace.activePane.id, workspace.state.panes]);

  // Selection cursor for j/k: index into the current thread list.
  const cursor = useRef(0);
  useEffect(() => {
    cursor.current = 0;
  }, [focusedScope, workspace.activePane.filter]);

  const currentThreads: ThreadRow[] = focusedThreads;

  const selectAt = useCallback(
    (idx: number) => {
      if (currentThreads.length === 0) return;
      const clamped = Math.max(0, Math.min(idx, currentThreads.length - 1));
      cursor.current = clamped;
      selectInFocusedPane(currentThreads[clamped].thrid);
    },
    [currentThreads, selectInFocusedPane],
  );

  // Opening a thread marks its unread messages read. keyed on the thread
  // identity, so the refresh triggered by 'u' (mark unread) cannot
  // immediately re-mark it read. The latch is set only once the thread's
  // messages have loaded (they arrive after selection), otherwise the
  // first run with an empty list would swallow the auto-read entirely.
  const lastMarkedThrid = useRef<string | null>(null);
  useEffect(() => {
    if (!mail.selectedThrid || lastMarkedThrid.current === mail.selectedThrid)
      return;
    if (mail.messages.length === 0) return; // wait for the thread contents
    lastMarkedThrid.current = mail.selectedThrid;
    mail.messages
      .filter((m) => m.unread)
      .forEach((m) => ipc.markRead(m.id, true).catch(() => {}));
  }, [mail.selectedThrid, mail.messages]);

  /** Applies a read state to every message of the selected thread. */
  const markThreadRead = useCallback(
    (read: boolean) => {
      mail.messages.forEach((m) => ipc.markRead(m.id, read).catch(() => {}));
    },
    [mail.messages],
  );

  const newestOf = useCallback(
    (thrid: string | null): ThreadRow | null => {
      if (!thrid) return null;
      return focusedThreads.find((t) => t.thrid === thrid) ?? null;
    },
    [focusedThreads],
  );

  const openComposer = useCallback((target: ComposerTarget) => {
    setComposer(target);
  }, []);

  const openSettings = useCallback((focus?: SettingsFocusTarget) => {
    if (focus) {
      setSettingsFocusTarget(focus);
    }
    setSettingsOpen(true);
  }, []);

  const closeSettings = useCallback(() => {
    setSettingsOpen(false);
  }, []);

  const archiveThreadById = useCallback(
    (thrid: string) => {
      ipc
        .threadMessages(thrid, mail.activeFolder)
        .then((ms) => Promise.all(ms.map((m) => ipc.archiveMessage(m.id))))
        .then(() => mail.refresh())
        .catch((e) => setBannerFeedback(String(e)));
    },
    [mail],
  );

  const toggleStarThreadById = useCallback(
    (thrid: string, nextStarred?: boolean) => {
      ipc
        .threadMessages(thrid, mail.activeFolder)
        .then((ms) => {
          if (ms.length === 0) return undefined;
          const anyStarred = ms.some((m) => m.starred);
          const desired = nextStarred !== undefined ? nextStarred : !anyStarred;
          if (desired) {
            const target = ms[ms.length - 1]!;
            return ipc.setStarred(target.id, true);
          }
          const starredMsgs = ms.filter((m) => m.starred);
          const targets =
            starredMsgs.length > 0 ? starredMsgs : [ms[ms.length - 1]!];
          return Promise.all(
            targets.map((m) => ipc.setStarred(m.id, false)),
          ).then(() => undefined);
        })
        .then(() => mail.refresh())
        .catch((e) => setBannerFeedback(String(e)));
    },
    [mail],
  );

  const handleSyncNow = useCallback(() => {
    void ipc
      .syncNow()
      .then(() => mail.refresh())
      .catch((e) => setBannerFeedback(String(e)));
  }, [mail]);

  const handleReauthAccount = useCallback(
    (accountId: number) => {
      setBannerFeedback(null);
      void ipc
        .oauthReauthAccount(accountId)
        .then(() => mail.refresh())
        .catch((e) => setBannerFeedback(String(e)));
    },
    [mail],
  );

  const handleDisableAccount = useCallback(
    (accountId: number) => {
      void ipc
        .setAccountEnabled(accountId, false)
        .then(() => mail.refresh())
        .catch((e) => setBannerFeedback(String(e)));
    },
    [mail],
  );

  const confirmRemoveAccount = useCallback(async () => {
    if (!removingAccount) return;
    setRemoveBusy(true);
    try {
      const removedId = removingAccount.id;
      await ipc.removeAccount(removedId, true);
      if (
        (mail.scope.kind === "account" && mail.scope.id === removedId) ||
        (mail.scope.kind === "followups" && mail.scope.accountId === removedId)
      ) {
        mail.setScope({ kind: "unified", folder: "inbox" });
      }
      setRemovingAccount(null);
      mail.refresh();
    } catch (e) {
      setBannerFeedback(String(e));
    } finally {
      setRemoveBusy(false);
    }
  }, [removingAccount, mail]);

  const openThreadContextMenu = useCallback(
    (thrid: string, x: number, y: number) => {
      const thread = mail.threads.find((t) => t.thrid === thrid);
      const isUnread = thread ? thread.unread_count > 0 : mail.messages.some((m) => m.unread);
      const isStarred = thread ? thread.starred : mail.messages.some((m) => m.starred);
      const isMuted = Boolean(thread?.muted);
      const subject = thread?.subject ?? mail.messages[0]?.subject ?? "";
      const senderEmail = thread?.from?.email ?? mail.messages[0]?.from[0]?.email ?? "";
      const loadMsgs = () => ipc.threadMessages(thrid, mail.activeFolder);

      const dedupAddrs = (list: { name?: string | null; email: string }[], exclude: Set<string>) =>
        list.filter((addr, idx, arr) => {
          const low = addr.email.toLowerCase();
          if (exclude.has(low)) return false;
          return arr.findIndex((row) => row.email.toLowerCase() === low) === idx;
        });

      const formatForwardBody = async (
        last: (typeof mail.messages)[number],
        fallbackSubj: string,
      ) => {
        const body = await ipc.messageBody(last.id).catch(() => null);
        const text =
          body?.text?.trim() ||
          (body?.html ? body.html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim() : "") ||
          body?.snippet ||
          last.snippet;
        const fromStr = last.from
          .map((a) => (a.name ? `${a.name} <${a.email}>` : a.email))
          .join(", ");
        const dateStr = last.date ? new Date(last.date).toUTCString() : "";
        const subjStr = last.subject ?? fallbackSubj;
        return `\n\n---------- Forwarded message ---------\nFrom: ${fromStr}\nDate: ${dateStr}\nSubject: ${subjStr}\n\n${text}`;
      };

      const openReplyFromMenu = (mode: "reply" | "replyAll" | "forward") => {
        void loadMsgs()
          .then(async (ms) => {
            const last = ms[ms.length - 1];
            if (!last) return;
            const selfEmail = mail.accounts
              .find((a) => a.id === last.account_id)
              ?.email.toLowerCase();
            if (mode === "forward") {
              const initialBody = await formatForwardBody(last, subject);
              openComposer({
                accountId: last.account_id,
                to: [],
                subject: subject.startsWith("Fwd:") ? subject : `Fwd: ${subject}`,
                initialBody,
                skipAutoStream: true,
              });
              return;
            }
            const selfSet = new Set<string>(selfEmail ? [selfEmail] : []);
            const toRecipients =
              mode === "replyAll"
                ? dedupAddrs([...last.from, ...last.to], selfSet)
                : last.from;
            const finalTo = toRecipients.length > 0 ? toRecipients : last.from;
            const ccExclude = new Set<string>(selfSet);
            for (const a of finalTo) ccExclude.add(a.email.toLowerCase());
            const ccRecipients =
              mode === "replyAll" ? dedupAddrs(last.cc ?? [], ccExclude) : [];
            openComposer({
              accountId: last.account_id,
              to: finalTo,
              cc: ccRecipients,
              subject: subject.startsWith("Re:") ? subject : `Re: ${subject}`,
              inReplyTo: last.message_id ?? null,
              threadId: thrid,
            });
          })
          .catch((e) => setBannerFeedback(String(e)));
      };

      setContextMenu({
        x,
        y,
        testId: "email-context-menu",
        ariaLabel: "Email actions",
        items: [
          {
            id: "reply",
            label: "Reply",
            shortcut: "r",
            onSelect: () => openReplyFromMenu("reply"),
          },
          {
            id: "reply-all",
            label: "Reply all",
            shortcut: "a",
            onSelect: () => openReplyFromMenu("replyAll"),
          },
          {
            id: "forward",
            label: "Forward",
            shortcut: "f",
            onSelect: () => openReplyFromMenu("forward"),
          },
          {
            id: "archive",
            label: S.archive,
            shortcut: "e",
            dividerBefore: true,
            onSelect: () => archiveThreadById(thrid),
          },
          {
            id: "trash",
            label: "Delete (Move to Trash)",
            shortcut: "#",
            danger: true,
            onSelect: () => {
              void ipc
                .trashThread(thrid)
                .then(() => mail.refresh())
                .catch((e) => setBannerFeedback(String(e)));
            },
          },
          {
            id: "toggle-unread",
            label: isUnread ? S.markRead : S.markUnread,
            shortcut: "u",
            onSelect: () => {
              void loadMsgs()
                .then((ms) => Promise.all(ms.map((m) => ipc.markRead(m.id, isUnread))))
                .then(() => mail.refresh())
                .catch((e) => setBannerFeedback(String(e)));
            },
          },
          {
            id: "toggle-star",
            label: isStarred ? "Remove star" : "Star",
            shortcut: "s",
            onSelect: () => toggleStarThreadById(thrid, !isStarred),
          },
          {
            id: "snooze",
            label: S.snoozeAction,
            shortcut: "h",
            onSelect: () => setSnoozeTarget(thrid),
          },
          {
            id: "move-to",
            label: "Move to…",
            submenu: [
              {
                id: "move-archive",
                label: S.folderArchive,
                disabled: mail.activeFolder === "archive",
                onSelect: () => archiveThreadById(thrid),
              },
              {
                id: "move-trash",
                label: S.folderTrash,
                disabled: mail.activeFolder === "trash",
                onSelect: () => {
                  void ipc
                    .trashThread(thrid)
                    .then(() => mail.refresh())
                    .catch((e) => setBannerFeedback(String(e)));
                },
              },
              ...mail.customFolders
                .filter((cf) => !thread || cf.account_id === thread.account_id)
                .map((cf) => ({
                  id: `move-cf-${cf.id}`,
                  label: cf.name,
                  onSelect: () => {
                    void ipc
                      .moveThreadToFolder(thrid, cf.name)
                      .then(() => mail.refresh())
                      .catch((e) => setBannerFeedback(String(e)));
                  },
                })),
            ],
          },
          {
            id: "mute",
            label: isMuted ? "Unmute" : "Mute thread",
            shortcut: "m",
            dividerBefore: true,
            onSelect: () => {
              void ipc
                .setThreadMuted(thrid, !isMuted)
                .then(() => mail.refresh())
                .catch((e) => setBannerFeedback(String(e)));
            },
          },
          {
            id: "spam",
            label: "Report spam",
            shortcut: "!",
            danger: true,
            onSelect: () => {
              void ipc
                .reportSpam(thrid)
                .then(() => mail.refresh())
                .catch((e) => setBannerFeedback(String(e)));
            },
          },
          {
            id: "block-sender",
            label: S.blockSender,
            danger: true,
            disabled: !senderEmail,
            onSelect: () => {
              const accId = thread?.account_id ?? mail.accounts[0]?.id;
              if (accId != null && senderEmail) {
                void ipc
                  .blockSender(accId, senderEmail)
                  .then(() => {
                    setToastNote({ kind: "info", message: `Blocked ${senderEmail}` });
                    mail.refresh();
                  })
                  .catch((e) => setBannerFeedback(String(e)));
              }
            },
          },
          {
            id: "copy-subject",
            label: "Copy subject",
            dividerBefore: true,
            disabled: !subject,
            onSelect: () => {
              if (subject) void navigator.clipboard?.writeText(subject).catch(() => {});
            },
          },
          {
            id: "copy-sender",
            label: "Copy sender address",
            disabled: !senderEmail,
            onSelect: () => {
              if (senderEmail) void navigator.clipboard?.writeText(senderEmail).catch(() => {});
            },
          },
        ],
      });
    },
    [mail, openComposer, archiveThreadById, toggleStarThreadById],
  );

  const openAccountContextMenu = useCallback(
    (acc: AccountSummary, x: number, y: number) => {
      const notifyMode = acc.notify_mode ?? "all";
      const items: ContextMenuEntry[] = [
        {
          id: "acc-sync",
          label: "Sync now",
          onSelect: handleSyncNow,
        },
        {
          id: "acc-appearance",
          label: "Change color & name",
          onSelect: () =>
            openSettings({
              selector: `[data-testid="appearance-account-${acc.id}"]`,
              section: "appearance",
              nonce: Date.now(),
            }),
        },
        {
          id: "acc-notify",
          label: "Notifications",
          submenu: (
            [
              ["all", "All mail"],
              ["important", "Important only"],
              ["muted", "Muted"],
            ] as const
          ).map(([mode, label]) => ({
            id: `acc-notify-${mode}`,
            label,
            checked: notifyMode === mode,
            onSelect: () => {
              void ipc
                .setAccountNotifyMode(acc.id, mode)
                .then(() => mail.refresh())
                .catch((e) => setBannerFeedback(String(e)));
            },
          })),
        },
        {
          id: "acc-settings",
          label: S.editAccountTitle,
          onSelect: () => setEditingAccount(acc),
        },
        ...(acc.auth_type === "oauth"
          ? [
              {
                id: "acc-reauth",
                label: S.oauthSignInAgain,
                onSelect: () => handleReauthAccount(acc.id),
              },
            ]
          : []),
        {
          id: "acc-toggle-enabled",
          label: acc.enabled ? "Disable syncing" : "Enable syncing",
          dividerBefore: true,
          onSelect: () => {
            void ipc
              .setAccountEnabled(acc.id, !acc.enabled)
              .then(() => mail.refresh())
              .catch((e) => setBannerFeedback(String(e)));
          },
        },
        {
          id: "acc-remove",
          label: S.bannerRemove,
          danger: true,
          onSelect: () => setRemovingAccount({ id: acc.id, email: acc.email }),
        },
      ];
      setContextMenu({
        x,
        y,
        testId: "account-context-menu",
        ariaLabel: `Account menu for ${acc.email}`,
        items,
      });
    },
    [handleSyncNow, openSettings, handleReauthAccount, mail],
  );

  const actions = useMemo(
    () => ({
      move: (delta: number) => selectAt(cursor.current + delta),
      open: () => selectAt(cursor.current),
      archive: () => {
        const t = newestOf(focusedSelectedThrid);
        if (t) {
          archiveThreadById(t.thrid);
        }
      },
      toggleUnread: () => {
        if (workspace.mode === "split" && focusedSelectedThrid) {
          void ipc
            .threadMessages(focusedSelectedThrid, focusedFolder)
            .then((ms) => {
              const anyUnread = ms.some((m) => m.unread);
              return Promise.all(ms.map((m) => ipc.markRead(m.id, anyUnread)));
            })
            .then(() => mail.refresh())
            .catch((e) => setBannerFeedback(String(e)));
          return;
        }
        // Gmail-style toggle: unread thread → read; read thread → unread.
        // (markRead(id, read=true) means READ. polarity pinned by test.)
        const anyUnread = mail.messages.some((m) => m.unread);
        markThreadRead(anyUnread);
        // Keep the open-thread effect from re-marking on the refresh below.
        lastMarkedThrid.current = mail.selectedThrid;
        mail.refresh();
      },
      toggleStar: () => {
        const t = newestOf(focusedSelectedThrid);
        if (!t) return;
        toggleStarThreadById(t.thrid);
      },
      compose: () => {
        const scopedId =
          focusedScope.kind === "account"
            ? focusedScope.id
            : focusedScope.kind === "custom_folder"
              ? focusedScope.accountId
              : null;
        const first =
          (scopedId != null
            ? mail.accounts.find((a) => a.id === scopedId)
            : undefined) ?? mail.accounts[0];
        if (first) {
          openComposer({
            accountId: first.id,
            scopedAccountId: scopedId,
            to: [],
            subject: "",
          });
        } else {
          setAdding(true);
        }
      },
      reply: () => {
        const t = newestOf(focusedSelectedThrid);
        if (!t) return;
        const openWithMsgs = (ms: typeof mail.messages) => {
          if (ms.length === 0) return;
          const last = ms[ms.length - 1]!;
          openComposer({
            accountId: last.account_id,
            to: last.from,
            subject: t.subject.startsWith("Re:") ? t.subject : `Re: ${t.subject}`,
            inReplyTo: last.message_id ?? null,
            threadId: t.thrid,
            skipAutoStream: true,
          });
        };
        if (workspace.mode === "split") {
          void ipc
            .threadMessages(t.thrid, focusedFolder)
            .then(openWithMsgs)
            .catch((e) => setBannerFeedback(String(e)));
        } else {
          openWithMsgs(mail.messages);
        }
      },
      replyAll: () => {
        const t = newestOf(focusedSelectedThrid);
        if (!t) return;
        const openWithMsgs = (ms: typeof mail.messages) => {
          if (ms.length === 0) return;
          const last = ms[ms.length - 1]!;
          const selfEmail = mail.accounts
            .find((a) => a.id === last.account_id)
            ?.email.toLowerCase();
          const dedup = (list: typeof last.from, exclude: Set<string>) =>
            list.filter((addr, idx, arr) => {
              const low = addr.email.toLowerCase();
              if (exclude.has(low)) return false;
              return arr.findIndex((x) => x.email.toLowerCase() === low) === idx;
            });
          const selfSet = new Set<string>(selfEmail ? [selfEmail] : []);
          const merged = dedup([...last.from, ...last.to], selfSet);
          const finalTo = merged.length > 0 ? merged : last.from;
          const ccExclude = new Set<string>(selfSet);
          for (const a of finalTo) ccExclude.add(a.email.toLowerCase());
          const ccRecipients = dedup(last.cc ?? [], ccExclude);
          openComposer({
            accountId: last.account_id,
            to: finalTo,
            cc: ccRecipients,
            subject: t.subject.startsWith("Re:") ? t.subject : `Re: ${t.subject}`,
            inReplyTo: last.message_id ?? null,
            threadId: t.thrid,
            skipAutoStream: true,
          });
        };
        if (workspace.mode === "split") {
          void ipc
            .threadMessages(t.thrid, focusedFolder)
            .then(openWithMsgs)
            .catch((e) => setBannerFeedback(String(e)));
        } else {
          openWithMsgs(mail.messages);
        }
      },
      forward: () => {
        const t = newestOf(focusedSelectedThrid);
        if (!t) return;
        const openWithMsgs = (ms: typeof mail.messages) => {
          if (ms.length === 0) return;
          const last = ms[ms.length - 1]!;
          const fromStr = last.from
            .map((a) => (a.name ? `${a.name} <${a.email}>` : a.email))
            .join(", ");
          const dateStr = last.date ? new Date(last.date).toUTCString() : "";
          const subjStr = last.subject ?? t.subject;
          void ipc
            .messageBody(last.id)
            .catch(() => null)
            .then((body) => {
              const text =
                body?.text?.trim() ||
                (body?.html ? body.html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim() : "") ||
                body?.snippet ||
                last.snippet;
              openComposer({
                accountId: last.account_id,
                to: [],
                subject: t.subject.startsWith("Fwd:") ? t.subject : `Fwd: ${t.subject}`,
                initialBody: `\n\n---------- Forwarded message ---------\nFrom: ${fromStr}\nDate: ${dateStr}\nSubject: ${subjStr}\n\n${text}`,
                skipAutoStream: true,
              });
            });
        };
        if (workspace.mode === "split") {
          void ipc
            .threadMessages(t.thrid, focusedFolder)
            .then(openWithMsgs)
            .catch((e) => setBannerFeedback(String(e)));
        } else {
          openWithMsgs(mail.messages);
        }
      },
      deleteThread: () => {
        const t = newestOf(focusedSelectedThrid);
        if (!t) return;
        void ipc
          .trashThread(t.thrid)
          .then(() => mail.refresh())
          .catch((e) => setBannerFeedback(String(e)));
      },
      muteThread: () => {
        const t = newestOf(focusedSelectedThrid);
        if (!t) return;
        void ipc
          .setThreadMuted(t.thrid, !t.muted)
          .then(() => mail.refresh())
          .catch((e) => setBannerFeedback(String(e)));
      },
      markSpam: () => {
        const t = newestOf(focusedSelectedThrid);
        if (!t) return;
        void ipc
          .reportSpam(t.thrid)
          .then(() => mail.refresh())
          .catch((e) => setBannerFeedback(String(e)));
      },
      snooze: () => {
        if (focusedSelectedThrid) setSnoozeTarget(focusedSelectedThrid);
      },
      focusSearch: () => {
        topSearchRef.current?.focus("email");
      },
      toggleOverlay: () => setOverlay((v) => !v),
      togglePalette: () => {
        topSearchRef.current?.focus("commands");
      },
      accountSlot: (n: number) => {
        const acc = mail.accounts[n - 1];
        if (acc) setActiveScope({ kind: "account", id: acc.id });
      },
      escape: () => {
        setContextMenu(null);
        setOverlay(false);
        if (workspace.mode === "split" && workspace.activePane.selectedThrid !== null) {
          const activeId = workspace.activePane.id;
          if (escHintPaneId === activeId) {
            if (escBackTimerRef.current !== null) {
              window.clearTimeout(escBackTimerRef.current);
              escBackTimerRef.current = null;
            }
            setEscHintPaneId(null);
            setToastNote(null);
            selectInFocusedPane(null);
          } else {
            if (escBackTimerRef.current !== null) {
              window.clearTimeout(escBackTimerRef.current);
            }
            setEscHintPaneId(activeId);
            setToastNote({
              kind: "info",
              message: "Press Escape again to go back to the email list",
            });
            escBackTimerRef.current = window.setTimeout(() => {
              escBackTimerRef.current = null;
              setEscHintPaneId((cur) => (cur === activeId ? null : cur));
            }, 2500);
          }
        }
      },
    }),
    [
      mail.accounts,
      mail.selectedThrid,
      mail.messages,
      mail,
      focusedFolder,
      focusedScope,
      focusedSelectedThrid,
      setActiveScope,
      workspace.mode,
      workspace.activePane.id,
      workspace.activePane.selectedThrid,
      escHintPaneId,
      selectInFocusedPane,
      selectAt,
      markThreadRead,
      openComposer,
      newestOf,
      archiveThreadById,
      toggleStarThreadById,
    ],
  );
  const modalOpen =
    overlay ||
    adding ||
    editingAccount !== null ||
    removingAccount !== null ||
    quitPendingCount !== null ||
    contextMenu !== null ||
    snoozeTarget !== null ||
    onboarding ||
    composer !== null ||
    settingsOpen;
  useKeyboard(actions, !modalOpen && keyboardEnabled, keymap);

  useEffect(() => {
    const onResize = () => {
      if (window.innerWidth > 0 && window.innerWidth < 1100) {
        setFoldersCollapsed(true);
      }
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  useEffect(() => {
    if (!toastNote) return;
    const t = window.setTimeout(() => setToastNote(null), 5000);
    return () => window.clearTimeout(t);
  }, [toastNote]);

  useEffect(() => {
    const unsubs = [
      listen<{ kind?: string; message?: string; draft_id?: number; thrid?: string }>(
        "toast",
        (ev) => {
          const p = ev.payload;
          if (!p?.message) return;
          if (p.draft_id != null && p.kind === "sent") {
            setUndoSend((prev) => (prev?.draftId === p.draft_id ? null : prev));
          }
          setToastNote({ kind: p.kind ?? "info", message: p.message, thrid: p.thrid });
        },
      ),
      listen<number>("quit-with-pending-sends", (ev) => {
        setQuitPendingCount(typeof ev.payload === "number" ? ev.payload : 1);
      }),
    ].map((p) => p.catch(() => null));
    return () =>
      unsubs.forEach((u) =>
        u.then((f) => void Promise.resolve(f?.()).catch(() => {})),
      );
  }, []);

  useEffect(() => {
    const onGlobalKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName?.toLowerCase();
      const editable =
        tag === "input" ||
        tag === "textarea" ||
        tag === "select" ||
        Boolean(target?.isContentEditable);
      if (e.ctrlKey && !e.altKey && !e.metaKey && e.key === "0") {
        e.preventDefault();
        setActiveScope({ kind: "unified", folder: "inbox" });
        return;
      }
      if (e.ctrlKey && !e.altKey && !e.metaKey && (e.key === "\\" || e.key === "|") && !modalOpen) {
        e.preventDefault();
        handleOpenSplitPane(
          { scope: workspace.activePane.scope, filter: workspace.activePane.filter },
          workspace.activePane.id,
          e.shiftKey ? "bottom" : "right",
        );
        return;
      }
      if (
        e.ctrlKey &&
        !e.altKey &&
        !e.metaKey &&
        e.key.toLowerCase() === "w" &&
        workspace.mode === "split" &&
        !modalOpen
      ) {
        e.preventDefault();
        handleCloseSplitPane(workspace.activePane.id);
        return;
      }
      if (e.ctrlKey && e.altKey && !e.metaKey && e.key >= "1" && e.key <= "5" && workspace.mode === "split") {
        e.preventDefault();
        workspace.focusSlot(Number(e.key) - 1);
        return;
      }
      if (e.altKey && !e.ctrlKey && !e.metaKey && workspace.mode === "split" && !editable && !modalOpen) {
        const low = e.key.toLowerCase();
        if (low === "a") {
          e.preventDefault();
          setAccountMenuSignal({ paneId: workspace.activePane.id, nonce: Date.now() });
          return;
        }
        if (low === "f") {
          e.preventDefault();
          setFolderMenuSignal({ paneId: workspace.activePane.id, nonce: Date.now() });
          return;
        }
      }
      if (e.key === "F6" && e.ctrlKey && !modalOpen && quitPendingCount === null) {
        e.preventDefault();
        workspace.focusNext(e.shiftKey ? -1 : 1);
        return;
      }
      if (e.key === "F6" && !modalOpen && quitPendingCount === null) {
        e.preventDefault();
        const selectors = [
          '[data-testid="account-rail"] button, [data-testid="account-rail"] [tabindex]',
          '[data-testid="account-pane"] button.nav-item',
          '[data-testid="message-list"] [tabindex], [data-testid="message-list"] button',
          '[data-testid="reader"] button, [data-testid="reader"] [tabindex]',
        ];
        const regions = selectors
          .map((s) => document.querySelector<HTMLElement>(s))
          .filter((el): el is HTMLElement => el !== null);
        if (regions.length === 0) return;
        const curIdx = regions.findIndex((el) => {
          const pane = el.closest("nav, div.pane-list, div.pane-reader");
          return pane != null && document.activeElement != null && pane.contains(document.activeElement);
        });
        const dir = e.shiftKey ? -1 : 1;
        const nextIdx =
          curIdx === -1 ? 0 : (curIdx + dir + regions.length) % regions.length;
        regions[nextIdx]?.focus();
        return;
      }
      if (
        !editable &&
        !e.ctrlKey &&
        !e.altKey &&
        !e.metaKey &&
        e.key === "[" &&
        !modalOpen &&
        quitPendingCount === null
      ) {
        e.preventDefault();
        setFoldersCollapsed((c) => !c);
      }
    };
    window.addEventListener("keydown", onGlobalKey);
    return () => window.removeEventListener("keydown", onGlobalKey);
  }, [
    handleCloseSplitPane,
    handleOpenSplitPane,
    modalOpen,
    quitPendingCount,
    setActiveScope,
    workspace,
  ]);

  const commands: PaletteCommand[] = useMemo(
    () => [
      {
        id: "unified",
        label: S.cmdUnified,
        hint: "View",
        run: () => mail.setScope({ kind: "unified" }),
      },
      ...mail.accounts.map((a, i) => ({
        id: `account-${a.id}`,
        label: S.cmdAccount(i + 1, a.display_name ?? a.email),
        hint: i < 9 ? `Ctrl+${i + 1}` : undefined,
        run: () => mail.setScope({ kind: "account", id: a.id }),
      })),
      {
        id: "followups",
        label: S.followups,
        hint: "View",
        run: () => mail.setScope({ kind: "followups" }),
      },
      {
        id: "cleanup",
        label: S.cleanup,
        hint: "View",
        run: () => mail.setScope({ kind: "cleanup" }),
      },
      {
        id: "settings",
        label: S.settings,
        hint: "Modal",
        run: () => openSettings(),
      },
      { id: "sync", label: S.cmdSync, hint: "Sync", run: handleSyncNow },
      { id: "add", label: S.addAccount, hint: "Account", run: () => setAdding(true) },
      {
        id: "compose",
        label: S.compose,
        hint: "C",
        run: actions.compose,
      },
    ],
    [mail, openSettings, handleSyncNow, actions.compose],
  );

  const onMarkRead = useCallback(
    (m: { id: number; unread: boolean }) => {
      ipc
        .markRead(m.id, m.unread)
        .then(() => mail.refresh())
        .catch((e) => setBannerFeedback(String(e)));
    },
    [mail],
  );

  const openFollowUp = useCallback(
    (row: { account_id: number; to: { email: string } | null; subject: string; thrid: string }) => {
      openComposer({
        accountId: row.account_id,
        to: row.to ? [row.to] : [],
        subject: row.subject.startsWith("Re:") ? row.subject : `Re: ${row.subject}`,
        threadId: row.thrid,
      });
    },
    [openComposer],
  );

  const openAiReply = useCallback(
    (threadId: string, instruction: string) => {
      const last = mail.messages[mail.messages.length - 1];
      const t = newestOf(threadId);
      if (!last) return;
      openComposer({
        accountId: last.account_id,
        to: last.from,
        subject: t && !t.subject.startsWith("Re:") ? `Re: ${t.subject}` : (t?.subject ?? ""),
        threadId,
        initialBody: "",
        instruction,
      });
    },
    [mail.messages, newestOf, openComposer],
  );

  const isFolderScope =
    focusedScope.kind === "unified" ||
    focusedScope.kind === "account" ||
    focusedScope.kind === "custom_folder";
  const activeAccountId =
    focusedScope.kind === "account"
      ? focusedScope.id
      : focusedScope.kind === "custom_folder"
        ? focusedScope.accountId
        : undefined;
  const activeAccount =
    activeAccountId != null
      ? mail.accounts.find((a) => a.id === activeAccountId)
      : undefined;

  const handleSelectThread = useCallback(
    (thrid: string) => {
      const idx = focusedThreads.findIndex((t) => t.thrid === thrid);
      if (idx >= 0) cursor.current = idx;
      selectInFocusedPane(thrid);
    },
    [focusedThreads, selectInFocusedPane],
  );
  void handleSelectThread;
  const handleOpenAdding = useCallback(() => setAdding(true), []);
  const handleOpenShortcuts = useCallback(() => setOverlay(true), []);
  const handleRefreshMail = useCallback(() => mail.refresh(), [mail]);
  const handleOpenCommands = useCallback(() => topSearchRef.current?.focus("commands"), []);
  const handleOpenAiSettings = useCallback(
    () =>
      openSettings({
        selector: '[data-testid="ai-chatgpt-row"]',
        section: "ai",
        nonce: Date.now(),
      }),
    [openSettings],
  );
  const handleUndoExpire = useCallback(() => setUndoSend(null), []);
  const handleUndoCancel = useCallback(() => {
    if (!undoSend) return;
    const snap = undoSend.snapshot;
    const id = undoSend.draftId;
    setUndoSend(null);
    void ipc
      .cancelSend(id)
      .then((canceled) => {
        if (canceled) {
          openComposer({ ...snap, draftId: id, skipAutoStream: true });
        } else {
          setToastNote({ kind: "info", message: "Email already sent." });
        }
        mail.refresh();
      })
      .catch((e) => setBannerFeedback(String(e)));
  }, [undoSend, openComposer, mail]);

  const searchContext: SearchViewContext = useMemo(
    () => ({
      inAllView: !isFolderScope,
      folder: focusedFolder,
      accountId: focusedScope.kind === "account" ? focusedScope.id : null,
      accountEmail: activeAccount?.email ?? null,
    }),
    [isFolderScope, focusedFolder, focusedScope, activeAccount?.email],
  );

  const handleSnoozeOpen = useCallback(
    (thrid?: string) => {
      const target = thrid ?? focusedSelectedThrid;
      if (target) setSnoozeTarget(target);
    },
    [focusedSelectedThrid],
  );

  const handleConfirmSnooze = useCallback(
    (snoozedUntilMs: number, returnOnReply: boolean) => {
      const target = snoozeTarget;
      if (!target) return;
      setSnoozeTarget(null);
      setSnoozeReturnOnReply(returnOnReply);
      void ipc.setSetting("snooze.return_on_reply", returnOnReply).catch(() => {});
      void ipc
        .snoozeThread(target, snoozedUntilMs, returnOnReply)
        .then(() => {
          mail.refresh();
          setToastNote({
            kind: "info",
            message: S.snoozeUntilLabel(formatParsedTime(snoozedUntilMs)),
            undoLabel: S.undoSendCancel,
            onUndo: () => {
              void ipc
                .unsnoozeThread(target)
                .then(() => {
                  setToastNote(null);
                  mail.refresh();
                })
                .catch((e) => setBannerFeedback(String(e)));
            },
          });
        })
        .catch((e) => setBannerFeedback(String(e)));
    },
    [mail, snoozeTarget],
  );

  const handleUnsnoozeThread = useCallback(
    (thrid: string) => {
      void ipc
        .unsnoozeThread(thrid)
        .then(() => mail.refresh())
        .catch((e) => setBannerFeedback(String(e)));
    },
    [mail],
  );

  const handleDismissSnoozeChip = useCallback(
    (thrid: string) => {
      void ipc
        .dismissSnoozeChip(thrid)
        .then(() => mail.refresh())
        .catch(() => {});
    },
    [mail],
  );

  const handleBlockSender = useCallback(
    (accId: number, email: string) => {
      void ipc
        .blockSender(accId, email)
        .then(() => {
          setToastNote({ kind: "info", message: `Blocked ${email}` });
          mail.refresh();
        })
        .catch((e) => setBannerFeedback(String(e)));
    },
    [mail],
  );

  const dockContextValue: DockShellContextValue = useMemo(
    () => ({
      workspace: workspace.state,
      mode: workspace.mode,
      normalScope: mail.scope,
      accounts: mail.accounts,
      statuses: mail.statuses,
      threads: mail.threads,
      scopeThreads: mail.scopeThreads,
      localDrafts: mail.localDrafts,
      folderCounts: mail.folderCounts,
      folderCountsByAccount: mail.folderCountsByAccount,
      customFolders: mail.customFolders,
      customFoldersByAccount: mail.customFoldersByAccount,
      loading: mail.loading,
      msgTick: mail.msgTick,
      aiEnabled,
      foldersCollapsed,
      bannerFeedback,
      accountMenuSignal,
      folderMenuSignal,
      escHintPaneId,
      listWidth,
      onListWidthChange: handleListWidthChange,
      onDragStateChange: setDraggingSplitter,
      onEnsureScope: mail.ensureScope,
      onDismissBanner: () => setBannerFeedback(null),
      onFocusPane: workspace.focusPane,
      onSetPaneScope: (paneId, s) => {
        if (workspace.mode === "normal") {
          mail.setScope(s);
        }
        if (isMailScope(s)) {
          const targetPane = workspace.state.panes.find((p) => p.id === paneId);
          workspace.setPaneScope(paneId, s);
          mail.ensureScope(s, targetPane?.filter ?? workspace.activePane.filter);
        }
      },
      onSetPaneFilter: (paneId, f) => {
        if (workspace.mode === "normal") mail.setFilter(f);
        workspace.setPaneFilter(paneId, f);
      },
      onSelectThreadInPane: (paneId, thrid) => {
        workspace.selectInPane(paneId, thrid);
        if (workspace.mode === "normal") mail.select(thrid);
      },
      onToggleFolders: () => setFoldersCollapsed((c) => !c),
      onSyncNow: handleSyncNow,
      onReauthAccount: handleReauthAccount,
      onEditAccount: (acc) => setEditingAccount(acc),
      onDisableAccount: handleDisableAccount,
      onRemoveAccount: (id, email) => setRemovingAccount({ id, email }),
      onAddAccount: handleOpenAdding,
      onSeedTempPreview: handleSeedTempPreview,
      onOpenShortcuts: handleOpenShortcuts,
      onOpenPalette: handleOpenCommands,
      onOpenAiSettings: handleOpenAiSettings,
      onOpenComposer: openComposer,
      onOpenFollowUp: openFollowUp,
      onOpenAiReply: openAiReply,
      onReply: actions.reply,
      onArchiveThread: (thrid) => {
        if (thrid) archiveThreadById(thrid);
        else actions.archive();
      },
      onToggleStarThread: (thrid, next) => {
        if (thrid) toggleStarThreadById(thrid, next);
        else actions.toggleStar();
      },
      onSnoozeThread: handleSnoozeOpen,
      onUnsnoozeThread: handleUnsnoozeThread,
      onDismissSnoozeChip: handleDismissSnoozeChip,
      onBlockSender: handleBlockSender,
      showAvatars,
      previewLines,
      onMarkRead,
      onRefresh: handleRefreshMail,
      onCompose: actions.compose,
      onFocusSearch: actions.focusSearch,
      onContextMenuThread: openThreadContextMenu,
      onMovePane: handleMovePane,
      onDuplicatePane: handleDuplicatePane,
      onExitSplit: handleExitSplit,
      onResetLayout: handleResetLayout,
      onClosePane: handleCloseSplitPane,
    }),
    [
      accountMenuSignal,
      actions.archive,
      actions.compose,
      actions.focusSearch,
      actions.reply,
      actions.toggleStar,
      aiEnabled,
      archiveThreadById,
      bannerFeedback,
      escHintPaneId,
      folderMenuSignal,
      foldersCollapsed,
      handleCloseSplitPane,
      handleDisableAccount,
      handleDuplicatePane,
      handleExitSplit,
      handleMovePane,
      handleOpenAdding,
      handleOpenAiSettings,
      handleOpenCommands,
      handleOpenShortcuts,
      handleReauthAccount,
      handleRefreshMail,
      handleResetLayout,
      handleSeedTempPreview,
      handleSyncNow,
      handleBlockSender,
      handleDismissSnoozeChip,
      handleSnoozeOpen,
      handleUnsnoozeThread,
      handleListWidthChange,
      listWidth,
      mail,
      onMarkRead,
      openAiReply,
      openComposer,
      openFollowUp,
      openThreadContextMenu,
      previewLines,
      showAvatars,
      toggleStarThreadById,
      workspace,
    ],
  );

  const showCalendar =
    (workspace.mode === "normal" && mail.scope.kind === "calendar") ||
    (workspace.mode === "split" && splitCalendarOpen);

  return (
    <div
      className={`app-shell${draggingSplitter ? " is-resizing" : ""}`}
      data-testid="main-app"
      style={
        {
          "--rail-width": `${railWidth}px`,
          "--list-width": `${listWidth}px`,
        } as React.CSSProperties
      }
    >
      <div style={{ display: "flex", minHeight: 0 }}>
        <AccountRail
          accounts={mail.accounts}
          statuses={mail.statuses}
          scope={workspace.mode === "split" ? focusedScope : mail.scope}
          settingsOpen={settingsOpen}
          onScope={setActiveScope}
          onAddAccount={() => setAdding(true)}
          onOpenSettings={() => openSettings()}
          onContextMenuAccount={openAccountContextMenu}
        />
        {workspace.mode !== "split" && mail.scope.kind !== "calendar" && !foldersCollapsed && (
          <>
            <AccountPane
              accounts={mail.accounts}
              statuses={mail.statuses}
              scope={mail.scope}
              folderCounts={mail.folderCounts}
              customFolders={mail.customFolders}
              onToggleCollapse={() => setFoldersCollapsed(true)}
              settingsOpen={settingsOpen}
              onScope={setActiveScope}
              onOpenSettings={() => openSettings()}
              onCompose={actions.compose}
              onAddAccount={() => setAdding(true)}
              onClearTempPreview={handleClearTempPreview}
              onOpenShortcuts={() => setOverlay(true)}
            />
            <Splitter
              label="Resize accounts sidebar"
              value={railWidth}
              min={MIN_RAIL_WIDTH}
              max={MAX_RAIL_WIDTH}
              defaultValue={DEFAULT_RAIL_WIDTH}
              className="pane-resizer--rail"
              testId="resizer-rail"
              onChange={handleRailWidthChange}
              onDragStateChange={setDraggingSplitter}
            />
          </>
        )}
      </div>
      <div className="main-workbench">
        <TopSearchBar
          ref={topSearchRef}
          commands={commands}
          accounts={mail.accounts}
          alsoServer={alsoServer}
          searchContext={searchContext}
          onPickEmail={(hit) => {
            const rawRole = hit.folder_role ?? "inbox";
            const hitFolder: FolderRole =
              rawRole === "all"
                ? "inbox"
                : rawRole === ("spam" as unknown)
                  ? "junk"
                  : rawRole;
            if (focusedScope.kind === "account" && focusedScope.id === hit.account_id) {
              if (focusedFolder !== hitFolder) {
                setActiveScope({
                  kind: "account",
                  id: hit.account_id,
                  folder: hitFolder,
                });
              }
            } else if (
              focusedScope.kind !== "unified" ||
              focusedFolder !== hitFolder
            ) {
              setActiveScope({ kind: "unified", folder: hitFolder });
            }
            selectInFocusedPane(hit.thrid ?? `__msg-${hit.message_id}`);
          }}
          onRouteSetting={(entry) => {
            openSettings({
              selector: entry.focusSelector,
              section: entry.section,
              expandDisclosure: entry.expandDisclosure,
              nonce: Date.now(),
            });
          }}
          onSelectAccount={(accountId) => {
            setActiveScope({ kind: "account", id: accountId });
          }}
        />
        {workspace.mode === "split" && (
          <GlobalBar
            paneCount={workspace.state.panes.length}
            calendarOpen={splitCalendarOpen}
            onCompose={actions.compose}
            onFocusSearch={actions.focusSearch}
            onResetLayout={handleResetLayout}
            onToggleCalendar={() => setSplitCalendarOpen((v) => !v)}
            onOpenSettings={() => openSettings()}
            onExitSplit={() => handleExitSplit()}
          />
        )}
        {showCalendar ? (
          <CalendarView />
        ) : workspace.mode === "split" ? (
          <DockShell
            contextValue={dockContextValue}
            apiRef={dockApiRef}
            savedDockLayout={savedWorkspaceRef.current?.dock ?? null}
            initialSplitDirectionRef={initialSplitDirectionRef}
            onOpenDroppedPane={handleOpenSplitPane}
            onToast={(message) => setToastNote({ kind: "info", message })}
          />
        ) : (
          <NormalSplitWorkspace
            contextValue={dockContextValue}
            onOpenDroppedPane={handleOpenSplitPane}
          />
        )}
      </div>
      <ShortcutsOverlay open={overlay} onClose={() => setOverlay(false)} scheme={keymap} />
      <AddAccountDialog
        open={adding || Boolean(editingAccount)}
        editAccount={editingAccount}
        onClose={() => {
          setAdding(false);
          setEditingAccount(null);
        }}
        onAdded={() => {
          void ipc.syncNow().catch(() => {});
          mail.refresh();
        }}
      />
      <Dialog
        open={Boolean(removingAccount)}
        onOpenChange={(_, d) => !d.open && !removeBusy && setRemovingAccount(null)}
      >
        <DialogSurface backdrop={{ className: "dialog-blur-backdrop" }}>
          <DialogBody data-testid="remove-account-dialog">
            <DialogTitle>{S.removeAccountTitle}</DialogTitle>
            <DialogContent>
              <Text size={300}>
                {removingAccount ? S.removeAccountBody(removingAccount.email) : ""}
              </Text>
            </DialogContent>
            <DialogActions>
              <button
                type="button"
                className="link-button"
                disabled={removeBusy}
                onClick={() => setRemovingAccount(null)}
              >
                {S.cancel}
              </button>
              <button
                type="button"
                className="primary-button"
                data-testid="confirm-remove-account"
                disabled={removeBusy}
                onClick={() => void confirmRemoveAccount()}
              >
                {S.bannerRemove}
              </button>
            </DialogActions>
          </DialogBody>
        </DialogSurface>
      </Dialog>
      {composer && (
        <div className="overlay dialog-blur-backdrop">
          <Composer
            target={composer}
            onClose={() => setComposer(null)}
            onSent={(queued, snapshot) => {
              mail.refresh();
              if (queued?.queued && snapshot) {
                const targetLabel =
                  snapshot.to[0]?.email || snapshot.subject || "recipient";
                if (snapshot.sendAfter) {
                  setToastNote({
                    kind: "info",
                    message: `Scheduled for ${formatParsedTime(snapshot.sendAfter)}`,
                    undoLabel: S.unscheduleSend,
                    onUndo: () => {
                      void ipc
                        .cancelSend(queued.draft_id)
                        .then(() => {
                          setToastNote(null);
                          mail.refresh();
                        })
                        .catch((e) => setBannerFeedback(String(e)));
                    },
                  });
                } else {
                  setUndoSend({
                    draftId: queued.draft_id,
                    sendAfter: queued.send_after,
                    target: targetLabel,
                    snapshot,
                  });
                }
              }
            }}
            onManageAiUsage={() => {
              setComposer(null);
              openSettings({
                selector: aiEnabled
                  ? '[data-testid="ai-routing-card"]'
                  : '[data-testid="ai-master-switch"]',
                section: "ai",
                nonce: Date.now(),
              });
            }}
          />
        </div>
      )}
      {undoSend && (
        <UndoSendToast
          sendAfter={undoSend.sendAfter}
          target={undoSend.target}
          onCancel={handleUndoCancel}
          onExpire={handleUndoExpire}
        />
      )}
      {snoozeTarget && (
        <div
          className="overlay dialog-blur-backdrop"
          onClick={() => setSnoozeTarget(null)}
        >
          <SnoozePicker
            open
            defaultReturnOnReply={snoozeReturnOnReply}
            workdayStartHour={snoozeWorkdayHour}
            onConfirm={handleConfirmSnooze}
            onClose={() => setSnoozeTarget(null)}
          />
        </div>
      )}
      {!undoSend && toastNote && (
        <div className="undo-toast-dock" role="status" data-testid="app-toast">
          <div className={`ui-toast${toastNote.kind === "error" ? " ui-toast--danger" : ""}`}>
            <span className="ui-toast__text">{toastNote.message}</span>
            <div className="ui-toast__actions">
              {toastNote.onUndo && toastNote.undoLabel && (
                <button
                  type="button"
                  className="link-button"
                  data-testid="toast-undo-btn"
                  onClick={toastNote.onUndo}
                >
                  {toastNote.undoLabel}
                </button>
              )}
              {toastNote.thrid && (
                <button
                  type="button"
                  className="link-button"
                  onClick={() => {
                    mail.setScope({ kind: "unified", folder: "inbox" });
                    mail.select(toastNote.thrid!);
                    setToastNote(null);
                  }}
                >
                  Open
                </button>
              )}
              <button type="button" className="link-button" onClick={() => setToastNote(null)}>
                Dismiss
              </button>
            </div>
          </div>
        </div>
      )}
      <Dialog
        open={quitPendingCount !== null}
        onOpenChange={(_, data) => {
          if (!data.open && !quitBusy) setQuitPendingCount(null);
        }}
      >
        <DialogSurface>
          <DialogBody>
            <DialogTitle>{S.quitPendingTitle}</DialogTitle>
            <DialogContent>
              {quitPendingCount != null ? S.quitPendingBody(quitPendingCount) : ""}
            </DialogContent>
            <DialogActions>
              <Button
                appearance="secondary"
                disabled={quitBusy}
                onClick={() => setQuitPendingCount(null)}
              >
                {S.cancel}
              </Button>
              <Button
                appearance="secondary"
                disabled={quitBusy}
                data-testid="quit-discard-btn"
                onClick={() => {
                  setQuitBusy(true);
                  void ipc
                    .flushPendingSends(true)
                    .then(() => ipc.forceQuitApp())
                    .finally(() => {
                      setQuitBusy(false);
                      setQuitPendingCount(null);
                    });
                }}
              >
                {S.quitDiscard}
              </Button>
              <Button
                appearance="primary"
                disabled={quitBusy}
                data-testid="quit-send-now-btn"
                onClick={() => {
                  setQuitBusy(true);
                  void ipc
                    .flushPendingSends(false)
                    .then(() => ipc.forceQuitApp())
                    .finally(() => {
                      setQuitBusy(false);
                      setQuitPendingCount(null);
                    });
                }}
              >
                {S.quitSendNow}
              </Button>
            </DialogActions>
          </DialogBody>
        </DialogSurface>
      </Dialog>
      <SettingsView
        open={settingsOpen}
        onClose={closeSettings}
        focusTarget={settingsFocusTarget}
        onClearFocusTarget={() => setSettingsFocusTarget(null)}
      />
      <OnboardingDialog
        open={onboarding}
        onFinish={() => setOnboarding(false)}
        onAddAccount={() => setAdding(true)}
      />
      {contextMenu && (
        <ContextMenu
          open
          x={contextMenu.x}
          y={contextMenu.y}
          items={contextMenu.items}
          testId={contextMenu.testId}
          ariaLabel={contextMenu.ariaLabel}
          onClose={() => setContextMenu(null)}
        />
      )}
    </div>
  );
}
