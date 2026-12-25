import { Switch } from "@fluentui/react-components";
import { S } from "../../shared/strings";
import { UiButton, UiSelect } from "../../shared/ui";
import { WORKSPACE_STORAGE_KEY } from "../workspace/DockShell";
import type { SettingsSectionProps } from "./types";

export function LayoutSettings({
  title,
  subtitle,
  settings,
  set,
  str,
}: SettingsSectionProps) {
  return (
    <section
      role="tabpanel"
      aria-label={S.settingsLayout}
      className="settings-page-section"
    >
      <header className="settings-page-header">
        <h2 className="settings-page-title">{title}</h2>
        <p className="settings-page-subtitle">{subtitle}</p>
      </header>

      <h3 className="settings-group-heading">Panes &amp; Reading Surface</h3>
      <div className="settings-group-block">
        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="layout-default-preset">
              Default split-view preset
            </label>
            <span className="settings-row-desc">
              Grid arrangement used when resetting multi-pane Split View.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="layout-default-preset"
              testId="layout-default-preset"
              value={str("layout.default_preset") || "auto"}
              options={[
                { value: "auto", label: "Auto by pane count (2-top + 3-bottom)" },
                { value: "columns", label: "Side-by-side columns" },
              ]}
              onChange={(val) => void set("layout.default_preset", val)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="layout-reading-pane">
              Reading pane position
            </label>
            <span className="settings-row-desc">
              Show the message reader beside or below the thread list.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="layout-reading-pane"
              testId="layout-reading-pane"
              value={str("layout.reading_pane") || "right"}
              options={[
                { value: "right", label: "Right (Default)" },
                { value: "bottom", label: "Bottom" },
                { value: "off", label: "Hidden" },
              ]}
              onChange={(val) => void set("layout.reading_pane", val)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Conversation grouping</span>
            <span className="settings-row-desc">
              Group related replies into threaded conversations.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["layout.conversation_view"] !== false}
              aria-label="Conversation grouping"
              data-testid="layout-conversation-view"
              onChange={(_, d) => void set("layout.conversation_view", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Reset saved split workspace</span>
            <span className="settings-row-desc">
              Clear saved split pane arrangement and return to defaults.
            </span>
          </div>
          <div className="settings-row-control">
            <UiButton
              variant="secondary"
              size="sm"
              data-testid="layout-reset-btn"
              onClick={() => {
                try {
                  localStorage.removeItem(WORKSPACE_STORAGE_KEY);
                } catch {
                  // Ignore storage errors
                }
              }}
            >
              {S.resetLayout}
            </UiButton>
          </div>
        </div>
      </div>
    </section>
  );
}
