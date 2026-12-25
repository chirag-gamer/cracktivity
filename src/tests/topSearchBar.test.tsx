/** L1: Unified TopSearchBar & Discord-style `#in:` filter parser + Settings router. */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { TopSearchBar, parseUnifiedSearch } from "../main/TopSearchBar";
import { searchSettingsRegistry } from "../main/settingsRegistry";
import { accounts } from "./fixtures";

afterEach(() => {
  clearMocks();
  cleanup();
});

describe("parseUnifiedSearch (Discord-style `#` filters)", () => {
  it("parses #in:email, #in:settings, #in:commands, #in:accounts cleanly", () => {
    expect(parseUnifiedSearch("#in:email invoice 42")).toMatchObject({
      scope: "email",
      text: "invoice 42",
      hashPrefix: null,
    });
    expect(parseUnifiedSearch("#in:settings dark mode")).toMatchObject({
      scope: "settings",
      text: "dark mode",
    });
    expect(parseUnifiedSearch("#in:commands sync")).toMatchObject({
      scope: "commands",
      text: "sync",
    });
    expect(parseUnifiedSearch("#in:accounts work")).toMatchObject({
      scope: "accounts",
      text: "work",
    });
  });

  it("normalizes folder scopes and #in:all, #in:spam, and #in:archive spellings", () => {
    expect(parseUnifiedSearch("#in:all quarterly review")).toMatchObject({
      scope: "all",
      text: "quarterly review",
    });
    expect(parseUnifiedSearch("#in:archieve receipts")).toMatchObject({
      scope: "archive",
      text: "receipts",
    });
    expect(parseUnifiedSearch("#in:junk phishing")).toMatchObject({
      scope: "spam",
      text: "phishing",
    });
    expect(parseUnifiedSearch("#in:sent contract")).toMatchObject({
      scope: "sent",
      text: "contract",
    });
    expect(parseUnifiedSearch("#in:drafts proposal")).toMatchObject({
      scope: "drafts",
      text: "proposal",
    });
    expect(parseUnifiedSearch("#in:trash old note")).toMatchObject({
      scope: "trash",
      text: "old note",
    });
  });

  it("extracts #from:, #unread, #important flags and partial # autocomplete", () => {
    expect(
      parseUnifiedSearch("#in:email #from:alice@example.com #unread #important quarter report"),
    ).toEqual({
      scope: "email",
      from: "alice@example.com",
      unreadOnly: true,
      importantOnly: true,
      text: "quarter report",
      hashPrefix: null,
    });
    expect(parseUnifiedSearch("#in:")).toMatchObject({
      hashPrefix: "#in:",
      text: "",
    });
  });
});

describe("searchSettingsRegistry", () => {
  it("matches settings across canonical sections including hidden log toggles", () => {
    const diagHits = searchSettingsRegistry("session log");
    expect(diagHits[0]?.expandDisclosure).toBe("diag-logs");

    const auditHits = searchSettingsRegistry("activity log");
    expect(auditHits[0]?.expandDisclosure).toBe("mcp-audit");
  });
});

describe("TopSearchBar integration", () => {
  it("routes settings matches via onRouteSetting and forwards #from/#unread to search_messages", async () => {
    const searchCalls: Record<string, unknown>[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "search_messages") {
        searchCalls.push((args ?? {}) as Record<string, unknown>);
        return [];
      }
      return null;
    });

    const onRouteSetting = vi.fn();
    const { getByTestId, getByText } = render(
      <TopSearchBar
        commands={[]}
        accounts={accounts}
        alsoServer={false}
        onPickEmail={() => {}}
        onRouteSetting={onRouteSetting}
        onSelectAccount={() => {}}
      />,
    );

    const input = getByTestId("palette-input");
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "#in:settings theme" } });
    fireEvent.click(getByText("Theme").closest("button")!);
    expect(onRouteSetting).toHaveBeenCalledWith(
      expect.objectContaining({ id: "appearance-theme", section: "appearance" }),
    );

    fireEvent.focus(input);
    fireEvent.change(input, {
      target: { value: "#in:email #from:boss@co.com #unread budget" },
    });
    await waitFor(() => expect(searchCalls.length).toBeGreaterThan(0));
    expect(searchCalls.at(-1)).toMatchObject({
      query: "budget",
      from: "boss@co.com",
      unreadOnly: true,
      importantOnly: false,
    });
  });

  it("auto-fills scope token from active view, deletes token on one Backspace, and shows # filters only on #", async () => {
    const searchCalls: Record<string, unknown>[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "search_messages") {
        searchCalls.push((args ?? {}) as Record<string, unknown>);
        return [];
      }
      return null;
    });

    const { getByTestId, queryByTestId, queryByText, getByText } = render(
      <TopSearchBar
        commands={[{ id: "compose", label: "Compose", hint: "C", run: () => {} }]}
        accounts={accounts}
        alsoServer={false}
        searchContext={{
          inAllView: false,
          folder: "inbox",
          accountId: 7,
          accountEmail: "xyz@mail.com",
        }}
        onPickEmail={() => {}}
        onRouteSetting={() => {}}
        onSelectAccount={() => {}}
      />,
    );

    const input = getByTestId("palette-input") as HTMLInputElement;
    // Closed bar renders no permanent chip clutter
    expect(queryByTestId("search-scope-token")).toBeNull();

    // Opening search pre-fills `#in:email xyz@mail.com`
    fireEvent.focus(input);
    expect(getByTestId("search-scope-token").textContent).toContain(
      "#in:email xyz@mail.com",
    );
    expect(queryByText("Composeaction")).toBeNull();

    // One Backspace at caret 0 removes the scope token in one keystroke
    input.setSelectionRange?.(0, 0);
    fireEvent.keyDown(input, { key: "Backspace" });
    expect(queryByTestId("search-scope-token")).toBeNull();

    // Typing `#` shows filter autocomplete, selecting `#in:trash` applies token & forwards folderRole
    fireEvent.change(input, { target: { value: "#in:tr" } });
    fireEvent.click(getByText("#in:trash").closest("button")!);
    expect(getByTestId("search-scope-token").textContent).toContain("#in:trash");

    fireEvent.change(input, { target: { value: "deleted note" } });
    await waitFor(() => expect(searchCalls.length).toBeGreaterThan(0));
    expect(searchCalls.at(-1)).toMatchObject({
      query: "deleted note",
      folderRole: "trash",
    });
  });
});
