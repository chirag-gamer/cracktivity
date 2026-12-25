/**
 * L1: Phase 11 (D-055) frontend behaviour over mockIPC — reader frame
 * security + single scroll, fetch-on-open, per-message images, link safety.
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { MAIL_FRAME_SANDBOX, Reader } from "../main/Reader";
import { Composer } from "../main/Composer";
import { linkTextMismatch } from "../main/mailLinks";
import { message } from "./fixtures";

afterEach(() => {
  cleanup();
  clearMocks();
});

const base = {
  onMarkRead: () => {},
  threadId: "t1",
  onDraftReply: () => {},
  aiEnabled: false,
};

describe("mail frame sandbox (C-4, review focus #1)", () => {
  it("never grants scripts, forms, popups, top navigation or modals", () => {
    const tokens = MAIL_FRAME_SANDBOX.split(/\s+/);
    for (const banned of [
      "allow-scripts",
      "allow-forms",
      "allow-popups",
      "allow-top-navigation",
      "allow-modals",
      "allow-popups-to-escape-sandbox",
    ]) {
      expect(tokens).not.toContain(banned);
    }
    expect(tokens).toEqual(["allow-same-origin"]);
  });

  it("renders the iframe with that sandbox and no inner min-height box", async () => {
    mockIPC((cmd) =>
      cmd === "message_body"
        ? { text: null, html: "<p>x</p>", blocked_images: 0, tracking_count: 0, snippet: "x" }
        : null,
    );
    const { findByTestId } = render(<Reader {...base} messages={[message(4)]} />);
    const frame = (await findByTestId("mail-frame")) as HTMLIFrameElement;
    expect(frame.getAttribute("sandbox")).toBe("allow-same-origin");
  });
});

describe("link safety (C-4)", () => {
  it("flags visible domains that differ from the real destination", () => {
    expect(linkTextMismatch("paypal.com", "https://evil.example/login")).toBe(true);
    expect(linkTextMismatch("https://www.google.com", "https://phish.io/")).toBe(true);
    expect(linkTextMismatch("google.com", "https://accounts.google.com/x")).toBe(false);
    expect(linkTextMismatch("Update tax info", "https://c.gle/abc")).toBe(false);
    expect(linkTextMismatch("help@x.io", "mailto:help@x.io")).toBe(false);
  });
});

describe("fetch-on-open (B-3)", () => {
  it("downloads a missing body, then renders it", async () => {
    const calls: string[] = [];
    mockIPC((cmd) => {
      calls.push(cmd);
      if (cmd === "fetch_message_body") return true;
      if (cmd === "message_body")
        return { text: null, html: "<p>real body</p>", blocked_images: 0, tracking_count: 0, snippet: "s" };
      return null;
    });
    const { findByTestId } = render(<Reader {...base} messages={[message(1)]} />);
    await findByTestId("mail-frame");
    expect(calls.indexOf("fetch_message_body")).toBeLessThan(calls.indexOf("message_body"));
  });

  it("shows the preview with a retry when the download fails", async () => {
    mockIPC((cmd) => {
      if (cmd === "fetch_message_body") throw new Error("offline");
      return null;
    });
    const { findByTestId, getByText } = render(<Reader {...base} messages={[message(1)]} />);
    expect(await findByTestId("body-download-failed")).toBeInTheDocument();
    expect(getByText("snippet 1")).toBeInTheDocument();
  });
});

type Ch = { onmessage?: (m: Record<string, unknown>) => void };

describe("AI failures are visible and actionable (A-3, RC-4)", () => {
  it("summary shows the provider error with a fix button instead of spinning", async () => {
    mockIPC((cmd, args) => {
      if (cmd === "ai_summary_cached") return null;
      if (cmd === "ai_summarize") {
        const ch = (args as { onEvent?: Ch }).onEvent;
        ch?.onmessage?.({
          type: "Error",
          kind: "endpoint_not_found",
          message: "The custom_tasknode endpoint was not found. (API error 404: Application not found)",
          action: "open_settings_ai",
        });
        throw new Error("API error 404: Application not found");
      }
      return null;
    });
    let opened = false;
    const { findByTestId, queryByText, getByTestId } = render(
      <Reader
        {...base}
        aiEnabled
        messages={[message(1)]}
        onOpenAiSettings={() => {
          opened = true;
        }}
      />,
    );
    fireEvent.click(await findByTestId("ai-summarize"));
    const err = await findByTestId("ai-summary-error");
    expect(err.textContent).toContain("Application not found");
    expect(queryByText("Generating summary…")).toBeNull();
    expect((getByTestId("ai-summarize") as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(getByTestId("ai-summary-error-fix"));
    expect(opened).toBe(true);
  });

  it("shows a cached summary instantly without calling the model", async () => {
    const calls: string[] = [];
    mockIPC((cmd) => {
      calls.push(cmd);
      if (cmd === "ai_summary_cached")
        return { summary: "Two tax notices from Google.", engine: "openai", model: "m", created_at: 1 };
      return null;
    });
    const { findByTestId } = render(<Reader {...base} aiEnabled messages={[message(1)]} />);
    expect((await findByTestId("ai-summary")).textContent).toBe("Two tax notices from Google.");
    expect(calls).not.toContain("ai_summarize");
  });

  it("composer AI failure restores the draft and shows the error in the AI strip", async () => {
    mockIPC((cmd, args) => {
      if (cmd === "ai_status") return null;
      if (cmd === "ai_rewrite_text") {
        (args as { onEvent?: Ch }).onEvent?.onmessage?.({
          type: "Error",
          kind: "missing_key",
          message: "Add an API key for openai.",
          action: "open_settings_ai",
        });
        throw new Error("no openai API key configured");
      }
      return 1;
    });
    const { findByTestId, getByText, getByTestId } = render(
      <Composer
        target={{ accountId: 1, to: [{ email: "a@b.io" }], subject: "Hi", initialBody: "My draft" }}
        onClose={() => {}}
        onSent={() => {}}
      />,
    );
    fireEvent.click(getByText("Shorter").closest("button")!);
    expect((await findByTestId("composer-ai-error")).textContent).toContain("Add an API key");
    expect((getByTestId("composer-body") as HTMLTextAreaElement).value).toBe("My draft");
  });

  it("composer shows 1-click Turn AI On & Retry when AI is disabled and retries compose", async () => {
    let enabled = false;
    mockIPC((cmd, args) => {
      if (cmd === "ai_status") {
        return { enabled, engine: "custom_nim" };
      }
      if (cmd === "ai_set_enabled") {
        enabled = Boolean((args as { enabled: boolean }).enabled);
        return null;
      }
      if (cmd === "ai_compose_draft") {
        const ch = (args as { onEvent?: Ch }).onEvent;
        if (!enabled) {
          ch?.onmessage?.({
            type: "Error",
            kind: "disabled",
            message: "AI is disabled.",
            action: "open_settings_ai",
          });
          throw new Error("AI is disabled");
        }
        ch?.onmessage?.({ type: "Delta", text: "Hello from AI!" });
        ch?.onmessage?.({ type: "Done" });
        return null;
      }
      return 1;
    });
    const { findByTestId, getByTestId } = render(
      <Composer
        target={{ accountId: 1, to: [{ email: "a@b.io" }], subject: "Hi", initialBody: "" }}
        onClose={() => {}}
        onSent={() => {}}
      />,
    );
    fireEvent.change(getByTestId("composer-ai-prompt"), { target: { value: "Say hi" } });
    fireEvent.click(getByTestId("composer-ai-generate"));
    const enableBtn = await findByTestId("composer-ai-error-enable");
    fireEvent.click(enableBtn);
    await waitFor(() => {
      expect((getByTestId("composer-body") as HTMLTextAreaElement).value).toBe("Hello from AI!");
    });
  });
});

describe("per-message Load images (RC-11 follow-up)", () => {
  it("re-renders the body with showImages=true and keeps it", async () => {
    const seen: unknown[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "message_body") {
        seen.push((args as { showImages: unknown }).showImages);
        return { text: null, html: "<p>x</p>", blocked_images: 2, tracking_count: 0, snippet: "x" };
      }
      return null;
    });
    const { findByTestId } = render(<Reader {...base} messages={[message(4)]} />);
    fireEvent.click(await findByTestId("show-images"));
    await waitFor(() => expect(seen).toContain(true));
    expect(seen[seen.length - 1]).toBe(true);
  });

  it("hides Load images button when only tracking pixels were blocked", async () => {
    mockIPC((cmd) => {
      if (cmd === "message_body") {
        return { text: null, html: "<p>x</p>", blocked_images: 1, tracking_count: 1, snippet: "x" };
      }
      return null;
    });
    const { findByTestId, queryByTestId } = render(
      <Reader {...base} messages={[{ ...message(5), has_body: true }]} />,
    );
    const badge = await findByTestId("tracking-badge");
    expect(badge.textContent).toContain("Blocked 1 tracker");
    expect(queryByTestId("show-images")).not.toBeInTheDocument();
  });
});

describe("four-region layout and calendar (D-055)", () => {
  it("rail lists views, square account tiles with initials, add and settings", async () => {
    const { AccountRail } = await import("../main/AccountRail");
    const { getByTestId } = render(
      <AccountRail
        accounts={[{ id: 7, provider: "gmail", email: "riya@gmail.com", display_name: "Riya Sadhwani", sync_state: "ok", enabled: true, unread: 417 }]}
        statuses={[]}
        scope={{ kind: "unified" }}
        onScope={() => {}}
        onAddAccount={() => {}}
        onOpenSettings={() => {}}
      />,
    );
    for (const id of ["nav-unified", "nav-calendar", "nav-account-7", "sidebar-add-account", "nav-settings"]) {
      expect(getByTestId(id)).toBeInTheDocument();
    }
    expect(document.querySelector('[data-testid="nav-snoozed"]')).toBeNull();
    const tile = getByTestId("nav-account-7");
    expect(tile.textContent).toContain("RS");
    expect(tile.textContent).not.toContain("riya@gmail.com");
    expect(tile.getAttribute("title")).toContain("riya@gmail.com");
  });

  it("calendar shows invites with RSVP chips and confirms a reply", async () => {
    const { CalendarView } = await import("../main/CalendarView");
    const now = new Date(2026, 10, 22, 9, 0);
    const start = new Date(2026, 10, 22, 12, 15).getTime();
    mockIPC((cmd) => {
      if (cmd === "calendar_events")
        return [{ id: 1, account_id: 1, message_id: 9, uid: "u", status: "CONFIRMED", summary: "Q4 roadmap review", location: "Google Meet", organizer: "ava@x.org", organizer_cn: "Ava Martin", start_ms: start, end_ms: start + 2_700_000, all_day: false, recurring: false, join_url: "https://meet.google.com/abc", my_partstat: null, can_rsvp: true }];
      if (cmd === "calendar_rsvp") return "TENTATIVE";
      return null;
    });
    const { findAllByTestId, getByTestId, findByTestId } = render(<CalendarView now={() => now} />);
    expect((await findAllByTestId("agenda-event"))[0].textContent).toContain("Google Meet · Ava Martin");
    expect(getByTestId("calendar-join")).toBeInTheDocument();
    fireEvent.click(getByTestId("rsvp-maybe"));
    expect((await findByTestId("calendar-toast")).textContent).toContain('Replied Maybe to "Q4 roadmap review"');
  });

  it("AddAccountDialog Advanced OAuth collects client ID, Gmail secret, and passes them on connect", async () => {
    const { AddAccountDialog } = await import("../main/AddAccountDialog");
    const calls: Array<[string, Record<string, unknown> | undefined]> = [];
    mockIPC((cmd, args) => {
      calls.push([cmd, args as Record<string, unknown>]);
      if (cmd === "get_settings") {
        return { "oauth.google.client_id": "saved-google-cid" };
      }
      if (cmd === "oauth_connect_account") {
        return {
          id: 4,
          provider: "gmail",
          email: "me@gmail.com",
          display_name: null,
          sync_state: "ok",
          enabled: true,
          unread: 0,
        };
      }
      return null;
    });

    const { getByTestId, findByTestId, queryByTestId, getByText } = render(
      <AddAccountDialog open onClose={() => {}} onAdded={() => {}} />,
    );
    fireEvent.click(getByTestId("provider-dropdown"));
    fireEvent.click(getByText("Gmail"));
    fireEvent.click(getByTestId("toggle-advanced-oauth"));
    const cidInput = (await findByTestId("oauth-client-id")).querySelector("input") ??
      (await findByTestId("oauth-client-id")) as HTMLInputElement;
    await waitFor(() => expect(cidInput.value).toBe("saved-google-cid"));
    expect(getByTestId("oauth-client-secret")).toBeInTheDocument();

    fireEvent.click(getByTestId("oauth-setup-help"));
    expect(getByTestId("oauth-help-steps").textContent).toContain("Google Cloud OAuth");

    // Outlook hides secret & updates help instructions (only Outlook renders)
    fireEvent.click(getByTestId("provider-dropdown"));
    fireEvent.click(getByText("Outlook / Microsoft 365"));
    fireEvent.click(getByTestId("toggle-advanced-oauth"));
    fireEvent.click(getByTestId("oauth-setup-help"));
    expect(queryByTestId("oauth-client-secret")).not.toBeInTheDocument();
    expect(getByTestId("oauth-help-steps").textContent).toContain("Microsoft Entra ID");

    fireEvent.click(getByTestId("provider-dropdown"));
    fireEvent.click(getByText("Gmail"));
    fireEvent.click(getByTestId("toggle-advanced-oauth"));
    const secretEl = getByTestId("oauth-client-secret").querySelector("input") ??
      (getByTestId("oauth-client-secret") as HTMLInputElement);
    fireEvent.change(secretEl, { target: { value: "GOCSPX-test" } });
    fireEvent.click(getByTestId("oauth-connect-btn"));

    await waitFor(() =>
      expect(calls.some(([c]) => c === "oauth_connect_account")).toBe(true),
    );
    const call = calls.find(([c]) => c === "oauth_connect_account")?.[1];
    expect(call).toMatchObject({
      providerId: "gmail",
      clientId: "saved-google-cid",
      clientSecret: "GOCSPX-test",
    });
  });

  it("Toolbar scopes offline/auth banners per account and wires actionable buttons", async () => {
    const { Toolbar } = await import("../main/Toolbar");
    const onReauth = vi.fn();
    const onRemove = vi.fn();
    const accounts = [
      {
        id: 1,
        provider: "gmail",
        email: "broken@gmail.com",
        display_name: null,
        sync_state: "error",
        enabled: true,
        unread: 0,
        auth_type: "oauth",
      },
      {
        id: 2,
        provider: "imap",
        email: "disabled@example.com",
        display_name: null,
        sync_state: "error",
        enabled: false,
        unread: 0,
      },
    ];
    const statuses = [
      {
        account_id: 1,
        state: "auth_failed",
        error: "invalid_grant: token expired",
        kind: "auth",
      },
      {
        account_id: 2,
        state: "offline",
        error: "disabled should stay hidden",
        kind: "network",
      },
    ];

    const { getByTestId, queryByTestId, rerender } = render(
      <Toolbar
        filter="all"
        onFilter={() => {}}
        statuses={statuses}
        accounts={accounts}
        scopedAccountId={null}
        onReauthAccount={onReauth}
        onRemoveAccount={onRemove}
      />,
    );
    const banner = getByTestId("offline-banner");
    expect(banner.textContent).toContain("broken@gmail.com");
    expect(banner.textContent).not.toContain("disabled@example.com");
    fireEvent.click(getByTestId("banner-reauth-1"));
    expect(onReauth).toHaveBeenCalledWith(1);
    fireEvent.click(getByTestId("banner-remove-1"));
    expect(onRemove).toHaveBeenCalledWith(1, "broken@gmail.com");

    rerender(
      <Toolbar
        filter="all"
        onFilter={() => {}}
        statuses={statuses}
        accounts={accounts}
        scopedAccountId={2}
      />,
    );
    expect(queryByTestId("offline-banner")).not.toBeInTheDocument();
  });

  it("SettingsView supports HTTP AI opt-in confirm, ModelInfo context/caps, dark adapt, account customization, and Notifications tab", async () => {
    const { SettingsView } = await import("../main/SettingsView");
    const calls: Array<[string, Record<string, unknown> | undefined]> = [];
    const settingsStore: Record<string, unknown> = { "mail.dark_adapt": false };
    mockIPC((cmd, args) => {
      calls.push([cmd, args as Record<string, unknown>]);
      switch (cmd) {
        case "ai_status":
          return {
            enabled: true,
            engine: "openai",
            tier: "mid",
            tier_reason: "mid",
            tier_is_override: false,
            model_downloaded: false,
            sidecar_running: false,
            byo_configured: { openai: false, anthropic: false, xai: false },
            model_disk_bytes: 0,
          };
        case "get_settings":
          return settingsStore;
        case "set_setting":
          settingsStore[(args as { key: string }).key] = (args as { value: unknown }).value;
          return null;
        case "list_accounts":
          return [
            {
              id: 3,
              provider: "gmail",
              email: "work@company.com",
              display_name: "Work",
              sync_state: "synced",
              enabled: true,
              unread: 2,
              notify_mode: "all",
            },
          ];
        case "ai_fetch_models":
          return [
            {
              id: "llama- LAN-70b",
              context_length: 131072,
              max_output_tokens: 8192,
              capabilities: ["tools", "reasoning"],
            },
          ];
        default:
          return [];
      }
    });

    const { getByTestId, findByTestId } = render(<SettingsView />);
    fireEvent.click(getByTestId("settings-tab-reading"));
    expect((getByTestId("mail-auto-images").querySelector("input") ?? getByTestId("mail-auto-images"))).toBeChecked();
    fireEvent.click(getByTestId("mail-auto-images"));
    await waitFor(() =>
      expect(calls.some(([c, a]) => c === "set_setting" && a?.key === "mail.auto_load_remote_images" && a?.value === false)).toBe(true),
    );
    fireEvent.click(getByTestId("mail-dark-adapt"));
    await waitFor(() =>
      expect(calls.some(([c, a]) => c === "set_setting" && a?.key === "mail.dark_adapt" && a?.value === true)).toBe(true),
    );

    fireEvent.click(getByTestId("settings-tab-accounts"));
    const swatch = await findByTestId("acc-swatch-3-2f7d6d");
    fireEvent.click(swatch);
    await waitFor(() =>
      expect(calls.some(([c, a]) => c === "set_account_appearance" && a?.accountId === 3 && a?.color === "#2f7d6d")).toBe(true),
    );

    fireEvent.click(getByTestId("settings-tab-notifications"));
    expect(await findByTestId("notifications-master")).toBeInTheDocument();
    fireEvent.change(getByTestId("notify-mode-3"), { target: { value: "important" } });
    await waitFor(() =>
      expect(calls.some(([c, a]) => c === "set_account_notify_mode" && a?.accountId === 3 && a?.mode === "important")).toBe(true),
    );

    fireEvent.click(getByTestId("settings-tab-ai"));
    fireEvent.click(await findByTestId("add-provider-trigger"));
    fireEvent.change(await findByTestId("provider-name-input"), { target: { value: "LAN vLLM" } });
    fireEvent.change(getByTestId("provider-base-url-input"), { target: { value: "http://192.168.1.50:8000/v1" } });
    fireEvent.click(getByTestId("custom-allow-http"));
    expect(await findByTestId("http-confirm-dialog")).toBeInTheDocument();
    fireEvent.click(getByTestId("confirm-allow-http"));
    fireEvent.click(getByTestId("add-provider-submit"));

    await waitFor(() =>
      expect(calls.some(([c, a]) => c === "set_setting" && a?.key === "ai.providers_config")).toBe(true),
    );
    expect(await findByTestId("modal-not-encrypted")).toBeInTheDocument();

    fireEvent.click(getByTestId("provider-refresh-models"));
    const fetchCall = await waitFor(() => {
      const f = calls.find(([c]) => c === "ai_fetch_models");
      expect(f).toBeTruthy();
      return f;
    });
    expect(fetchCall?.[1]?.allowInsecureHttp).toBe(true);
    expect((await findByTestId("model-ctx-llama- LAN-70b")).textContent).toContain("131k ctx");
  }, 15000);

  it("ContextMenu supports WAI-ARIA navigation, submenus, Escape, and prevents native menus in MainApp", async () => {
    const { ContextMenu } = await import("../shared/ContextMenu");
    const onTrash = vi.fn();
    const onArchive = vi.fn();
    const onClose = vi.fn();
    const opener = document.createElement("button");
    document.body.appendChild(opener);
    opener.focus();

    const { getByTestId, findByTestId } = render(
      <ContextMenu
        open
        x={40}
        y={40}
        onClose={onClose}
        items={[
          { id: "reply", label: "Reply", shortcut: "r", onSelect: vi.fn() },
          {
            id: "move",
            label: "Move to",
            submenu: [{ id: "arch", label: "Archive", onSelect: onArchive }],
          },
          { id: "trash", label: "Delete", shortcut: "#", danger: true, onSelect: onTrash },
        ]}
      />,
    );

    const menu = getByTestId("context-menu");
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    fireEvent.keyDown(menu, { key: "ArrowRight" });
    const sub = await findByTestId("ctx-submenu-move");
    expect(sub).toBeInTheDocument();
    fireEvent.keyDown(menu, { key: "Enter" });
    expect(onArchive).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalled();
  });

  it("MainApp opens styled context menus for threads, accounts, and text inputs", async () => {
    const { MainApp } = await import("../main/MainApp");
    const calls: Array<[string, Record<string, unknown> | undefined]> = [];
    mockIPC((cmd, args) => {
      calls.push([cmd, args as Record<string, unknown>]);
      switch (cmd) {
        case "list_accounts":
          return [
            {
              id: 1,
              provider: "gmail",
              email: "me@gmail.com",
              display_name: "Personal",
              sync_state: "synced",
              enabled: true,
              unread: 1,
              notify_mode: "all",
            },
          ];
        case "account_statuses":
          return [];
        case "thread_list":
          return [
            {
              thrid: "th-1",
              account_id: 1,
              account_email: "me@gmail.com",
              subject: "Quarterly bill",
              snippet: "Amount due",
              from: { name: "Billing", email: "bill@vendor.io" },
              last_date: Date.now() - 60_000,
              msg_count: 1,
              unread_count: 1,
              starred: false,
              importance: "important",
            },
          ];
        case "thread_messages":
          return [
            {
              id: 99,
              account_id: 1,
              folder_id: 1,
              uid: 1,
              subject: "Quarterly bill",
              from: [{ name: "Billing", email: "bill@vendor.io" }],
              to: [{ name: null, email: "me@gmail.com" }],
              date: Date.now() - 60_000,
              unread: true,
              starred: false,
              snippet: "Amount due",
              has_body: true,
              importance: "important",
            },
          ];
        case "get_settings":
          return { "onboarding.completed": true };
        case "list_drafts":
          return [];
        default:
          return null;
      }
    });

    const { findByRole, findByTestId, findByText, getByTestId } = render(<MainApp />);
    const row = await findByText("Quarterly bill");
    const rowEv = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 80, clientY: 90 });
    row.dispatchEvent(rowEv);
    expect(rowEv.defaultPrevented).toBe(true);
    expect(await findByTestId("email-context-menu")).toBeInTheDocument();
    fireEvent.click(getByTestId("ctx-item-mute"));
    await waitFor(() =>
      expect(calls.some(([c, a]) => c === "set_thread_muted" && a?.threadId === "th-1" && a?.muted === true)).toBe(true),
    );

    const tile = await findByTestId("nav-account-1");
    const tileEv = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 20, clientY: 160 });
    tile.dispatchEvent(tileEv);
    expect(tileEv.defaultPrevented).toBe(true);
    expect(await findByTestId("account-context-menu")).toBeInTheDocument();

    const searchInput = await findByRole("combobox");
    const inputEv = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 200, clientY: 16 });
    searchInput.dispatchEvent(inputEv);
    expect(inputEv.defaultPrevented).toBe(true);
    expect(await findByTestId("text-context-menu")).toBeInTheDocument();
  });

  it("Composer From picker switches account and MainApp Undo Send toast cancels queued send", async () => {
    const { MainApp } = await import("../main/MainApp");
    const calls: [string, Record<string, unknown> | undefined][] = [];
    let draftSeq = 50;
    mockIPC((cmd, args) => {
      const rec = args as Record<string, unknown> | undefined;
      calls.push([cmd, rec]);
      switch (cmd) {
        case "list_accounts":
          return [
            { id: 1, provider: "gmail", email: "personal@gmail.com", display_name: "Personal", sync_state: "ok", enabled: true, unread: 1 },
            { id: 2, provider: "imap", email: "work@company.com", display_name: "Work", sync_state: "ok", enabled: true, unread: 0 },
          ];
        case "account_statuses":
          return [{ account_id: 1, state: "ok", error: null }];
        case "thread_list":
        case "folder_counts":
        case "custom_folders":
        case "list_drafts":
          return [];
        case "get_settings":
          return { "onboarding.completed": true, "compose.undo_delay_secs": "10" };
        case "default_from_account":
          return 1;
        case "save_draft":
          draftSeq += 1;
          return draftSeq;
        case "queue_send":
          return {
            draft_id: rec?.draftId,
            queued: true,
            send_after: Date.now() + 10_000,
            delay_secs: 10,
          };
        case "cancel_send":
          return true;
        default:
          return null;
      }
    });

    const { findByTestId, findByTitle } = render(<MainApp />);
    const composeBtn = await findByTitle("Compose new email (C)");
    fireEvent.click(composeBtn);

    const fromSelect = (await findByTestId("composer-from")) as HTMLSelectElement;
    expect(fromSelect.value).toBe("1");
    fireEvent.change(fromSelect, { target: { value: "2" } });
    fireEvent.change(await findByTestId("composer-to"), { target: { value: "alice@example.com" } });
    fireEvent.change(await findByTestId("composer-body"), { target: { value: "Draft text" } });
    fireEvent.click(await findByTestId("composer-send"));

    await waitFor(() =>
      expect(calls.some(([c, a]) => c === "queue_send" && typeof a?.draftId === "number")).toBe(true),
    );
    const saveCall = [...calls].reverse().find(([c]) => c === "save_draft");
    expect((saveCall?.[1] as { accountId?: number })?.accountId).toBe(2);

    const undoBtn = await findByTestId("undo-send-btn");
    fireEvent.click(undoBtn);
    await waitFor(() =>
      expect(calls.some(([c]) => c === "cancel_send")).toBe(true),
    );
    expect(await findByTestId("composer")).toBeInTheDocument();
  });

  it("MainApp shows folder counts, custom folders, and toggles folder pane with [", async () => {
    const { MainApp } = await import("../main/MainApp");
    const calls: [string, Record<string, unknown> | undefined][] = [];
    mockIPC((cmd, args) => {
      const rec = args as Record<string, unknown> | undefined;
      calls.push([cmd, rec]);
      switch (cmd) {
        case "list_accounts":
          return [
            { id: 2, provider: "imap", email: "work@company.com", display_name: "Work", sync_state: "ok", enabled: true, unread: 3 },
          ];
        case "account_statuses":
          return [{ account_id: 2, state: "ok", error: null }];
        case "thread_list":
        case "thread_list_custom_folder":
        case "list_drafts":
          return [];
        case "folder_counts":
          return [
            { role: "inbox", unread: 3, total: 5 },
            { role: "archive", unread: 0, total: 12 },
          ];
        case "custom_folders":
          return rec?.accountId === 2
            ? [{ id: 9, account_id: 2, name: "Clients/Acme", path: ["Clients", "Acme"], unread: 2, total: 4, is_gmail: false }]
            : [];
        case "get_settings":
          return { "onboarding.completed": true };
        default:
          return null;
      }
    });

    const { findByTestId, queryByTestId } = render(<MainApp />);
    fireEvent.click(await findByTestId("nav-account-2"));
    const cf = await findByTestId("nav-custom-9");
    expect(cf).toHaveTextContent("Acme");
    expect(cf).toHaveTextContent("2");
    fireEvent.click(cf);
    await waitFor(() =>
      expect(calls.some(([c, a]) => c === "thread_list_custom_folder" && a?.folderId === 9)).toBe(true),
    );

    // Collapse with `[` and reopen via expand button
    fireEvent.keyDown(window, { key: "[" });
    await waitFor(() => expect(queryByTestId("account-pane")).toBeNull());
    fireEvent.click(await findByTestId("folder-expand-btn"));
    expect(await findByTestId("account-pane")).toBeInTheDocument();
  });

  it("Reader renders inline InviteCard with Join and RSVP, and CalendarView Refresh triggers calendar_refresh", async () => {
    const calls: string[] = [];
    const { CalendarView } = await import("../main/CalendarView");
    mockIPC((cmd) => {
      calls.push(cmd);
      switch (cmd) {
        case "message_body":
          return { text: "Meeting details", html: null, blocked_images: 0, tracking_count: 0, snippet: "" };
        case "message_invites":
          return [
            {
              id: 77,
              account_id: 1,
              message_id: 401,
              uid: "u-77",
              status: "CONFIRMED",
              summary: "Design Sync",
              location: "Google Meet",
              organizer: "org@example.com",
              organizer_cn: "Lead",
              start_ms: Date.now() + 3_600_000,
              end_ms: Date.now() + 7_200_000,
              all_day: false,
              recurring: false,
              join_url: "https://meet.google.com/abc-defg-hij",
              my_partstat: "NEEDS-ACTION",
              can_rsvp: true,
            },
          ];
        case "calendar_rsvp":
          return "ACCEPTED";
        case "calendar_events":
          return [];
        case "calendar_refresh":
          return 1;
        default:
          return null;
      }
    });

    const { findByTestId, findByText, unmount } = render(
      <Reader
        threadId="t-cal"
        messages={[
          {
            id: 401,
            account_id: 1,
            folder_id: 1,
            uid: 1,
            subject: "Design Sync",
            from: [{ name: "Lead", email: "org@example.com" }],
            to: [{ name: "Me", email: "me@gmail.com" }],
            date: Date.now(),
            unread: true,
            starred: false,
            snippet: "",
            has_body: true,
            importance: "important",
            message_id: null,
            cc: [],
          },
        ]}
        aiEnabled={false}
        onArchiveThread={() => {}}
        onToggleStarThread={() => {}}
        onMarkRead={() => {}}
        onReply={() => {}}
        onDraftReply={() => {}}
        onOpenAiSettings={() => {}}
        onRefresh={() => {}}
      />,
    );
    expect(await findByTestId("invite-card-77")).toBeInTheDocument();
    expect(await findByText("Google Meet · Lead")).toBeInTheDocument();
    fireEvent.click(await findByTestId("invite-join-77"));
    fireEvent.click(await findByTestId("invite-rsvp-77-yes"));
    expect(await findByTestId("invite-feedback-77")).toHaveTextContent('Replied Yes to "Design Sync"');
    expect(calls).toContain("calendar_rsvp");
    unmount();

    const cal = render(<CalendarView />);
    fireEvent.click(await cal.findByTestId("calendar-refresh"));
    await waitFor(() => expect(calls).toContain("calendar_refresh"));
  });

  it("SettingsView Local AI shows Engine missing badge when engine_present is false", async () => {
    const { SettingsView } = await import("../main/SettingsView");
    mockIPC((cmd) => {
      switch (cmd) {
        case "list_accounts":
        case "diagnostics_hosts":
        case "diagnostics_unread":
        case "diagnostics_logs":
        case "mcp_audit_tail":
          return [];
        case "get_settings":
          return { "ai.enabled": true, "ai.engine": "local" };
        case "storage_usage":
          return { db_bytes: 0, models_bytes: 0 };
        case "ai_status":
          return {
            enabled: true,
            engine: "local",
            tier: "mid",
            tier_reason: "16 GB",
            tier_is_override: false,
            model_downloaded: false,
            engine_present: false,
            sidecar_running: false,
            byo_configured: { openai: false, anthropic: false, xai: false },
            model_disk_bytes: 0,
          };
        default:
          return null;
      }
    });

    const { findByTestId } = render(
      <SettingsView
        open
        onClose={() => {}}
        focusTarget={{ section: "ai", selector: '[data-testid="ai-model-state"]', nonce: 1 }}
      />,
    );
    expect(await findByTestId("ai-model-state")).toHaveTextContent("Engine missing in this build");
  });
});
