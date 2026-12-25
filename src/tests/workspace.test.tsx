/**
 * L1: Phase C split-view workspace tests (reducer, 5-pane cap, presets,
 * split mode hiding rail + folder pane, closing to 1 restores normal mode,
 * dropdown changes only that pane).
 */
import { StrictMode } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  MAX_WORKSPACE_PANES,
  initialWorkspaceState,
  workspaceReducer,
} from "../main/workspace/useWorkspace";
import { MainApp } from "../main/MainApp";
import { presetStepsForCount } from "../main/workspace/layoutPresets";
import { MIME_ACCOUNT } from "../main/workspace/DockShell";
import { PaneHeader } from "../main/workspace/PaneHeader";
import { accounts, message, thread } from "./fixtures";

afterEach(() => {
  localStorage.clear();
  clearMocks();
  cleanup();
});

describe("workspaceReducer (FR-39)", () => {
  it("opens panes up to the 5-pane cap, focuses new panes, and returns to normal mode at 1", () => {
    let s = initialWorkspaceState();
    expect(s.panes).toHaveLength(1);
    expect(s.activePaneId).toBe("pane-1");

    for (let i = 2; i <= MAX_WORKSPACE_PANES; i++) {
      s = workspaceReducer(s, {
        type: "open",
        pane: { id: `pane-${i}`, scope: { kind: "account", id: i, folder: "inbox" } },
      });
    }
    expect(s.panes).toHaveLength(5);
    expect(s.activePaneId).toBe("pane-5");

    // Opening a 6th pane is ignored at cap
    const atCap = workspaceReducer(s, {
      type: "open",
      pane: { id: "pane-6", scope: { kind: "unified", folder: "sent" } },
    });
    expect(atCap.panes).toHaveLength(5);

    // Replace target pane's mailbox at cap
    const replaced = workspaceReducer(atCap, {
      type: "replace",
      paneId: "pane-2",
      next: { scope: { kind: "unified", folder: "archive" } },
    });
    expect(replaced.panes.find((p) => p.id === "pane-2")?.scope).toEqual({
      kind: "unified",
      folder: "archive",
    });

    // Closing down to 1 leaves pane-1 and cannot close the last pane
    let cur = replaced;
    for (const id of ["pane-5", "pane-4", "pane-3", "pane-2"]) {
      cur = workspaceReducer(cur, { type: "close", paneId: id });
    }
    expect(cur.panes).toHaveLength(1);
    const stillOne = workspaceReducer(cur, { type: "close", paneId: cur.panes[0]!.id });
    expect(stillOne.panes).toHaveLength(1);
  });

  it("focusNext cycles across panes and exitSplit preserves the focused pane", () => {
    let s = initialWorkspaceState();
    s = workspaceReducer(s, {
      type: "open",
      pane: { id: "pane-2", scope: { kind: "unified", folder: "sent" } },
    });
    s = workspaceReducer(s, {
      type: "open",
      pane: { id: "pane-3", scope: { kind: "unified", folder: "drafts" } },
    });
    expect(s.activePaneId).toBe("pane-3");
    s = workspaceReducer(s, { type: "focusNext", delta: 1 });
    expect(s.activePaneId).toBe("pane-1");
    s = workspaceReducer(s, { type: "focusNext", delta: -1 });
    expect(s.activePaneId).toBe("pane-3");

    const exited = workspaceReducer(s, { type: "exitSplit" });
    expect(exited.panes).toHaveLength(1);
    expect(exited.panes[0]!.scope).toEqual({ kind: "unified", folder: "drafts" });
  });
});

describe("layoutPresets (C0b)", () => {
  it("3 panes = 2 on top + 1 wide below; 5 panes = 2 on top + 3 below", () => {
    expect(presetStepsForCount(3)).toEqual([
      { paneIndex: 0 },
      { paneIndex: 2, referenceIndex: 0, direction: "below" },
      { paneIndex: 1, referenceIndex: 0, direction: "right" },
    ]);
    expect(presetStepsForCount(5)).toEqual([
      { paneIndex: 0 },
      { paneIndex: 2, referenceIndex: 0, direction: "below" },
      { paneIndex: 1, referenceIndex: 0, direction: "right" },
      { paneIndex: 3, referenceIndex: 2, direction: "right" },
      { paneIndex: 4, referenceIndex: 3, direction: "right" },
    ]);
  });
});

describe("PaneHeader dropdowns & MainApp split mode", () => {
  it("PaneHeader Account and Folder dropdowns invoke callbacks for that pane only", () => {
    let selectedAcc: number | null = null;
    let selectedFolder: string | null = null;
    const { getByTestId, getByText } = render(
      <PaneHeader
        paneId="pane-2"
        paneWidth={480}
        focused
        accounts={accounts}
        scope={{ kind: "unified", folder: "inbox" }}
        filter="all"
        folderCounts={[]}
        customFolders={[]}
        searchValue=""
        accountMenuSignal={0}
        folderMenuSignal={0}
        onChangeSearch={() => {}}
        onSelectAccount={(id) => (selectedAcc = id)}
        onSelectFolder={(f) => (selectedFolder = f)}
        onSelectCustomFolder={() => {}}
        onMovePane={() => {}}
        onDuplicate={() => {}}
        onExitSplit={() => {}}
        onResetLayout={() => {}}
        onClose={() => {}}
      />,
    );

    fireEvent.click(getByTestId("pane-account-dropdown"));
    fireEvent.click(getByText("Demo Account"));
    expect(selectedAcc).toBe(1);

    fireEvent.click(getByTestId("pane-folder-dropdown"));
    fireEvent.click(getByText("Archive"));
    expect(selectedFolder).toBe("archive");
  });

  it("Ctrl+\\ enters split mode, hides rail + folder pane, and Exit split restores normal mode", async () => {
    mockIPC((cmd) => {
      switch (cmd) {
        case "list_accounts":
          return accounts;
        case "account_statuses":
          return [];
        case "thread_list":
          return [thread(1)];
        case "thread_messages":
          return [message(1)];
        case "folder_counts":
          return [];
        case "custom_folders":
          return [];
        case "get_settings":
          return { "onboarding.completed": true };
        default:
          return null;
      }
    });

    const { findByTestId, getByTestId, queryByTestId } = render(<MainApp />);
    await findByTestId("account-rail");
    expect(getByTestId("account-rail")).toBeVisible();
    expect(getByTestId("account-pane")).toBeVisible();
    // Normal mode renders full-height single pane WITHOUT mounting Dockview
    expect(getByTestId("normal-workspace")).toBeInTheDocument();
    expect(queryByTestId("dock-shell")).toBeNull();

    // Enter split mode with Ctrl+\ (AccountRail stays visible so users can drag more accounts; folder drawer hides)
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "\\", ctrlKey: true, bubbles: true }));
    await findByTestId("split-global-bar");
    expect(getByTestId("dock-shell")).toBeInTheDocument();
    expect(queryByTestId("normal-workspace")).toBeNull();
    expect(getByTestId("account-rail")).toBeVisible();
    expect(queryByTestId("account-pane")).toBeNull();

    // Exit split restores rail + folder pane + normal workspace (no dock-shell)
    fireEvent.click(getByTestId("split-exit-btn"));
    await waitFor(() => expect(queryByTestId("split-global-bar")).toBeNull());
    expect(getByTestId("normal-workspace")).toBeInTheDocument();
    expect(queryByTestId("dock-shell")).toBeNull();
    expect(getByTestId("account-rail")).toBeVisible();
    expect(getByTestId("account-pane")).toBeVisible();
  });

  it("dragging an account onto normal-workspace shows Split view overlay and drops into split mode", async () => {
    mockIPC((cmd) => {
      switch (cmd) {
        case "list_accounts":
          return accounts;
        case "account_statuses":
          return [];
        case "thread_list":
          return [thread(1)];
        case "thread_messages":
          return [message(1)];
        case "folder_counts":
          return [];
        case "custom_folders":
          return [];
        case "get_settings":
          return { "onboarding.completed": true };
        default:
          return null;
      }
    });

    const { findByTestId, getByTestId, queryByTestId } = render(<MainApp />);
    const ws = await findByTestId("normal-workspace");

    const dt = {
      types: [MIME_ACCOUNT],
      dropEffect: "none",
      getData: (t: string) =>
        t === MIME_ACCOUNT ? JSON.stringify({ accountId: 1 }) : "",
    };

    fireEvent.dragOver(ws, { clientX: 600, clientY: 200, dataTransfer: dt });
    expect(getByTestId("normal-split-overlay")).toHaveTextContent("Split view");

    fireEvent.drop(ws, { clientX: 600, clientY: 200, dataTransfer: dt });
    await findByTestId("dock-shell");
    expect(queryByTestId("normal-workspace")).toBeNull();
  });

  it("empty inbox exposes Load temporary emails action and triggers seed_temp_preview_cmd", async () => {
    const calls: string[] = [];
    mockIPC((cmd) => {
      calls.push(cmd);
      switch (cmd) {
        case "list_accounts":
          return [];
        case "account_statuses":
          return [];
        case "thread_list":
          return [];
        case "folder_counts":
          return [];
        case "custom_folders":
          return [];
        case "get_settings":
          return { "onboarding.completed": true };
        default:
          return null;
      }
    });

    const { findByTestId } = render(<MainApp />);
    const btn = await findByTestId("load-temp-preview-btn");
    fireEvent.click(btn);
    await waitFor(() => expect(calls).toContain("seed_temp_preview_cmd"));
  });

  it("split pane opens email on click with Back + double-Escape, and Composer closes via Escape, Cancel, and X", async () => {
    mockIPC((cmd) => {
      switch (cmd) {
        case "list_accounts":
          return accounts;
        case "account_statuses":
          return [];
        case "thread_list":
          return [thread(1)];
        case "thread_messages":
          return [message(1)];
        case "message_body":
          return { text: "Body", html: "<p>Body</p>", blocked_images: 0, tracking_count: 0 };
        case "folder_counts":
          return [];
        case "custom_folders":
          return [];
        case "list_templates":
          return [];
        case "ai_status":
          return null;
        case "save_draft":
          return 1;
        case "get_settings":
          return { "onboarding.completed": true };
        default:
          return null;
      }
    });

    const { findByTestId, findAllByTestId, getByTestId, queryByTestId } = render(<MainApp />);
    await findByTestId("normal-workspace");

    window.dispatchEvent(new KeyboardEvent("keydown", { key: "\\", ctrlKey: true, bubbles: true }));
    await findByTestId("dock-shell");

    // Open thread inside pane -> shows reader + Back button
    const rows = await findAllByTestId("thread-row");
    fireEvent.click(rows[0]!);
    await findByTestId("pane-back-btn");

    // Open Reply -> Cancel closes composer
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "r", bubbles: true }));
    await findByTestId("composer");
    fireEvent.click(getByTestId("composer-cancel"));
    await waitFor(() => expect(queryByTestId("composer")).toBeNull());

    // Open Reply again -> Escape closes composer
    await new Promise((r) => setTimeout(r, 20));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "r", bubbles: true }));
    await findByTestId("composer");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await waitFor(() => expect(queryByTestId("composer")).toBeNull());

    // Double Escape inside opened email asks on 1st Escape and goes back on 2nd Escape
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await findByTestId("pane-esc-hint");
    expect(getByTestId("pane-back-btn")).toBeInTheDocument();

    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await waitFor(() => expect(queryByTestId("pane-back-btn")).toBeNull());
  });

  it("repro: two panels opened via right drag survive clicking All Inboxes, All accounts, and Inbox", async () => {
    const errors: unknown[] = [];
    const onErr = (e: ErrorEvent) => errors.push(e.error ?? e.message);
    window.addEventListener("error", onErr);
    try {
      mockIPC((cmd) => {
        switch (cmd) {
          case "list_accounts":
            return accounts;
          case "account_statuses":
            return [];
          case "thread_list":
            return [thread(1), thread(2)];
          case "thread_messages":
            return [message(1)];
          case "message_body":
            return { text: "Body", html: "<p>Body</p>", blocked_images: 0, tracking_count: 0 };
          case "folder_counts":
            return [{ role: "inbox", total: 2, unread: 1 }];
          case "custom_folders":
            return [];
          case "get_settings":
            return { "onboarding.completed": true };
          default:
            return null;
        }
      });

      const { findByTestId, getByTestId, findAllByTestId, getByRole } = render(
        <StrictMode>
          <MainApp />
        </StrictMode>,
      );
      const ws = await findByTestId("normal-workspace");

      const dt = {
        types: [MIME_ACCOUNT],
        dropEffect: "none",
        getData: (t: string) =>
          t === MIME_ACCOUNT ? JSON.stringify({ accountId: 2 }) : "",
      };
      fireEvent.dragOver(ws, { clientX: 600, clientY: 200, dataTransfer: dt });
      fireEvent.drop(ws, { clientX: 600, clientY: 200, dataTransfer: dt });

      await findByTestId("dock-shell");

      // Click All Inboxes in AccountRail
      fireEvent.click(getByTestId("nav-unified"));
      // Click All accounts in a pane's AccountDropdown
      const accDrops = await findAllByTestId("pane-account-dropdown");
      expect(accDrops.length).toBeGreaterThanOrEqual(2);
      fireEvent.click(accDrops[1]!);
      fireEvent.click(getByRole("option", { name: /All accounts/ }));

      // Click Inbox in pane's FolderDropdown
      const folderDrops = await findAllByTestId("pane-folder-dropdown");
      fireEvent.click(folderDrops[1]!);
      fireEvent.click(getByRole("option", { name: /Inbox/ }));

      expect(errors).toEqual([]);
      expect(getByTestId("dock-shell")).toBeInTheDocument();
    } finally {
      window.removeEventListener("error", onErr);
    }
  });
});
