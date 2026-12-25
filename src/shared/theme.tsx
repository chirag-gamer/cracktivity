/**
 * Theming (FR-29, Phase 10 / D-054): Warm, toned-down VS Code Dark+ palette and
 * matching Warm Light parity resolved cleanly via FluentProvider + `data-theme`.
 */
import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from "react";
import {
  FluentProvider,
  createLightTheme,
  createDarkTheme,
  type BrandVariants,
  type Theme,
} from "@fluentui/react-components";
import { readLocalPref, writePref, syncDbPref } from "./prefs";
import { PALETTE_VAR_NAMES, paletteById, paletteVars, type Palette } from "./palettes";

export type ThemeMode = "light" | "dark";
/** "system" / "light" / "dark" (built-in cracktivity theme) or a named palette id (D-058). */
export type ThemeChoice = string;

const THEME_LOCAL_KEY = "cracktivity.theme";
const THEME_DB_KEY = "appearance.theme";
/** Pre-paint mirror for named palettes: `${mode} ${windowBg}` (read by index.html). */
const PAINT_LOCAL_KEY = "cracktivity.theme.paint";

export const isThemeChoice = (v: string): boolean =>
  v === "light" || v === "dark" || v === "system" || paletteById(v) !== undefined;

/**
 * Toned-down VS Code Dark+ steel-blue ramp on warm charcoal surfaces.
 * #3A6B94 with #F4F1EC ink achieves 5.02:1 WCAG AA contrast; hover #457AA6;
 * foreground link/focus #6DA4D4 clears >=4.79:1 across all elevated surfaces.
 */
const BRAND: BrandVariants = {
  10: "#121A22",
  20: "#1B2834",
  30: "#243647",
  40: "#2D455B",
  50: "#345470",
  60: "#2F5F87",
  70: "#35658C",
  80: "#3A6B94",
  90: "#457AA6",
  100: "#588CB8",
  110: "#6DA4D4",
  120: "#85B5DF",
  130: "#A0C7E9",
  140: "#BED9F2",
  150: "#DCEBF8",
  160: "#F4F1EC",
};

export const cracktivityDark: Theme = (() => {
  const base = createDarkTheme(BRAND);
  return {
    ...base,
    borderRadiusNone: "0px",
    borderRadiusSmall: "2px",
    borderRadiusMedium: "3px",
    borderRadiusLarge: "4px",
    borderRadiusXLarge: "4px",
    colorNeutralBackground1: "#1F1D1B",
    colorNeutralBackground1Hover: "#2E2B27",
    colorNeutralBackground1Selected: "#28323B",
    colorNeutralBackground2: "#181715",
    colorNeutralBackground2Hover: "#2E2B27",
    colorNeutralBackground2Selected: "#36322D",
    colorNeutralBackground3: "#22201E",
    colorNeutralBackground4: "#262421",
    colorNeutralBackground5: "#2C2926",
    colorNeutralBackground6: "#322F2B",
    colorNeutralForeground1: "#DDD8D0",
    colorNeutralForeground2: "#BAB3A9",
    colorNeutralForeground3: "#A39C92",
    colorNeutralStroke1: "#3A3631",
    colorNeutralStroke2: "#47423D",
    colorNeutralStrokeAccessible: "#A39C92",
    colorBrandBackground: "#3A6B94",
    colorBrandBackgroundHover: "#457AA6",
    colorBrandBackgroundPressed: "#588CB8",
    colorBrandBackgroundSelected: "#3A6B94",
    colorNeutralForegroundOnBrand: "#F4F1EC",
    colorBrandForeground1: "#6DA4D4",
    colorBrandForeground2: "#85B5DF",
    colorBrandStroke1: "#6DA4D4",
    colorBrandStroke2: "#85B5DF",
    colorCompoundBrandBackground: "#3A6B94",
    colorCompoundBrandBackgroundHover: "#457AA6",
    colorCompoundBrandBackgroundPressed: "#588CB8",
    colorCompoundBrandForeground1: "#6DA4D4",
    colorCompoundBrandStroke: "#6DA4D4",
    colorStrokeFocus2: "#6DA4D4",
  };
})();

/** Warm Light parity theme calibrated for crisp daylight readability. */
export const cracktivityLight: Theme = (() => {
  const base = createLightTheme(BRAND);
  return {
    ...base,
    borderRadiusNone: "0px",
    borderRadiusSmall: "2px",
    borderRadiusMedium: "3px",
    borderRadiusLarge: "4px",
    borderRadiusXLarge: "4px",
    colorNeutralBackground1: "#FAF8F5",
    colorNeutralBackground1Hover: "#EBE7E1",
    colorNeutralBackground1Selected: "#E4ECF4",
    colorNeutralBackground2: "#F3F1ED",
    colorNeutralBackground2Hover: "#EBE7E1",
    colorNeutralBackground2Selected: "#E8E4DC",
    colorNeutralBackground3: "#F0EDE8",
    colorNeutralBackground4: "#FFFFFF",
    colorNeutralForeground1: "#262320",
    colorNeutralForeground2: "#524D47",
    colorNeutralForeground3: "#69635B",
    colorNeutralStroke1: "#DCD7CE",
    colorNeutralStroke2: "#C7C1B7",
    colorNeutralStrokeAccessible: "#69635B",
    colorBrandBackground: "#2F5F87",
    colorBrandBackgroundHover: "#275175",
    colorBrandBackgroundPressed: "#243647",
    colorBrandBackgroundSelected: "#2F5F87",
    colorNeutralForegroundOnBrand: "#FAF8F5",
    colorBrandForeground1: "#2B5B84",
    colorBrandForeground2: "#243647",
    colorBrandStroke1: "#2B5B84",
    colorBrandStroke2: "#275175",
    colorCompoundBrandBackground: "#2F5F87",
    colorCompoundBrandBackgroundHover: "#275175",
    colorCompoundBrandBackgroundPressed: "#243647",
    colorCompoundBrandForeground1: "#2B5B84",
    colorCompoundBrandStroke: "#2B5B84",
    colorStrokeFocus2: "#2B5B84",
  };
})();

/** Fluent theme for a named palette: same radii as the built-in themes. */
export function fluentForPalette(p: Palette): Theme {
  const b = p.base;
  const base = p.mode === "dark" ? cracktivityDark : cracktivityLight;
  return {
    ...base,
    colorNeutralBackground1: b.list,
    colorNeutralBackground1Hover: b.hover,
    colorNeutralBackground1Selected: b.selected,
    colorNeutralBackground2: b.window,
    colorNeutralBackground2Hover: b.hover,
    colorNeutralBackground2Selected: b.selected,
    colorNeutralBackground3: b.reader,
    colorNeutralBackground4: b.elevated,
    colorNeutralBackground5: b.card,
    colorNeutralBackground6: b.input,
    colorNeutralForeground1: b.fg,
    colorNeutralForeground2: b.fg2,
    colorNeutralForeground3: b.muted,
    colorNeutralStroke1: b.border,
    colorNeutralStroke2: b.borderStrong,
    colorNeutralStrokeAccessible: b.muted,
    colorBrandBackground: b.accent,
    colorBrandBackgroundHover: b.accentHover,
    colorBrandBackgroundPressed: b.accentHover,
    colorBrandBackgroundSelected: b.accent,
    colorNeutralForegroundOnBrand: b.onAccent,
    colorBrandForeground1: b.accentFg,
    colorBrandForeground2: b.accentFg,
    colorBrandStroke1: b.accentFg,
    colorBrandStroke2: b.accentFg,
    colorCompoundBrandBackground: b.accent,
    colorCompoundBrandBackgroundHover: b.accentHover,
    colorCompoundBrandBackgroundPressed: b.accentHover,
    colorCompoundBrandForeground1: b.accentFg,
    colorCompoundBrandStroke: b.accentFg,
    colorStrokeFocus2: b.accentFg,
  };
}

const themeFor = (mode: ThemeMode, palette: Palette | undefined): Theme =>
  palette ? fluentForPalette(palette) : mode === "dark" ? cracktivityDark : cracktivityLight;

export const resolveMode = (choice: ThemeChoice, systemDark: boolean): ThemeMode => {
  if (choice === "light" || choice === "dark") return choice;
  const palette = paletteById(choice);
  if (palette) return palette.mode;
  return systemDark ? "dark" : "light";
};

const initialChoice = (): ThemeChoice => {
  const v = readLocalPref(THEME_LOCAL_KEY);
  return v !== null && isThemeChoice(v) ? v : "system";
};

const initialSystemDark = (): boolean =>
  typeof window.matchMedia === "function" &&
  window.matchMedia("(prefers-color-scheme: dark)").matches;

function useSystemMode(): ThemeMode {
  const [systemDark, setSystemDark] = useState(initialSystemDark);

  useEffect(() => {
    if (typeof window.matchMedia !== "function") return;
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => setSystemDark(mq.matches);
    apply();
    mq.addEventListener("change", apply);
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void import("@tauri-apps/api/window")
      .then(({ getCurrentWindow }) =>
        getCurrentWindow()
          .onThemeChanged(apply)
          .then((off) => {
            if (disposed) {
              void Promise.resolve(off()).catch(() => {});
            } else {
              unlisten = off;
            }
          })
          .catch(() => {}),
      )
      .catch(() => {});
    return () => {
      disposed = true;
      mq.removeEventListener("change", apply);
      unlisten?.();
    };
  }, []);

  return systemDark ? "dark" : "light";
}

interface ThemeChoiceApi {
  choice: ThemeChoice;
  mode: ThemeMode;
  setChoice: (c: ThemeChoice) => void;
}

const ChoiceContext = createContext<ThemeChoiceApi>({
  choice: "system",
  mode: "light",
  setChoice: () => {},
});

/** Wraps children in a FluentProvider following the user's theme choice. */
export function ThemeProvider({ children }: { children: React.ReactNode }) {
  const [choice, setChoiceState] = useState<ThemeChoice>(initialChoice);
  const system = useSystemMode();
  const mode = resolveMode(choice, system === "dark");
  const palette = paletteById(choice);

  useEffect(() => {
    syncDbPref(THEME_DB_KEY, THEME_LOCAL_KEY, (v) => {
      if (isThemeChoice(v)) setChoiceState(v);
    });
  }, []);

  useEffect(() => {
    const root = document.documentElement;
    root.setAttribute("data-theme", mode);
    root.style.colorScheme = mode;
    for (const name of PALETTE_VAR_NAMES) root.style.removeProperty(name);
    if (palette) {
      root.setAttribute("data-palette", palette.id);
      for (const [name, value] of Object.entries(paletteVars(palette))) {
        root.style.setProperty(name, value);
      }
    } else {
      root.removeAttribute("data-palette");
    }
    try {
      if (palette) localStorage.setItem(PAINT_LOCAL_KEY, `${palette.mode} ${palette.base.window}`);
      else localStorage.removeItem(PAINT_LOCAL_KEY);
    } catch {
      /* storage unavailable: the pre-paint falls back to light/dark */
    }
  }, [mode, palette]);

  const setChoice = useCallback((c: ThemeChoice) => {
    setChoiceState(c);
    writePref(THEME_DB_KEY, THEME_LOCAL_KEY, c);
  }, []);

  const ctxValue = useMemo(() => ({ choice, mode, setChoice }), [choice, mode, setChoice]);

  return (
    <ChoiceContext.Provider value={ctxValue}>
      <div className="provider-root">
        <FluentProvider theme={themeFor(mode, palette)}>{children}</FluentProvider>
      </div>
    </ChoiceContext.Provider>
  );
}

export function useThemeChoice(): ThemeChoiceApi {
  return useContext(ChoiceContext);
}
