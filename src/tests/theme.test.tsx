/** L1: theme choice resolution (Phase 5/D-040). provider + document surface. */
import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, render } from "@testing-library/react";
import React from "react";
import {
  ThemeProvider,
  cracktivityDark,
  cracktivityLight,
  resolveMode,
  useThemeChoice,
} from "../shared/theme";

afterEach(() => {
  cleanup();
  localStorage.clear();
  document.documentElement.removeAttribute("data-theme");
  document.documentElement.removeAttribute("data-palette");
  document.documentElement.removeAttribute("style");
});

describe("named color themes (D-058)", () => {
  it("a palette id resolves to its own mode regardless of the OS", () => {
    expect(resolveMode("dracula", false)).toBe("dark");
    expect(resolveMode("github-light", true)).toBe("light");
  });

  it("applies palette tokens to the document and clears them on switching back", async () => {
    const { mockIPC } = await import("@tauri-apps/api/mocks");
    mockIPC(() => undefined);
    localStorage.setItem("cracktivity.theme", "nord");
    let setChoiceRef: ((c: string) => void) | null = null;
    function Consumer() {
      setChoiceRef = useThemeChoice().setChoice;
      return null;
    }
    render(React.createElement(ThemeProvider, null, React.createElement(Consumer)));
    const root = document.documentElement;
    expect(root.getAttribute("data-theme")).toBe("dark");
    expect(root.getAttribute("data-palette")).toBe("nord");
    expect(root.style.getPropertyValue("--bg-list")).toBe("#2E3440");
    expect(localStorage.getItem("cracktivity.theme.paint")).toBe("dark #272C36");

    act(() => setChoiceRef!("light"));
    expect(root.getAttribute("data-theme")).toBe("light");
    expect(root.hasAttribute("data-palette")).toBe(false);
    expect(root.style.getPropertyValue("--bg-list")).toBe("");
    expect(localStorage.getItem("cracktivity.theme.paint")).toBeNull();
  });

  it("an unknown persisted value falls back to system", () => {
    localStorage.setItem("cracktivity.theme", "not-a-theme");
    render(React.createElement(ThemeProvider, null, "x"));
    expect(document.documentElement.getAttribute("data-theme")).toBe("light");
    expect(document.documentElement.hasAttribute("data-palette")).toBe(false);
  });
});

describe("resolveMode", () => {
  it("system follows the OS preference", () => {
    expect(resolveMode("system", true)).toBe("dark");
    expect(resolveMode("system", false)).toBe("light");
  });
  it("light/dark override the OS preference", () => {
    expect(resolveMode("dark", false)).toBe("dark");
    expect(resolveMode("light", true)).toBe("light");
  });
});

describe("ThemeProvider", () => {
  it("defaults to system when nothing is persisted", () => {
    render(React.createElement(ThemeProvider, null, "x"));
    // matchMedia is absent in jsdom → system resolves light.
    expect(document.documentElement.getAttribute("data-theme")).toBe("light");
  });

  it("applies the persisted choice to the document at first render", () => {
    localStorage.setItem("cracktivity.theme", "dark");
    render(React.createElement(ThemeProvider, null, "x"));
    expect(document.documentElement.getAttribute("data-theme")).toBe("dark");
    expect(document.documentElement.style.colorScheme).toBe("dark");
  });

  it("setChoice persists to localStorage, the DB, and the document", async () => {
    const calls: Array<[string, unknown]> = [];
    const { mockIPC } = await import("@tauri-apps/api/mocks");
    mockIPC((cmd, args) => {
      if (cmd === "set_setting")
        calls.push([
          (args as { key: string; value: unknown }).key,
          (args as { key: string; value: unknown }).value,
        ]);
      return undefined;
    });
    let setChoiceRef: ((c: "dark") => void) | null = null;
    function Consumer() {
      const { choice, setChoice } = useThemeChoice();
      setChoiceRef = setChoice;
      return React.createElement("div", { "data-testid": "choice" }, choice);
    }
    render(React.createElement(ThemeProvider, null, React.createElement(Consumer)));
    expect(document.querySelector('[data-testid="choice"]')!.textContent).toBe("system");
    act(() => setChoiceRef!("dark"));
    expect(localStorage.getItem("cracktivity.theme")).toBe("dark");
    expect(document.documentElement.getAttribute("data-theme")).toBe("dark");
    expect(calls).toContainEqual(["appearance.theme", "dark"]);
  });

  it("enforces warm toned-down VS Code dark+ & warm light parity with 2-4px Fluent radii", () => {
    expect(cracktivityDark.colorNeutralBackground1).toBe("#1F1D1B");
    expect(cracktivityDark.colorNeutralBackground2).toBe("#181715");
    expect(cracktivityDark.colorNeutralForeground1).toBe("#DDD8D0");
    expect(cracktivityDark.colorBrandBackground).toBe("#3A6B94");
    expect(cracktivityDark.colorNeutralForegroundOnBrand).toBe("#F4F1EC");
    expect(cracktivityDark.borderRadiusSmall).toBe("2px");
    expect(cracktivityDark.borderRadiusLarge).toBe("4px");

    expect(cracktivityLight.colorNeutralBackground1).toBe("#FAF8F5");
    expect(cracktivityLight.colorNeutralBackground2).toBe("#F3F1ED");
    expect(cracktivityLight.colorNeutralForeground1).toBe("#262320");
    expect(cracktivityLight.colorBrandBackground).toBe("#2F5F87");
    expect(cracktivityLight.colorNeutralForegroundOnBrand).toBe("#FAF8F5");

    const { container, unmount } = render(
      React.createElement(
        ThemeProvider,
        null,
        React.createElement("div", { "data-testid": "themed" }, "ok"),
      ),
    );
    expect(container.querySelector(".fui-FluentProvider")).not.toBeNull();
    unmount();
  });
});
