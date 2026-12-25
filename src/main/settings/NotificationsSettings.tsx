import { useState } from "react";
import { Switch, Text } from "@fluentui/react-components";
import { ipc } from "../../shared/ipc";
import { S } from "../../shared/strings";
import { UiButton, UiSelect } from "../../shared/ui";
import type { SettingsSectionProps } from "./types";

export function NotificationsSettings({
  title,
  subtitle,
  settings,
  set,
  bool,
  str,
  accounts,
  reload,
}: SettingsSectionProps) {
  const [testNotifyNote, setTestNotifyNote] = useState<string | null>(null);

  return (
    <section
      role="tabpanel"
      aria-label={S.settingsNotifications}
      className="settings-page-section"
    >
      <header className="settings-page-header">
        <h2 className="settings-page-title">{title}</h2>
        <p className="settings-page-subtitle">{subtitle}</p>
      </header>

      <h3 className="settings-group-heading">Desktop Toasts &amp; Privacy</h3>
      <div className="settings-group-block">
        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Desktop notifications</span>
            <span className="settings-row-desc">
              Show Windows Action Center toasts when new Inbox mail arrives.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["notifications.enabled"] !== false}
              aria-label="Desktop notifications"
              data-testid="notifications-master"
              onChange={(_, d) => void set("notifications.enabled", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Notification sound</span>
            <span className="settings-row-desc">
              Play the system mail sound alongside incoming desktop notifications.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["notifications.sound"] !== false}
              aria-label="Notification sound"
              data-testid="notifications-sound"
              onChange={(_, d) => void set("notifications.sound", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="notifications-privacy">
              Toast preview privacy
            </label>
            <span className="settings-row-desc">
              Control whether subject lines and body previews appear on the lock screen.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="notifications-privacy"
              testId="notifications-privacy"
              value={str("notifications.privacy") || "full"}
              options={[
                { value: "full", label: "Sender, subject & preview" },
                { value: "sender_only", label: "Sender & subject only" },
                { value: "count_only", label: "Count only (hide sender & subject)" },
              ]}
              onChange={(val) => void set("notifications.privacy", val)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Quiet hours</span>
            <span className="settings-row-desc">
              Silence new desktop notifications during scheduled hours.
            </span>
          </div>
          <div className="settings-row-control settings-row-control--inline">
            <Switch
              checked={bool("notifications.quiet_enabled")}
              aria-label="Quiet hours"
              data-testid="notifications-quiet"
              onChange={(_, d) => void set("notifications.quiet_enabled", d.checked)}
            />
            <input
              type="time"
              className="jan-baseurl-input"
              style={{ width: 96 }}
              value={str("notifications.quiet_start") || "22:00"}
              aria-label="Quiet hours start"
              onChange={(e) => void set("notifications.quiet_start", e.target.value)}
            />
            <span className="hint">to</span>
            <input
              type="time"
              className="jan-baseurl-input"
              style={{ width: 96 }}
              value={str("notifications.quiet_end") || "07:00"}
              aria-label="Quiet hours end"
              onChange={(e) => void set("notifications.quiet_end", e.target.value)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="notifications-vip">
              VIP senders
            </label>
            <span className="settings-row-desc">
              Comma-separated addresses that notify even when an account uses Important only.
            </span>
          </div>
          <div className="settings-row-control">
            <input
              id="notifications-vip"
              type="text"
              className="jan-baseurl-input"
              style={{ width: 220 }}
              placeholder="boss@company.com, ops@vendor.io"
              value={str("notifications.vip_senders")}
              data-testid="notifications-vip"
              onChange={(e) => void set("notifications.vip_senders", e.target.value)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Test Windows toast</span>
            <span className="settings-row-desc">
              Verify Action Center permissions on this PC right now.
            </span>
            {testNotifyNote && <Text size={200}>{testNotifyNote}</Text>}
          </div>
          <div className="settings-row-control">
            <UiButton
              variant="secondary"
              size="sm"
              data-testid="test-notification-btn"
              onClick={() => {
                setTestNotifyNote(null);
                ipc
                  .testNotification()
                  .then(() => setTestNotifyNote("Test toast sent."))
                  .catch((e) => setTestNotifyNote(String(e)));
              }}
            >
              Send test toast
            </UiButton>
          </div>
        </div>
      </div>

      {accounts.length > 0 && (
        <>
          <h3 className="settings-group-heading">Per-Account Mode</h3>
          <div className="settings-group-block">
            {accounts.map((acc) => (
              <div key={acc.id} className="settings-row-item">
                <div className="settings-row-info">
                  <span className="settings-row-label">{acc.email}</span>
                </div>
                <div className="settings-row-control">
                  <UiSelect
                    testId={`notify-mode-${acc.id}`}
                    value={acc.notify_mode ?? "all"}
                    options={[
                      { value: "all", label: "All mail" },
                      { value: "important", label: "Important only" },
                      { value: "muted", label: "Muted" },
                    ]}
                    onChange={(val) => {
                      void ipc
                        .setAccountNotifyMode(
                          acc.id,
                          val as "all" | "important" | "muted",
                        )
                        .then(() => reload())
                        .catch(() => {});
                    }}
                  />
                </div>
              </div>
            ))}
          </div>
        </>
      )}
    </section>
  );
}
