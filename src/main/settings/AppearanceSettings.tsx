import { Switch } from "@fluentui/react-components";
import { S } from "../../shared/strings";
import { PALETTES } from "../../shared/palettes";
import {
  cracktivityDark,
  cracktivityLight,
  useThemeChoice,
  type ThemeChoice,
} from "../../shared/theme";
import { UiSelect } from "../../shared/ui";
import type { SettingsSectionProps } from "./types";

export function AppearanceSettings({
  title,
  subtitle,
  settings,
  set,
  bool,
  str,
}: SettingsSectionProps) {
  const { choice, setChoice } = useThemeChoice();

  return (
    <section
      role="tabpanel"
      aria-label={S.settingsAppearance}
      className="settings-page-section"
    >
      <header className="settings-page-header">
        <h2 className="settings-page-title">{title}</h2>
        <p className="settings-page-subtitle">{subtitle}</p>
      </header>

      <h3 className="settings-group-heading">Theme &amp; Display</h3>
      <div className="settings-group-block">
        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="theme-choice">
              {S.themeChoice}
            </label>
            <span className="settings-row-desc">
              Warm VS Code dark mode, crisp light mode, follow Windows, or a color theme.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="theme-choice"
              testId="theme-choice"
              value={choice}
              options={[
                { value: "system", label: S.themeSystem, badge: "Auto" },
                { value: "light", label: S.themeLight },
                { value: "dark", label: S.themeDark },
                ...PALETTES.map((p) => ({ value: p.id, label: p.label })),
              ]}
              onChange={(val) => setChoice(val as ThemeChoice)}
            />
          </div>
        </div>

        <div className="settings-row-item settings-row-item--stacked">
          <div className="settings-row-info">
            <span className="settings-row-label" id="theme-gallery-label">
              {S.themeGallery}
            </span>
            <span className="settings-row-desc">{S.themeGalleryDesc}</span>
          </div>
          <div
            className="theme-gallery"
            role="radiogroup"
            aria-labelledby="theme-gallery-label"
            data-testid="theme-gallery"
          >
            {[
              ...[cracktivityDark, cracktivityLight].map((th, i) => ({
                id: i === 0 ? "dark" : "light",
                label: `${S.themeBuiltIn} ${i === 0 ? S.themeDark : S.themeLight}`,
                colors: [
                  th.colorNeutralBackground2,
                  th.colorNeutralBackground1,
                  th.colorBrandBackground,
                  th.colorNeutralForeground1,
                ],
              })),
              ...PALETTES.map((p) => ({
                id: p.id,
                label: p.label,
                colors: [p.base.window, p.base.list, p.base.accent, p.base.fg],
              })),
            ].map((t) => (
              <button
                key={t.id}
                type="button"
                role="radio"
                aria-checked={choice === t.id}
                className="theme-swatch"
                data-testid={`theme-swatch-${t.id}`}
                onClick={() => setChoice(t.id)}
              >
                <span
                  className="theme-swatch-preview"
                  style={{ background: t.colors[0] }}
                  aria-hidden="true"
                >
                  <span className="theme-swatch-pane" style={{ background: t.colors[1] }}>
                    <span className="theme-swatch-line" style={{ background: t.colors[3] }} />
                    <span
                      className="theme-swatch-line theme-swatch-line--short"
                      style={{ background: t.colors[3] }}
                    />
                    <span className="theme-swatch-accent" style={{ background: t.colors[2] }} />
                  </span>
                </span>
                <span className="theme-swatch-label">{t.label}</span>
              </button>
            ))}
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="appearance-density">
              List density
            </label>
            <span className="settings-row-desc">
              Adjust row spacing in the message list.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="appearance-density"
              testId="appearance-density"
              value={str("appearance.density") || "comfortable"}
              options={[
                { value: "comfortable", label: "Comfortable" },
                { value: "compact", label: "Compact" },
              ]}
              onChange={(val) => void set("appearance.density", val)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="appearance-zoom">
              Interface zoom
            </label>
            <span className="settings-row-desc">
              Scale text and chrome size across the main window.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="appearance-zoom"
              testId="appearance-zoom"
              value={String(settings["appearance.zoom"] ?? 100)}
              options={[
                { value: "90", label: "90%" },
                { value: "100", label: "100% (Default)" },
                { value: "110", label: "110%" },
                { value: "125", label: "125%" },
              ]}
              onChange={(val) => void set("appearance.zoom", Number(val))}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="appearance-preview-lines">
              Snippet preview lines
            </label>
            <span className="settings-row-desc">
              Number of preview lines shown under each thread subject.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="appearance-preview-lines"
              testId="appearance-preview-lines"
              value={String(settings["appearance.preview_lines"] ?? 1)}
              options={[
                { value: "0", label: "Off (subject only)" },
                { value: "1", label: "1 line" },
                { value: "2", label: "2 lines" },
                { value: "3", label: "3 lines" },
              ]}
              onChange={(val) => void set("appearance.preview_lines", Number(val))}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Show sender avatars</span>
            <span className="settings-row-desc">
              Display monogram avatars next to thread rows.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["appearance.show_avatars"] !== false}
              aria-label="Show sender avatars"
              data-testid="appearance-show-avatars"
              onChange={(_, d) => void set("appearance.show_avatars", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Reduce motion</span>
            <span className="settings-row-desc">
              Minimize transitions and UI animations.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={bool("appearance.reduce_motion")}
              aria-label="Reduce motion"
              data-testid="appearance-reduce-motion"
              onChange={(_, d) => void set("appearance.reduce_motion", d.checked)}
            />
          </div>
        </div>
      </div>
    </section>
  );
}
