/**
 * L1: Phase B speed & render-stability tests (debounce, unchanged list skip,
 * UndoSendToast isolated countdown).
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { UndoSendToast } from "../main/UndoSendToast";
import { accounts, message, thread } from "./fixtures";

const listeners = new Map<string, Set<() => void>>();

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn((event: string, cb: () => void) => {
    let set = listeners.get(event);
    if (!set) {
      set = new Set();
      listeners.set(event, set);
    }
    set.add(cb);
    return Promise.resolve(() => {
      set?.delete(cb);
    });
  }),
}));

afterEach(() => {
  listeners.clear();
  clearMocks();
  cleanup();
  vi.useRealTimers();
});

describe("Phase B speed optimizations", () => {
  it("B1: trailing-debounces 10 store-changed events into 1 thread_list refetch", async () => {
    vi.useFakeTimers();
    let threadListCalls = 0;
    mockIPC((cmd) => {
      if (cmd === "thread_list") {
        threadListCalls += 1;
        return [thread(1)];
      }
      if (cmd === "list_accounts") return accounts;
      if (cmd === "account_statuses") return [];
      if (cmd === "folder_counts") return [];
      if (cmd === "custom_folders") return [];
      return null;
    });

    const { useMail } = await import("../main/useMail");
    function Harness() {
      useMail();
      return null;
    }
    render(<Harness />);
    await act(async () => {
      await Promise.resolve();
    });
    const baseline = threadListCalls;

    const cbs = listeners.get("store-changed");
    expect(cbs?.size).toBeGreaterThan(0);
    await act(async () => {
      for (let i = 0; i < 10; i++) {
        cbs?.forEach((cb) => cb());
        vi.advanceTimersByTime(20);
      }
    });
    expect(threadListCalls).toBe(baseline);

    await act(async () => {
      vi.advanceTimersByTime(160);
      await Promise.resolve();
    });
    expect(threadListCalls).toBe(baseline + 1);
  });

  it("B2: skips thread_messages refetch when store-changed leaves selected thread metadata unchanged", async () => {
    vi.useFakeTimers();
    let msgCalls = 0;
    let currentThreads = [thread(1, { last_date: 1000, msg_count: 1, unread_count: 1 })];
    mockIPC((cmd) => {
      if (cmd === "thread_list") return currentThreads;
      if (cmd === "thread_messages") {
        msgCalls += 1;
        return [message(1)];
      }
      if (cmd === "list_accounts") return accounts;
      if (cmd === "account_statuses") return [];
      if (cmd === "folder_counts") return [];
      if (cmd === "custom_folders") return [];
      return null;
    });

    const { useMail } = await import("../main/useMail");
    let selectFn!: (t: string | null) => void;
    function Harness() {
      const m = useMail();
      selectFn = m.select;
      return null;
    }
    render(<Harness />);
    await act(async () => {
      await Promise.resolve();
    });
    await act(async () => {
      selectFn("t1");
      await Promise.resolve();
    });
    expect(msgCalls).toBe(1);

    // Trigger store-changed with identical thread metadata -> no refetch
    const cbs = listeners.get("store-changed");
    await act(async () => {
      cbs?.forEach((cb) => cb());
      vi.advanceTimersByTime(160);
      await Promise.resolve();
    });
    expect(msgCalls).toBe(1);

    // Now change msg_count -> refetches thread_messages
    currentThreads = [thread(1, { last_date: 2000, msg_count: 2, unread_count: 1 })];
    await act(async () => {
      cbs?.forEach((cb) => cb());
      vi.advanceTimersByTime(160);
      await Promise.resolve();
    });
    expect(msgCalls).toBe(2);
  });

  it("B3: UndoSendToast ticks countdown every 1s without re-rendering parent", () => {
    vi.useFakeTimers();
    let parentRenders = 0;
    const onCancel = vi.fn();
    const onExpire = vi.fn();
    const sendAfter = Date.now() + 5000;
    function Parent() {
      parentRenders += 1;
      return (
        <UndoSendToast
          sendAfter={sendAfter}
          target="a@b.com"
          onCancel={onCancel}
          onExpire={onExpire}
        />
      );
    }
    const { getByTestId } = render(<Parent />);
    expect(parentRenders).toBe(1);
    expect(getByTestId("undo-send-toast").textContent).toContain("5s");

    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(parentRenders).toBe(1);
    expect(getByTestId("undo-send-toast").textContent).toContain("4s");

    act(() => {
      vi.advanceTimersByTime(4000);
    });
    expect(onExpire).toHaveBeenCalledTimes(1);
  });
});
