/**
 * Named color themes (D-058): popular VS Code palettes mapped onto the
 * cracktivity design tokens. Base colors come from each theme's official
 * palette; secondary text and status colors are nudged where the original
 * value misses WCAG AA (4.5:1) on our surfaces — `palettes.test.ts` enforces it.
 */

export type PaletteMode = "light" | "dark";

/** The small set of colors a palette defines; every token derives from it. */
export interface PaletteBase {
  window: string; // app chrome, rail
  list: string; // message list, main surface
  reader: string; // reading pane
  elevated: string; // modals, menus
  card: string; // cards, pills
  hover: string;
  selected: string;
  input: string;
  border: string;
  borderStrong: string;
  fg: string;
  fg2: string;
  muted: string;
  disabled: string;
  accent: string; // filled buttons
  accentHover: string;
  accentFg: string; // accent used as text / focus ring
  onAccent: string; // text on filled buttons
  success: string;
  warning: string;
  error: string;
  star: string;
}

export interface Palette {
  id: string;
  label: string;
  mode: PaletteMode;
  /** Upstream project the colors come from (credited in THIRD-PARTY-NOTICES). */
  source: string;
  base: PaletteBase;
}

export const PALETTES: readonly Palette[] = [
  {
    id: "one-dark-pro",
    label: "One Dark Pro",
    mode: "dark",
    source: "Binaryify/OneDark-Pro",
    base: {
      window: "#21252B",
      list: "#282C34",
      reader: "#282C34",
      elevated: "#2C313A",
      card: "#2F343E",
      hover: "#353B45",
      selected: "#3E4451",
      input: "#2F343E",
      border: "#3A3F4B",
      borderStrong: "#4B5263",
      fg: "#D7DAE0",
      fg2: "#ABB2BF",
      muted: "#A0A8B7",
      disabled: "#5C6370",
      accent: "#61AFEF",
      accentHover: "#7BBEF2",
      accentFg: "#61AFEF",
      onAccent: "#1E2227",
      success: "#98C379",
      warning: "#E5C07B",
      error: "#EF8890",
      star: "#E5C07B",
    },
  },
  {
    id: "dracula",
    label: "Dracula",
    mode: "dark",
    source: "dracula/visual-studio-code",
    base: {
      window: "#21222C",
      list: "#282A36",
      reader: "#282A36",
      elevated: "#303241",
      card: "#343746",
      hover: "#363849",
      selected: "#44475A",
      input: "#343746",
      border: "#3B3E50",
      borderStrong: "#4F5268",
      fg: "#F8F8F2",
      fg2: "#E2E2DC",
      muted: "#B4BAD6",
      disabled: "#6272A4",
      accent: "#BD93F9",
      accentHover: "#CBA8FA",
      accentFg: "#BD93F9",
      onAccent: "#21222C",
      success: "#50FA7B",
      warning: "#FFB86C",
      error: "#FF7A7A",
      star: "#F1FA8C",
    },
  },
  {
    id: "github-dark",
    label: "GitHub Dark",
    mode: "dark",
    source: "primer/github-vscode-theme",
    base: {
      window: "#010409",
      list: "#0D1117",
      reader: "#0D1117",
      elevated: "#161B22",
      card: "#161B22",
      hover: "#1C2129",
      selected: "#21262D",
      input: "#0D1117",
      border: "#30363D",
      borderStrong: "#484F58",
      fg: "#E6EDF3",
      fg2: "#C9D1D9",
      muted: "#959EA8",
      disabled: "#6E7681",
      accent: "#1F6FEB",
      accentHover: "#1A5FCC",
      accentFg: "#58A6FF",
      onAccent: "#FFFFFF",
      success: "#3FB950",
      warning: "#D29922",
      error: "#F85149",
      star: "#E3B341",
    },
  },
  {
    id: "github-light",
    label: "GitHub Light",
    mode: "light",
    source: "primer/github-vscode-theme",
    base: {
      window: "#F6F8FA",
      list: "#FFFFFF",
      reader: "#FFFFFF",
      elevated: "#FFFFFF",
      card: "#F6F8FA",
      hover: "#EAEEF2",
      selected: "#E1E6EB",
      input: "#FFFFFF",
      border: "#D0D7DE",
      borderStrong: "#AFB8C1",
      fg: "#1F2328",
      fg2: "#424A53",
      muted: "#59636E",
      disabled: "#8C959F",
      accent: "#0969DA",
      accentHover: "#0860CA",
      accentFg: "#0860CA",
      onAccent: "#FFFFFF",
      success: "#1A7F37",
      warning: "#9A6700",
      error: "#CF222E",
      star: "#9A6700",
    },
  },
  {
    id: "tokyo-night",
    label: "Tokyo Night",
    mode: "dark",
    source: "tokyo-night/tokyo-night-vscode-theme",
    base: {
      window: "#16161E",
      list: "#1A1B26",
      reader: "#1A1B26",
      elevated: "#1F2335",
      card: "#222436",
      hover: "#292E42",
      selected: "#283457",
      input: "#1F2335",
      border: "#292E42",
      borderStrong: "#3B4261",
      fg: "#C0CAF5",
      fg2: "#A9B1D6",
      muted: "#9AA2C8",
      disabled: "#545C7E",
      accent: "#7AA2F7",
      accentHover: "#8DB0FF",
      accentFg: "#7AA2F7",
      onAccent: "#16161E",
      success: "#9ECE6A",
      warning: "#E0AF68",
      error: "#F7768E",
      star: "#E0AF68",
    },
  },
  {
    id: "catppuccin-mocha",
    label: "Catppuccin Mocha",
    mode: "dark",
    source: "catppuccin/vscode",
    base: {
      window: "#181825",
      list: "#1E1E2E",
      reader: "#1E1E2E",
      elevated: "#26263A",
      card: "#313244",
      hover: "#3A3B50",
      selected: "#45475A",
      input: "#313244",
      border: "#45475A",
      borderStrong: "#585B70",
      fg: "#CDD6F4",
      fg2: "#BAC2DE",
      muted: "#ACB3CE",
      disabled: "#6C7086",
      accent: "#CBA6F7",
      accentHover: "#D7BAF9",
      accentFg: "#CBA6F7",
      onAccent: "#1E1E2E",
      success: "#A6E3A1",
      warning: "#FAB387",
      error: "#F38BA8",
      star: "#F9E2AF",
    },
  },
  {
    id: "catppuccin-latte",
    label: "Catppuccin Latte",
    mode: "light",
    source: "catppuccin/vscode",
    base: {
      window: "#E6E9EF",
      list: "#EFF1F5",
      reader: "#F7F8FA",
      elevated: "#F7F8FA",
      card: "#E6E9EF",
      hover: "#DCE0E8",
      selected: "#D5D9E3",
      input: "#FFFFFF",
      border: "#CCD0DA",
      borderStrong: "#ACB0BE",
      fg: "#4C4F69",
      fg2: "#4C4F69",
      muted: "#525570",
      disabled: "#8C8FA1",
      accent: "#7A2FDB",
      accentHover: "#6C25C8",
      accentFg: "#7A2FDB",
      onAccent: "#FFFFFF",
      success: "#276F19",
      warning: "#8F5410",
      error: "#C00D33",
      star: "#8F5410",
    },
  },
  {
    id: "nord",
    label: "Nord",
    mode: "dark",
    source: "nordtheme/visual-studio-code",
    base: {
      window: "#272C36",
      list: "#2E3440",
      reader: "#2E3440",
      elevated: "#353B48",
      card: "#3B4252",
      hover: "#3F4758",
      selected: "#4C566A",
      input: "#3B4252",
      border: "#434C5E",
      borderStrong: "#4C566A",
      fg: "#ECEFF4",
      fg2: "#E5E9F0",
      muted: "#C8CEDA",
      disabled: "#6C7891",
      accent: "#88C0D0",
      accentHover: "#8FBCBB",
      accentFg: "#88C0D0",
      onAccent: "#2E3440",
      success: "#A3BE8C",
      warning: "#EBCB8B",
      error: "#EA9BA1",
      star: "#EBCB8B",
    },
  },
  {
    id: "solarized-light",
    label: "Solarized Light",
    mode: "light",
    source: "altercation/solarized",
    base: {
      window: "#EEE8D5",
      list: "#FDF6E3",
      reader: "#FDF6E3",
      elevated: "#FFFBF0",
      card: "#F5EEDB",
      hover: "#EEE8D5",
      selected: "#E6DFC8",
      input: "#FFFDF6",
      border: "#E0D9C3",
      borderStrong: "#C9C2AC",
      fg: "#073642",
      fg2: "#3F555C",
      muted: "#4C6168",
      disabled: "#93A1A1",
      accent: "#1D6CA4",
      accentHover: "#175B8C",
      accentFg: "#1D6CA4",
      onAccent: "#FFFFFF",
      success: "#556300",
      warning: "#865F00",
      error: "#B5221F",
      star: "#865F00",
    },
  },
  {
    id: "gruvbox-dark",
    label: "Gruvbox Dark",
    mode: "dark",
    source: "jdinhify/vscode-theme-gruvbox",
    base: {
      window: "#1D2021",
      list: "#282828",
      reader: "#282828",
      elevated: "#32302F",
      card: "#3C3836",
      hover: "#45403D",
      selected: "#504945",
      input: "#3C3836",
      border: "#45403D",
      borderStrong: "#665C54",
      fg: "#EBDBB2",
      fg2: "#D5C4A1",
      muted: "#C7B99D",
      disabled: "#7C6F64",
      accent: "#FABD2F",
      accentHover: "#FBC94F",
      accentFg: "#FABD2F",
      onAccent: "#282828",
      success: "#B8BB26",
      warning: "#FE8019",
      error: "#FC8A7C",
      star: "#FABD2F",
    },
  },
];

export const paletteById = (id: string): Palette | undefined => PALETTES.find((p) => p.id === id);

const hexRgb = (hex: string): [number, number, number] => {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};

const rgba = (hex: string, a: number): string => {
  const [r, g, b] = hexRgb(hex);
  return `rgba(${r}, ${g}, ${b}, ${a})`;
};

/** Mixes `top` over `bottom` at weight `w` (0..1) → opaque hex. */
export const mix = (top: string, bottom: string, w: number): string => {
  const a = hexRgb(top);
  const b = hexRgb(bottom);
  return (
    "#" +
    a
      .map((c, i) =>
        Math.round(c * w + b[i] * (1 - w))
          .toString(16)
          .padStart(2, "0"),
      )
      .join("")
      .toUpperCase()
  );
};

/** Every CSS custom property in `global.css` a palette overrides. */
export function paletteVars(p: Palette): Record<string, string> {
  const b = p.base;
  const dark = p.mode === "dark";
  const tint = mix(b.accentFg, b.list, dark ? 0.16 : 0.12);
  return {
    "--bg-window": b.window,
    "--bg-chrome": b.window,
    "--bg-rail": b.window,
    "--bg-canvas": b.window,
    "--bg-list": b.list,
    "--bg-middle": b.list,
    "--bg-reader": b.reader,
    "--bg-modal": b.elevated,
    "--bg-card": b.card,
    "--bg-card-hover": b.hover,
    "--bg-hover": b.hover,
    "--bg-selected": b.selected,
    "--bg-selected-accent": tint,
    "--bg-card-selected": tint,
    "--bg-elevated": b.elevated,
    "--bg-pill": b.card,
    "--bg-pill-hover": b.selected,
    "--bg-input": b.input,
    "--bg-well": b.list,
    "--bg-overlay": dark ? "rgba(0, 0, 0, 0.6)" : rgba(b.fg, 0.32),
    "--fg-primary": b.fg,
    "--fg-secondary": b.fg2,
    "--fg-muted": b.muted,
    "--fg-disabled": b.disabled,
    "--border-subtle": mix(b.border, b.list, 0.6),
    "--border-card": b.border,
    "--border-default": b.border,
    "--border-control": b.borderStrong,
    "--border-strong": b.borderStrong,
    "--border-focus": b.accentFg,
    "--accent": b.accent,
    "--accent-hover": b.accentHover,
    "--accent-pressed": mix(b.accent, "#000000", 0.85),
    "--accent-fg": b.accentFg,
    "--accent-text": b.accentFg,
    "--accent-tint": tint,
    "--on-accent": b.onAccent,
    "--fg-on-accent": b.onAccent,
    "--accent-subtle": rgba(b.accentFg, dark ? 0.14 : 0.12),
    "--accent-subtle-hover": rgba(b.accentFg, dark ? 0.22 : 0.2),
    "--accent-border": rgba(b.accentFg, 0.45),
    "--compose-bg": b.accent,
    "--compose-bg-hover": b.accentHover,
    "--compose-fg": b.onAccent,
    "--compose-kbd-bg": rgba(b.onAccent, 0.16),
    "--compose-kbd-border": rgba(b.onAccent, 0.32),
    "--ai-bg": tint,
    "--ai-bg-hover": mix(b.accentFg, b.list, dark ? 0.24 : 0.18),
    "--ai-fg": b.accentFg,
    "--ai-border": rgba(b.accentFg, 0.4),
    "--success-fg": b.success,
    "--status-success": b.success,
    "--status-success-bg": rgba(b.success, dark ? 0.14 : 0.12),
    "--warning-fg": b.warning,
    "--status-warning": b.warning,
    "--status-warning-bg": rgba(b.warning, dark ? 0.14 : 0.12),
    "--error-fg": b.error,
    "--status-danger": b.error,
    "--status-danger-fill": mix(b.error, b.card, dark ? 0.22 : 0.16),
    "--status-danger-bg": rgba(b.error, dark ? 0.15 : 0.12),
    "--star-color": b.star,
  };
}

/** All property names any palette may set (used to clear them on switch). */
export const PALETTE_VAR_NAMES: readonly string[] = Object.keys(paletteVars(PALETTES[0]));
