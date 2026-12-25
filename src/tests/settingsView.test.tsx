/** L1: Settings surface (Phase 5). appearance, keymap, hotkey, diagnostics. */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import React from "react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { SettingsView } from "../main/SettingsView";
import { ThemeProvider } from "../shared/theme";
import { S } from "../shared/strings";
import { onKeymapChange } from "../main/keymap";

afterEach(() => {
  clearMocks();
  cleanup();
  localStorage.clear();
  document.documentElement.removeAttribute("data-theme");
  document.documentElement.removeAttribute("data-palette");
  document.documentElement.removeAttribute("style");
});

function setup(settings: Record<string, unknown>) {
  const calls: Array<[string, Record<string, unknown> | undefined]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args as Record<string, unknown>]);
    switch (cmd) {
      case "ai_status":
        return {
          enabled: true,
          engine: "local",
          tier: "mid",
          tier_reason: "8 GB RAM, 4 cores → mid tier",
          tier_is_override: false,
          model_downloaded: true,
          sidecar_running: false,
          byo_configured: { openai: false, anthropic: false, xai: false },
          model_disk_bytes: 0,
        };
      case "get_settings":
        return settings;
      case "mcp_audit_tail":
        return [];
      case "diagnostics_hosts":
        return ["imap.gmail.com"];
      case "storage_usage":
        return { db_bytes: 1024, models_bytes: 2048 };
      case "diagnostics_logs":
        return [{ ts: Date.now(), level: "error", msg: "boom" }];
      case "prune_cache":
        return 1_500_000;
      default:
        return null;
    }
  });
  return calls;
}

function renderSettings() {
  return render(
    React.createElement(ThemeProvider, null, React.createElement(SettingsView)),
  );
}

describe("SettingsView appearance & keyboard (FR-29/FR-30 AC)", () => {
  it("renders the appearance section and keyboard section with theme + keymap controls", () => {
    setup({});
    const { getByLabelText, getByTestId } = renderSettings();
    expect(getByLabelText(S.themeChoice)).toBeTruthy();
    expect(getByTestId("theme-choice")).toBeTruthy();
    fireEvent.click(getByTestId("settings-tab-keyboard"));
    expect(getByTestId("keymap-choice")).toBeTruthy();
  });

  it("changing the theme writes appearance.theme to the DB and localStorage", async () => {
    const calls = setup({});
    const { getByTestId } = renderSettings();
    fireEvent.change(getByTestId("theme-choice"), { target: { value: "dark" } });
    await waitFor(() =>
      expect(localStorage.getItem("cracktivity.theme")).toBe("dark"),
    );
    expect(document.documentElement.getAttribute("data-theme")).toBe("dark");
    await waitFor(() =>
      expect(calls.some(([cmd]) => cmd === "set_setting")).toBe(true),
    );
    const db = calls.find(([cmd]) => cmd === "set_setting");
    expect(db?.[1]).toMatchObject({ key: "appearance.theme", value: "dark" });
  });

  it("the color theme gallery applies a VS Code palette (D-058)", async () => {
    const calls = setup({});
    const { getByTestId } = renderSettings();
    const swatch = getByTestId("theme-swatch-dracula");
    expect(swatch.getAttribute("aria-checked")).toBe("false");
    fireEvent.click(swatch);
    await waitFor(() => expect(localStorage.getItem("cracktivity.theme")).toBe("dracula"));
    expect(swatch.getAttribute("aria-checked")).toBe("true");
    expect(document.documentElement.getAttribute("data-palette")).toBe("dracula");
    expect(document.documentElement.getAttribute("data-theme")).toBe("dark");
    await waitFor(() =>
      expect(
        calls.some(
          ([cmd, args]) =>
            cmd === "set_setting" &&
            (args as { key: string; value: string }).value === "dracula",
        ),
      ).toBe(true),
    );
  });

  it("changing the keymap persists the scheme and notifies listeners (FR-30 AC/D-046)", async () => {
    const calls = setup({});
    const seen: string[] = [];
    const off = onKeymapChange((s) => seen.push(s));
    const { getByTestId } = renderSettings();
    fireEvent.click(getByTestId("settings-tab-keyboard"));
    fireEvent.change(getByTestId("keymap-choice"), { target: { value: "gmail" } });
    await waitFor(() =>
      expect(localStorage.getItem("cracktivity.keymap")).toBe("gmail"),
    );
    expect(seen).toEqual(["gmail"]);
    off();
    await waitFor(() =>
      expect(calls.some(([cmd]) => cmd === "set_setting")).toBe(true),
    );
  });
});

describe("SettingsView panel hotkey (FR-28)", () => {
  it("saves a hotkey through set_panel_hotkey and shows the IME note", async () => {
    const calls = setup({});
    const { getByTestId, getByText } = renderSettings();
    fireEvent.click(getByTestId("settings-tab-keyboard"));
    expect(getByText(S.hotkeyImeNote)).toBeTruthy();
    const input = getByTestId("panel-hotkey") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "Ctrl+Alt+M" } });
    fireEvent.click(getByTestId("hotkey-save"));
    await waitFor(() => expect(getByTestId("hotkey-note").textContent).toBe(S.hotkeySaved));
    const call = calls.find(([cmd]) => cmd === "set_panel_hotkey");
    expect(call?.[1]).toMatchObject({ hotkey: "Ctrl+Alt+M" });
  });
});

describe("SettingsView modal navigation, AI, MCP prompt & diagnostics (FR-32 / Phase 10)", () => {
  it("lists tabs in canonical order and renders only one settings page at a time", async () => {
    setup({});
    const { findByTestId, getAllByRole, getByTestId, queryByLabelText } =
      renderSettings();
    const tabs = getAllByRole("tab").map((t) => t.textContent?.trim());
    expect(tabs).toEqual([
      S.settingsAccounts,
      S.settingsAppearance,
      S.settingsLayout,
      S.settingsReading,
      S.settingsCompose,
      S.settingsInboxRules,
      S.settingsNotifications,
      S.settingsKeyboard,
      S.settingsPrivacy,
      S.settingsAi,
      S.settingsMcp,
      S.settingsData,
      S.settingsAbout,
    ]);

    expect(document.querySelectorAll('[role="tabpanel"]').length).toBe(1);
    expect(queryByLabelText(S.settingsKeyboard)).toBeNull();

    fireEvent.click(getByTestId("settings-tab-ai"));
    await findByTestId("local-ai-card");
    expect(document.querySelectorAll('[role="tabpanel"]').length).toBe(1);
    expect(queryByLabelText(S.settingsAppearance)).toBeNull();
  });

  it("closes via X button and Esc key while restoring focus to the opener", async () => {
    setup({});
    const onClose = vi.fn();
    const opener = document.createElement("button");
    opener.textContent = "Open Settings";
    document.body.appendChild(opener);
    opener.focus();

    const { getByTestId } = render(
      <ThemeProvider>
        <SettingsView open={true} onClose={onClose} />
      </ThemeProvider>,
    );

    fireEvent.click(getByTestId("settings-close"));
    expect(onClose).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(document.activeElement).toBe(opener));

    const surface = getByTestId("settings-view");
    fireEvent.keyDown(surface, { key: "Escape", bubbles: true });
    expect(onClose).toHaveBeenCalledTimes(2);
    opener.remove();
  });

  it("keeps Activity Log and Diagnostics Log collapsed by default and lazy-loads on toggle", async () => {
    const calls = setup({});
    const { findByTestId, getByTestId, queryByTestId } = renderSettings();
    fireEvent.click(getByTestId("settings-tab-privacy"));
    expect((await findByTestId("diagnostics-hosts")).textContent).toContain("imap.gmail.com");

    expect(queryByTestId("mcp-audit")).not.toBeInTheDocument();
    expect(queryByTestId("diag-logs")).not.toBeInTheDocument();
    expect(calls.some(([cmd]) => cmd === "mcp_audit_tail")).toBe(false);
    expect(calls.some(([cmd]) => cmd === "diagnostics_logs")).toBe(false);

    fireEvent.click(getByTestId("diag-logs-toggle"));
    const log = await findByTestId("diag-logs");
    expect(log.getAttribute("role")).toBe("log");
    expect(log.getAttribute("aria-label")).toBe(S.logsTitle);
    await waitFor(() => expect(log.textContent).toContain("boom"));

    fireEvent.click(getByTestId("settings-tab-mcp"));
    fireEvent.click(getByTestId("mcp-audit-toggle"));
    expect(await findByTestId("mcp-audit")).toBeInTheDocument();
    await waitFor(() =>
      expect(calls.some(([cmd]) => cmd === "mcp_audit_tail")).toBe(true),
    );
  });

  it("clear clears the log buffer when expanded and prune reports bytes freed", async () => {
    const calls = setup({});
    const { findByTestId, getByTestId } = renderSettings();
    fireEvent.click(getByTestId("settings-tab-privacy"));
    fireEvent.click(await findByTestId("diag-logs-toggle"));
    fireEvent.click(await findByTestId("logs-clear"));
    await waitFor(() =>
      expect(calls.some(([cmd]) => cmd === "diagnostics_clear_logs")).toBe(true),
    );
    fireEvent.click(getByTestId("prune-cache"));
    const result = await findByTestId("prune-result");
    expect(result.textContent).toBe(S.prunedBytes(1_500_000));
  });

  it("exposes live MCP info universal prompt and ChatGPT plan model selector", async () => {
    mockIPC((cmd) => {
      switch (cmd) {
        case "ai_status":
          return {
            enabled: true,
            engine: "chatgpt",
            chatgpt_email: "plus@example.com",
            chatgpt_model: "gpt-4.1-mini",
            tier: "mid",
            tier_reason: "8 GB RAM, 4 cores → mid tier",
            tier_is_override: false,
            model_downloaded: false,
            sidecar_running: false,
            byo_configured: { openai: false, anthropic: false, xai: false },
            model_disk_bytes: 0,
          };
        case "ai_fetch_models":
          return [
            { id: "gpt-4.1-mini", context_length: 1000000, max_output_tokens: 32768, capabilities: ["tools", "vision"] },
            { id: "gpt-4.1", context_length: 1000000, max_output_tokens: 32768, capabilities: ["tools", "vision"] },
            { id: "gpt-5", context_length: 400000, max_output_tokens: 128000, capabilities: ["tools", "vision", "reasoning"] },
          ];
        case "diagnostics_unread":
          return [];
        case "mcp_info":
          return {
            exe_path: "C:\\Program Files\\cracktivity\\cracktivity.exe",
            clients: [
              { id: "claude_code", label: "Claude Code", path: "~/.claude.json" },
            ],
          };
        case "get_settings":
          return {};
        case "diagnostics_hosts":
          return [];
        case "storage_usage":
          return { db_bytes: 0, models_bytes: 0 };
        default:
          return null;
      }
    });

    const { findByTestId, getByTestId } = renderSettings();
    fireEvent.click(getByTestId("settings-tab-mcp"));
    const promptBox = (await findByTestId("mcp-universal-prompt")) as HTMLTextAreaElement;
    expect(promptBox.value).toContain("cracktivity.exe");
    expect(promptBox.value).toContain("--mcp");
    expect(promptBox.value).toContain("list_inboxes");

    fireEvent.click(getByTestId("settings-tab-ai"));
    const modelBtn = await findByTestId("ai-chatgpt-model");
    expect(modelBtn).toBeInTheDocument();
  });

  it("Phase E: Accounts signature, Appearance density, Compose templates, Inbox & Rules, Data & About render cleanly", async () => {
    const calls = setup({ "appearance.density": "comfortable" });
    const { getByTestId, findByTestId } = renderSettings();

    fireEvent.change(getByTestId("appearance-density"), { target: { value: "compact" } });
    await waitFor(() =>
      expect(
        calls.some(([c, a]) => c === "set_setting" && a?.key === "appearance.density" && a?.value === "compact"),
      ).toBe(true),
    );

    fireEvent.click(getByTestId("settings-tab-compose"));
    await findByTestId("compose-templates-panel");

    fireEvent.click(getByTestId("settings-tab-inbox_rules"));
    await findByTestId("rules-view");
    await findByTestId("screener-view");

    fireEvent.click(getByTestId("settings-tab-data"));
    await findByTestId("data-export-mbox-btn");
    await findByTestId("data-backup-db-btn");

    fireEvent.click(getByTestId("settings-tab-about"));
    expect((await findByTestId("about-version")).textContent).toContain("cracktivity");
  });
});
