import { Switch } from "@fluentui/react-components";
import { S } from "../../shared/strings";
import { UiSelect } from "../../shared/ui";
import type { SettingsSectionProps } from "./types";

export function ReadingSettings({
  title,
  subtitle,
  settings,
  set,
  bool,
}: SettingsSectionProps) {
  return (
    <section
      role="tabpanel"
      aria-label={S.settingsReading}
      className="settings-page-section"
    >
      <header className="settings-page-header">
        <h2 className="settings-page-title">{title}</h2>
        <p className="settings-page-subtitle">{subtitle}</p>
      </header>

      <h3 className="settings-group-heading">Email Rendering &amp; Read State</h3>
      <div className="settings-group-block">
        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="mark-read-delay">
              Mark as read delay
            </label>
            <span className="settings-row-desc">
              Wait before automatically marking an opened thread as read.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="mark-read-delay"
              testId="mail-mark-read-delay"
              value={String(settings["mail.mark_read_delay_ms"] ?? 0)}
              options={[
                { value: "0", label: "Immediately" },
                { value: "1000", label: "After 1 second" },
                { value: "3000", label: "After 3 seconds" },
              ]}
              onChange={(val) => void set("mail.mark_read_delay_ms", Number(val))}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">{S.mailAutoImages}</span>
            <span className="settings-row-desc">
              Automatically load remote images when opening emails (tracking pixels stay blocked).
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["mail.auto_load_remote_images"] !== false}
              aria-label={S.mailAutoImages}
              data-testid="mail-auto-images"
              onChange={(_, d) => void set("mail.auto_load_remote_images", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">{S.mailDarkAdapt}</span>
            <span className="settings-row-desc">
              Softly invert light-only email HTML when the app is in dark mode.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={bool("mail.dark_adapt")}
              aria-label={S.mailDarkAdapt}
              data-testid="mail-dark-adapt"
              onChange={(_, d) => void set("mail.dark_adapt", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Strip tracking pixels &amp; parameters</span>
            <span className="settings-row-desc">
              Sanitize known tracker URLs and pixel beacons in incoming HTML.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["privacy.blocklist_updates"] !== false}
              aria-label="Strip tracking pixels"
              data-testid="reading-tracker-blocking"
              onChange={(_, d) => void set("privacy.blocklist_updates", d.checked)}
            />
          </div>
        </div>
      </div>
    </section>
  );
}
