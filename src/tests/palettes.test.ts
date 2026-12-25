/** L1: named color themes (D-058) — WCAG AA on every surface they paint. */
import { describe, expect, it } from "vitest";
import { PALETTES, PALETTE_VAR_NAMES, paletteById, paletteVars } from "../shared/palettes";

const lum = (hex: string): number => {
  const n = parseInt(hex.slice(1), 16);
  const ch = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * ch[0] + 0.7152 * ch[1] + 0.0722 * ch[2];
};

const contrast = (a: string, b: string): number => {
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

describe("named palettes", () => {
  it("ships 10 themes with unique ids and both modes", () => {
    expect(PALETTES).toHaveLength(10);
    expect(new Set(PALETTES.map((p) => p.id)).size).toBe(10);
    expect(PALETTES.some((p) => p.mode === "light")).toBe(true);
    expect(PALETTES.some((p) => p.mode === "dark")).toBe(true);
    expect(paletteById("dracula")?.label).toBe("Dracula");
    expect(paletteById("nope")).toBeUndefined();
  });

  it("every palette sets the same complete token set", () => {
    for (const p of PALETTES) {
      expect(Object.keys(paletteVars(p))).toEqual(PALETTE_VAR_NAMES);
    }
  });

  it("the Rust pre-paint mapping (lib.rs palette_mode) lists every palette with its mode", async () => {
    const { readFileSync } = await import("node:fs");
    const src = readFileSync("src-tauri/src/lib.rs", "utf8");
    const fn = src.slice(src.indexOf("fn palette_mode"), src.indexOf("fn profile_dir"));
    const lightArm = fn.slice(0, fn.indexOf("Theme::Light"));
    const darkArm = fn.slice(fn.indexOf("Theme::Light"), fn.indexOf("Theme::Dark"));
    for (const p of PALETTES) {
      expect(p.mode === "light" ? lightArm : darkArm).toContain(`"${p.id}"`);
    }
  });

  for (const p of PALETTES) {
    it(`${p.label} meets WCAG AA (4.5:1) for text`, () => {
      const b = p.base;
      const failures: string[] = [];
      const check = (fg: string, bg: string, what: string) => {
        const r = contrast(fg, bg);
        if (r < 4.5) failures.push(`${what}: ${fg} on ${bg} = ${r.toFixed(2)}`);
      };
      const surfaces = {
        window: b.window,
        list: b.list,
        reader: b.reader,
        elevated: b.elevated,
        card: b.card,
        hover: b.hover,
      };
      for (const [name, bg] of Object.entries(surfaces)) {
        check(b.fg, bg, `fg/${name}`);
        check(b.fg2, bg, `fg2/${name}`);
        check(b.muted, bg, `muted/${name}`);
        check(b.accentFg, bg, `accentFg/${name}`);
      }
      check(b.fg, b.selected, "fg/selected");
      check(b.fg2, b.selected, "fg2/selected");
      check(b.onAccent, b.accent, "onAccent/accent");
      check(b.onAccent, b.accentHover, "onAccent/accentHover");
      for (const [name, c] of Object.entries({
        success: b.success,
        warning: b.warning,
        error: b.error,
        star: b.star,
      })) {
        check(c, b.list, `${name}/list`);
        check(c, b.card, `${name}/card`);
      }
      expect(failures).toEqual([]);
    });
  }
});
