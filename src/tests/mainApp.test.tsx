/**
 * L1: MainApp integration over mockIPC. the offline hydration story (FR-8)
 * plus the core keyboard flow: load → j/k → open → reader → u/e/s → Ctrl+N.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { MainApp } from "../main/MainApp";
import { accounts, message, thread } from "./fixtures";

const threads = [thread(1), thread(2), thread(4)];
const threadMessages = [message(1), message(2), message(4)];
const commandsSeen: string[] = [];

beforeEach(() => {
  commandsSeen.length = 0;
  mockIPC((cmd) => {
    commandsSeen.push(cmd);
    switch (cmd) {
      case "list_accounts":
        return accounts;
      case "account_statuses":
        return [];
      case "thread_list":
        return threads;
      case "thread_messages":
        return threadMessages;
      case "message_body":
        return {
          text: "plain body",
          html: null,
          blocked_images: 0,
          snippet: "plain body",
        };
      case "unread_total":
        return 4;
      default:
        return null;
    }
  });
});
afterEach(() => {
  clearMocks();
  cleanup();
});

describe("MainApp", () => {
  it("hydrates accounts and threads from the local cache (FR-8)", async () => {
    const { findAllByTestId, getByTestId } = render(<MainApp />);
    expect(await findAllByTestId("thread-row")).toHaveLength(3);
    expect(getByTestId("nav-unified").getAttribute("aria-label")).toContain("All inboxes");
    // The rail shows initials only; the full name/address lives in label + tooltip (D-055 §7).
    expect(getByTestId("nav-account-1").getAttribute("aria-label")).toContain("Demo Account");
    expect(getByTestId("nav-account-1").textContent).toContain("DA");
  });

  it("selecting a thread opens it in the reader with its messages", async () => {
    const { findAllByTestId, findByTestId } = render(<MainApp />);
    const rows = await findAllByTestId("thread-row");
    fireEvent.click(rows[0]);
    const reader = await findByTestId("reader");
    expect(reader).toBeInTheDocument();
    expect(reader.querySelectorAll('[data-testid="msg-card"]').length).toBe(3);
  });

  it("j moves and archive (e) archives all messages in the thread", async () => {
    const { findAllByTestId, findByTestId } = render(<MainApp />);
    await findAllByTestId("thread-row");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true }));
    await findByTestId("reader");
    // Select t1, then archive all 3 messages in the thread.
    const archiveCalls: Record<string, unknown>[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "archive_message") archiveCalls.push((args ?? {}) as Record<string, unknown>);
      return cmd === "thread_messages" ? threadMessages : null;
    });
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "e", bubbles: true }));
    await waitFor(() => expect(archiveCalls).toHaveLength(3));
    expect(archiveCalls.map((c) => c.messageId)).toEqual([1, 2, 4]);
  });

  it("u toggles polarity: unread thread → read, read thread → unread", async () => {
    const uReads: boolean[] = [];
    let threadIsUnread = true;
    mockIPC((cmd, args) => {
      const a = (args ?? {}) as { read?: boolean };
      if (cmd === "mark_read") uReads.push(Boolean(a.read));
      switch (cmd) {
        case "list_accounts":
          return accounts;
        case "account_statuses":
          return [];
        case "thread_list":
          return threads.map((t) => ({ ...t })); // fresh identity per call
        case "thread_messages":
          return [message(4, { unread: threadIsUnread })];
        case "message_body":
          return { text: "b", html: null, blocked_images: 0, snippet: "b" };
        default:
          return null;
      }
    });

    // Scenario A: unread thread → 'u' sends read=true (mark READ).
    {
      const { findAllByTestId } = render(<MainApp />);
      await findAllByTestId("thread-row");
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true }));
      // Auto-mark-on-open also sends read=true; wait for the burst, then u.
      await waitFor(() => expect(uReads.length).toBeGreaterThan(0));
      const n = uReads.length;
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "u", bubbles: true }));
      await waitFor(() => expect(uReads.length).toBeGreaterThan(n));
      expect(uReads[uReads.length - 1]).toBe(true);
      cleanup();
    }

    // Scenario B: already-read thread → 'u' sends read=false (mark UNREAD).
    {
      threadIsUnread = false;
      uReads.length = 0;
      const { findAllByTestId } = render(<MainApp />);
      await findAllByTestId("thread-row");
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true }));
      // Reader cards prove the thread contents loaded (no auto-read burst
      // here. nothing unread. so this is the only load signal).
      await findAllByTestId("msg-card");
      const n = uReads.length; // auto-mark fires nothing: none unread
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "u", bubbles: true }));
      await waitFor(() => expect(uReads.length).toBeGreaterThan(n));
      expect(uReads[uReads.length - 1]).toBe(false);
      cleanup();
    }
  });

  it("Ctrl+2 switches to the second account's view (FR-4)", async () => {
    const calls: Record<string, unknown>[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "thread_list") calls.push((args ?? {}) as Record<string, unknown>);
      return cmd === "list_accounts" ? accounts : cmd === "thread_list" ? threads : [];
    });
    const { findAllByTestId } = render(<MainApp />);
    await findAllByTestId("thread-row");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "2", ctrlKey: true, bubbles: true }));
    await waitFor(() =>
      expect(calls.at(-1)).toMatchObject({ accountId: 2 }),
    );
  });

  it("the Important filter narrows the list query (FR-11)", async () => {
    const calls: Record<string, unknown>[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "thread_list") calls.push((args ?? {}) as Record<string, unknown>);
      return cmd === "list_accounts" ? accounts : cmd === "thread_list" ? threads : [];
    });
    const { findAllByTestId, getByTestId } = render(<MainApp />);
    await findAllByTestId("thread-row");
    fireEvent.click(getByTestId("filter-important"));
    await waitFor(() => expect(calls.at(-1)).toMatchObject({ filter: "important" }));
  });

  it("typing / focuses the unified search input and displays matching email hits", async () => {
    const searchCalls: Record<string, unknown>[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "search_messages") {
        searchCalls.push((args ?? {}) as Record<string, unknown>);
        return [
          {
            message_id: 99,
            thrid: "t1",
            account_id: 1,
            subject: "Order 451902 shipped",
            snippet: "Tracking inside",
            from: { name: "Store", email: "orders@example.com" },
            date: Date.now(),
            unread: true,
            has_body: true,
          },
        ];
      }
      if (cmd === "list_accounts") return accounts;
      if (cmd === "account_statuses") return [];
      if (cmd === "thread_list") return threads;
      if (cmd === "thread_messages") return threadMessages;
      if (cmd === "unread_total") return 4;
      return null;
    });

    const { findAllByTestId, findByTestId } = render(<MainApp />);
    await findAllByTestId("thread-row");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "/", bubbles: true }));
    await waitFor(() =>
      expect(document.activeElement?.getAttribute("data-testid")).toBe("palette-input"),
    );

    const input = document.activeElement as HTMLInputElement;
    fireEvent.change(input, { target: { value: "451902" } });
    const results = await findByTestId("search-results");
    expect(results.querySelectorAll(".row").length).toBe(1);
    expect(searchCalls.at(-1)).toMatchObject({ query: "451902" });
  });

  it("searching a hidden log setting routes straight into the Settings modal and expands it", async () => {
    const { findAllByTestId, getByTestId, findByTestId, getByText, queryByTestId } = render(<MainApp />);
    await findAllByTestId("thread-row");
    const input = getByTestId("palette-input");
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "activity log" } });
    fireEvent.click(getByText("Agent activity log").closest("button")!);
    expect(await findByTestId("settings-view")).toBeInTheDocument();
    await waitFor(() =>
      expect(getByTestId("mcp-audit")).toBeInTheDocument(),
    );
    fireEvent.click(getByTestId("settings-close"));
    await waitFor(() => expect(queryByTestId("settings-view")).toBeNull());
  });

  it("Smart Views (Sent, Drafts, Archive, Spam, Trash) query matching folders and pre-fill search scope", async () => {
    const calls: Record<string, unknown>[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "thread_list") calls.push((args ?? {}) as Record<string, unknown>);
      if (cmd === "list_accounts") return accounts;
      if (cmd === "account_statuses") return [];
      if (cmd === "list_drafts") return [];
      if (cmd === "thread_list") return threads;
      if (cmd === "thread_messages") return threadMessages;
      if (cmd === "unread_total") return 4;
      return null;
    });

    const { findAllByTestId, getByTestId } = render(<MainApp />);
    await findAllByTestId("thread-row");

    fireEvent.click(getByTestId("nav-trash"));
    await waitFor(() =>
      expect(calls.at(-1)).toMatchObject({ folder: "trash" }),
    );
    fireEvent.focus(getByTestId("palette-input"));
    expect(getByTestId("search-scope-token").textContent).toContain("#in:trash");
  });

  it("reply passes inReplyTo, reply-all puts cc into cc field, and forward quotes full body", async () => {
    const richMsg = message(4, {
      message_id: "<last-4@example.com>",
      from: [{ name: "Alice", email: "alice@example.com" }],
      to: [{ name: null, email: "demo@example.com" }, { name: "Bob", email: "bob@example.com" }],
      cc: [{ name: "Carol", email: "carol@example.com" }, { name: null, email: "demo@example.com" }],
    });
    const saveCalls: Array<Record<string, unknown>> = [];
    mockIPC((cmd, args) => {
      if (cmd === "save_draft") {
        saveCalls.push((args ?? {}) as Record<string, unknown>);
        return 42;
      }
      switch (cmd) {
        case "list_accounts":
          return accounts;
        case "account_statuses":
          return [];
        case "thread_list":
          return threads;
        case "thread_messages":
          return [richMsg];
        case "message_body":
          return {
            text: "Full forwarded body text",
            html: null,
            blocked_images: 0,
            tracking_count: 0,
            snippet: "short",
          };
        default:
          return null;
      }
    });

    const { findAllByTestId, findByTestId, getByTestId, queryByTestId } = render(<MainApp />);
    const rows = await findAllByTestId("thread-row");
    fireEvent.click(rows[0]);
    await findByTestId("reader");

    // Reply-all: cc goes to composer-cc (minus self), inReplyTo saved
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "a", bubbles: true }));
    const ccInput = (await findByTestId("composer-cc")) as HTMLInputElement;
    expect(ccInput.value).toBe("carol@example.com");
    const toInput = getByTestId("composer-to") as HTMLInputElement;
    expect(toInput.value).toContain("alice@example.com");
    expect(toInput.value).toContain("bob@example.com");
    expect(toInput.value).not.toContain("carol@example.com");

    fireEvent.click(getByTestId("composer-send"));
    await waitFor(() => expect(saveCalls.length).toBeGreaterThan(0));
    expect(saveCalls[0].inReplyTo).toBe("<last-4@example.com>");
    await waitFor(() => expect(queryByTestId("composer")).toBeNull());

    // Forward: fetches full messageBody with headers
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "f", bubbles: true }));
    const bodyEl = (await findByTestId("composer-body")) as HTMLTextAreaElement;
    expect(bodyEl.value).toContain("From: Alice <alice@example.com>");
    expect(bodyEl.value).toContain("Full forwarded body text");
  });

  it("failed actions surface error banner, muted threads toggle Unmute, and modals block e archive", async () => {
    const muteCalls: Array<Record<string, unknown>> = [];
    let archiveCount = 0;
    mockIPC((cmd, args) => {
      if (cmd === "set_thread_muted") muteCalls.push((args ?? {}) as Record<string, unknown>);
      if (cmd === "archive_message") archiveCount += 1;
      if (cmd === "trash_thread") return Promise.reject(new Error("IMAP trash failed"));
      switch (cmd) {
        case "list_accounts":
          return accounts;
        case "account_statuses":
          return [];
        case "thread_list":
          return [thread(1, { muted: true })];
        case "thread_messages":
          return threadMessages;
        default:
          return null;
      }
    });

    const { findAllByTestId, findByText, findByTestId, getByTestId } = render(<MainApp />);
    const rows = await findAllByTestId("thread-row");
    fireEvent.click(rows[0]);
    await findByTestId("reader");

    // Context menu shows "Unmute" on muted thread
    rows[0].dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 50, clientY: 50 }));
    expect(await findByText("Unmute")).toBeInTheDocument();
    // With contextMenu open, pressing 'e' must NOT archive
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "e", bubbles: true }));
    expect(archiveCount).toBe(0);
    // Click Unmute -> muted: false
    fireEvent.click(getByTestId("ctx-item-mute"));
    await waitFor(() => expect(muteCalls[0]).toMatchObject({ threadId: "t1", muted: false }));

    // Pressing '#' when trash fails shows error banner
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "#", bubbles: true }));
    expect(await findByText(/IMAP trash failed/)).toBeInTheDocument();
  });
});
