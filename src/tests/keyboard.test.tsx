/** L1: keyboard model (FR-30). the keymap contract, headless. */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render } from "@testing-library/react";
import React from "react";
import { useKeyboard, type KeyboardActions } from "../main/keyboard";
import { keyActionFor, type KeymapScheme } from "../main/keymap";

function makeActions() {
  const fns = {
    move: vi.fn(),
    open: vi.fn(),
    archive: vi.fn(),
    toggleUnread: vi.fn(),
    toggleStar: vi.fn(),
    focusSearch: vi.fn(),
    toggleOverlay: vi.fn(),
    togglePalette: vi.fn(),
    accountSlot: vi.fn(),
    escape: vi.fn(),
  };
  return { fns, actions: fns as unknown as KeyboardActions };
}

function mount(actions: KeyboardActions, enabled = true, scheme?: KeymapScheme) {
  render(
    React.createElement(() => {
      useKeyboard(actions, enabled, scheme);
      return React.createElement("input", { "aria-label": "entry" });
    }),
  );
}

function press(key: string, opts?: KeyboardEventInit, target?: HTMLElement) {
  (target ?? window).dispatchEvent(
    new KeyboardEvent("keydown", { key, bubbles: true, ...opts }),
  );
}

afterEach(cleanup);

describe("useKeyboard", () => {
  it("j/k and arrows move the selection", () => {
    const { fns, actions } = makeActions();
    mount(actions);
    press("j");
    press("ArrowDown");
    press("k");
    press("ArrowUp");
    expect(fns.move).toHaveBeenCalledTimes(4);
    expect(fns.move).toHaveBeenNthCalledWith(1, 1);
    expect(fns.move).toHaveBeenNthCalledWith(2, 1);
    expect(fns.move).toHaveBeenNthCalledWith(3, -1);
    expect(fns.move).toHaveBeenNthCalledWith(4, -1);
  });

  it("single-letter actions fire (Enter/e/u/s)", () => {
    const { fns, actions } = makeActions();
    mount(actions);
    press("Enter");
    press("e");
    press("u");
    press("s");
    expect(fns.open).toHaveBeenCalledTimes(1);
    expect(fns.archive).toHaveBeenCalledTimes(1);
    expect(fns.toggleUnread).toHaveBeenCalledTimes(1);
    expect(fns.toggleStar).toHaveBeenCalledTimes(1);
  });

  it("/ focuses search and ? opens the cheat sheet", () => {
    const { fns, actions } = makeActions();
    mount(actions);
    press("/");
    press("?");
    expect(fns.focusSearch).toHaveBeenCalledTimes(1);
    expect(fns.toggleOverlay).toHaveBeenCalledTimes(1);
  });

  it("Ctrl+K opens the palette; Ctrl+1..9 switch accounts (FR-4)", () => {
    const { fns, actions } = makeActions();
    mount(actions);
    press("k", { ctrlKey: true });
    press("2", { ctrlKey: true });
    press("9", { ctrlKey: true });
    expect(fns.togglePalette).toHaveBeenCalledTimes(1);
    expect(fns.accountSlot).toHaveBeenNthCalledWith(1, 2);
    expect(fns.accountSlot).toHaveBeenNthCalledWith(2, 9);
    // Plain ctrl+k without preventDefault leaks: assert it did not double-fire.
    expect(fns.move).not.toHaveBeenCalled();
  });

  it("Escape passes through even while typing; letters do not", () => {
    const { fns, actions } = makeActions();
    mount(actions);
    const input = document.querySelector("input")!;
    input.focus();
    press("Escape", undefined, input);
    expect(fns.escape).toHaveBeenCalledTimes(1);
    press("j", undefined, input);
    expect(fns.move).not.toHaveBeenCalled();
  });

  it("can be disabled (for overlays that own their keys)", () => {
    const { fns, actions } = makeActions();
    mount(actions, false);
    press("j");
    expect(fns.move).not.toHaveBeenCalled();
  });

  // FR-30 AC (Phase 5): the Gmail-style scheme aliases y → archive; the
  // cracktivity scheme leaves y unbound.
  it("gmail-style scheme aliases y to archive; cracktivity leaves y unbound", () => {
    expect(keyActionFor("gmail", "y")).toBe("archive");
    expect(keyActionFor("cracktivity", "y")).toBeUndefined();
    expect(keyActionFor("gmail", "e")).toBe("archive");

    const { fns, actions } = makeActions();
    mount(actions, true, "gmail" as KeymapScheme);
    press("y");
    expect(fns.archive).toHaveBeenCalledTimes(1);
    press("e");
    expect(fns.archive).toHaveBeenCalledTimes(2);
  });

  it("scheme keys stay suppressed while typing", () => {
    const { fns, actions } = makeActions();
    mount(actions, true, "gmail" as KeymapScheme);
    const input = document.querySelector("input")!;
    input.focus();
    press("y", undefined, input);
    expect(fns.archive).not.toHaveBeenCalled();
  });

  it("skips Enter and single-letter shortcuts when target is a button, link, select, or inside a dialog", () => {
    const { fns, actions } = makeActions();
    render(
      React.createElement(() => {
        useKeyboard(actions, true, "cracktivity");
        return React.createElement(
          "div",
          null,
          React.createElement("button", { type: "button" }, "Act"),
          React.createElement("div", { role: "dialog" }, React.createElement("span", null, "In dialog")),
        );
      }),
    );
    const btn = document.querySelector("button")!;
    press("Enter", undefined, btn);
    press("j", undefined, btn);
    expect(fns.open).not.toHaveBeenCalled();
    expect(fns.move).not.toHaveBeenCalled();

    const dlgChild = document.querySelector('[role="dialog"] span') as HTMLElement;
    press("e", undefined, dlgChild);
    expect(fns.archive).not.toHaveBeenCalled();
  });
});
