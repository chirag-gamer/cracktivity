import { useEffect, useState } from "react";
import { Switch } from "@fluentui/react-components";
import { ipc } from "../../shared/ipc";
import { S } from "../../shared/strings";
import type { SettingsSectionProps } from "./types";

export function AboutSettings({
  title,
  subtitle,
  settings,
  set,
}: SettingsSectionProps) {
  const [version, setVersion] = useState("0.1.0");

  useEffect(() => {
    void ipc
      .appVersion()
      .then((v) => {
        if (v) setVersion(v);
      })
      .catch(() => {});
  }, []);

  return (
    <section
      role="tabpanel"
      aria-label={S.settingsAbout}
      className="settings-page-section"
    >
      <header className="settings-page-header">
        <h2 className="settings-page-title">{title}</h2>
        <p className="settings-page-subtitle">{subtitle}</p>
      </header>

      <h3 className="settings-group-heading">Application &amp; Updates</h3>
      <div className="settings-group-block">
        <div className="settings-row-item" data-testid="about-version">
          <div className="settings-row-info">
            <span className="settings-row-label">cracktivity</span>
            <span className="settings-row-desc">
              Local-first Windows email workbench · SQLCipher encrypted · Zero telemetry
            </span>
          </div>
          <div className="settings-row-control">
            <span className="audit-detail">v{version}</span>
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Check for signed updates</span>
            <span className="settings-row-desc">
              Allow manual update manifest checks from the allowlisted release endpoint.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["updates.check_enabled"] !== false}
              aria-label="Check for signed updates"
              data-testid="about-updates-check"
              onChange={(_, d) => void set("updates.check_enabled", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Open-source notices</span>
            <span className="settings-row-desc">
              Built with Tauri, Fluent UI, Dockview (MIT), ammonia, and SQLCipher. See THIRD-PARTY-NOTICES.md.
            </span>
          </div>
        </div>
      </div>
    </section>
  );
}
