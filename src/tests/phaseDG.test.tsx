/**
 * L1: Phase D (signatures, templates, send later, rules, screener) &
 * Phase G (time parser, snooze picker, shortcut `h`, undo toast) tests.
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { fillTemplate } from "../shared/templateFill";
import { parsePlainTime, snoozePresets } from "../shared/timeParse";
import { Composer } from "../main/Composer";
import { SnoozePicker } from "../main/SnoozePicker";
import { RulesView } from "../main/RulesView";
import { ScreenerView } from "../main/ScreenerView";
import { keyActionFor } from "../main/keymap";
import { accounts, message, thread } from "./fixtures";

afterEach(() => {
  clearMocks();
  cleanup();
});

describe("Phase D1-D3: Signatures, Templates & Send Later", () => {
  it("fillTemplate substitutes recipient_name, my_name, and subject cleanly", () => {
    const res = fillTemplate(
      {
        subject: "Re: {{subject}}",
        body_text: "Hi {{recipient_name}},\n\nThanks!\n{{my_name}}",
      },
      { recipientName: "Ada", myName: "Grace", subject: "Launch" },
    );
    expect(res).toEqual({
      subject: "Re: Launch",
      body: "Hi Ada,\n\nThanks!\nGrace",
    });
  });

  it("Composer appends per-account signature, inserts templates, and schedules Send Later", async () => {
    const calls: Array<[string, Record<string, unknown> | undefined]> = [];
    const sigAccounts = [
      { ...accounts[0]!, signature: "Best,\nDemo One" },
      { ...accounts[1]!, signature: "Cheers,\nDemo Two" },
    ];
    mockIPC((cmd, args) => {
      calls.push([cmd, args as Record<string, unknown>]);
      switch (cmd) {
        case "list_accounts":
          return sigAccounts;
        case "default_from_account":
          return 1;
        case "ai_status":
          return { enabled: false };
        case "list_templates":
          return [
            {
              id: 7,
              account_id: 1,
              name: "Quick thanks",
              subject: "Thank you",
              body_text: "Hi {{recipient_name}}, got it!",
              created_at: 1,
              updated_at: 1,
            },
          ];
        case "save_draft":
          return 42;
        case "schedule_send":
          return {
            draft_id: 42,
            queued: true,
            send_after: Date.now() + 7_200_000,
            delay_secs: 7200,
          };
        default:
          return null;
      }
    });

    const onSent = vi.fn();
    const onClose = vi.fn();
    const { findByTestId, getByTestId } = render(
      <Composer
        target={{ accountId: 1, to: [{ name: "Ada", email: "ada@x.io" }], subject: "" }}
        onClose={onClose}
        onSent={onSent}
      />,
    );

    const bodyEl = (await findByTestId("composer-body")) as HTMLTextAreaElement;
    await waitFor(() => expect(bodyEl.value).toContain("-- \nBest,\nDemo One"));

    // Switch From account swaps signature cleanly.
    fireEvent.change(getByTestId("composer-from"), { target: { value: "2" } });
    await waitFor(() => expect(bodyEl.value).toContain("-- \nCheers,\nDemo Two"));
    expect(bodyEl.value).not.toContain("Demo One");

    // Template picker applies variables and preserves signature.
    const tplSel = await findByTestId("composer-template-select");
    fireEvent.change(tplSel, { target: { value: "7" } });
    expect(bodyEl.value).toContain("Hi Ada, got it!");
    expect(bodyEl.value).toContain("-- \nCheers,\nDemo Two");

    // Send Later schedules via schedule_send IPC.
    fireEvent.click(getByTestId("composer-send-later-toggle"));
    const slInput = await findByTestId("send-later-input");
    fireEvent.change(slInput, { target: { value: "in 2 hours" } });
    fireEvent.click(await findByTestId("send-later-submit"));
    await waitFor(() =>
      expect(calls.some(([c]) => c === "schedule_send")).toBe(true),
    );
    expect(onSent).toHaveBeenCalled();
    expect(onClose).toHaveBeenCalled();
  });
});

describe("Phase D4-D5: Rules & Screener views", () => {
  it("RulesView creates rules and runs Test against inbox", async () => {
    const calls: Array<[string, Record<string, unknown> | undefined]> = [];
    mockIPC((cmd, args) => {
      calls.push([cmd, args as Record<string, unknown>]);
      if (cmd === "list_rules") return [];
      if (cmd === "upsert_rule") return 99;
      if (cmd === "test_rule_against_inbox") {
        return [{ message_id: 1, account_id: 1, subject: "Invoice #10", from: [] }];
      }
      return null;
    });

    const { getByTestId, findByTestId } = render(<RulesView accountId={1} />);
    fireEvent.change(getByTestId("rule-value-input"), { target: { value: "invoice" } });
    fireEvent.click(getByTestId("rule-test-btn"));
    const preview = await findByTestId("rule-preview-results");
    expect(preview.textContent).toContain("Invoice #10");

    fireEvent.click(getByTestId("rule-create-btn"));
    await waitFor(() => expect(calls.some(([c]) => c === "upsert_rule")).toBe(true));
  });

  it("ScreenerView approves, blocks, and unblocks senders", async () => {
    const calls: Array<[string, Record<string, unknown> | undefined]> = [];
    mockIPC((cmd, args) => {
      calls.push([cmd, args as Record<string, unknown>]);
      if (cmd === "list_screener_senders") {
        return [{ account_id: 1, sender_email: "new@x.io", received: 1, blocked: false, screened: 0, updated_at: 1 }];
      }
      if (cmd === "list_blocked_senders") {
        return [{ account_id: 1, sender_email: "spam@x.io", received: 2, blocked: true, screened: -1, updated_at: 1 }];
      }
      return null;
    });

    const { findByTestId, getByText } = render(<ScreenerView accountId={1} />);
    await findByTestId("screener-row-new@x.io");
    fireEvent.click(getByText("Approve"));
    await waitFor(() =>
      expect(calls.some(([c, a]) => c === "screen_sender" && a?.decision === 1)).toBe(true),
    );
    fireEvent.click(await findByTestId("unblock-spam@x.io"));
    await waitFor(() =>
      expect(calls.some(([c, a]) => c === "unblock_sender" && a?.email === "spam@x.io")).toBe(true),
    );
  });
});

describe("Phase G: Snooze parser, picker & h shortcut", () => {
  it("parsePlainTime handles relative, tomorrow, and weekday phrases", () => {
    const base = new Date(2026, 10, 26, 10, 0, 0).getTime();
    expect(parsePlainTime("in 2 hours", base)?.epochMs).toBe(base + 7_200_000);
    expect(parsePlainTime("tomorrow 9am", base)).not.toBeNull();
    expect(parsePlainTime("next monday 8:30", base)).not.toBeNull();
    expect(snoozePresets(base, 8).length).toBeGreaterThanOrEqual(4);
    expect(keyActionFor("cracktivity", "h")).toBe("snooze");
    expect(keyActionFor("gmail", "h")).toBe("snooze");
  });

  it("SnoozePicker confirms preset with returnOnReply and fixtures keep TS clean", () => {
    const onConfirm = vi.fn();
    const { getByTestId } = render(
      <SnoozePicker
        open
        defaultReturnOnReply
        onConfirm={onConfirm}
        onClose={() => {}}
      />,
    );
    fireEvent.click(getByTestId("snooze-return-on-reply"));
    fireEvent.click(getByTestId("snooze-preset-later_today"));
    expect(onConfirm).toHaveBeenCalledTimes(1);
    expect(onConfirm.mock.calls[0]![1]).toBe(false);
    expect(thread(1).thrid).toBe("t1");
    expect(message(1).id).toBe(1);
  });
});
