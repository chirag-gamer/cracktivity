import { Switch } from "@fluentui/react-components";
import { ipc } from "../../shared/ipc";
import { S } from "../../shared/strings";
import { UiSelect } from "../../shared/ui";
import { RulesView } from "../RulesView";
import { ScreenerView } from "../ScreenerView";
import type { SettingsSectionProps } from "./types";

export function InboxRulesSettings({
  title,
  subtitle,
  settings,
  set,
  str,
  reload,
}: SettingsSectionProps) {
  return (
    <section
      role="tabpanel"
      aria-label={S.settingsInboxRules}
      className="settings-page-section"
    >
      <header className="settings-page-header">
        <h2 className="settings-page-title">{title}</h2>
        <p className="settings-page-subtitle">{subtitle}</p>
      </header>

      <h3 className="settings-group-heading">Follow-ups &amp; Snooze</h3>
      <div className="settings-group-block">
        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="followup-days">
              {S.followUpDays}
            </label>
            <span className="settings-row-desc">
              Days before sent threads appear in Waiting for Reply.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="followup-days"
              testId="followup-days"
              value={str("followup.days") || "3"}
              options={[1, 2, 3, 5, 7].map((d) => ({
                value: String(d),
                label: `${d} ${d === 1 ? "day" : "days"}`,
              }))}
              onChange={(val) =>
                void ipc
                  .setFollowupDays(Number(val))
                  .then(reload)
                  .catch(() => {})
              }
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="snooze-workday-hour">
              Snooze morning start hour
            </label>
            <span className="settings-row-desc">
              Default hour for “Tomorrow” and “Next week” snooze presets.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="snooze-workday-hour"
              testId="snooze-workday-hour"
              value={String(settings["snooze.workday_start_hour"] ?? 8)}
              options={[
                { value: "7", label: "07:00" },
                { value: "8", label: "08:00 (Default)" },
                { value: "9", label: "09:00" },
                { value: "10", label: "10:00" },
              ]}
              onChange={(val) => void set("snooze.workday_start_hour", Number(val))}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">{S.snoozeReturnOnReply}</span>
            <span className="settings-row-desc">
              Default toggle when snoozing threads.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["snooze.return_on_reply"] !== false}
              aria-label={S.snoozeReturnOnReply}
              data-testid="snooze-default-return-on-reply"
              onChange={(_, d) => void set("snooze.return_on_reply", d.checked)}
            />
          </div>
        </div>
      </div>

      <h3 className="settings-group-heading">{S.rulesTitle}</h3>
      <div className="settings-group-block">
        <div className="settings-row-item settings-row-item--stacked">
          <RulesView />
        </div>
      </div>

      <h3 className="settings-group-heading">{S.screenerTitle} &amp; {S.blockedSendersTitle}</h3>
      <div className="settings-group-block">
        <div className="settings-row-item settings-row-item--stacked">
          <ScreenerView />
        </div>
      </div>
    </section>
  );
}
