import { useState } from "react";
import { Switch, Text } from "@fluentui/react-components";
import { IconBug, IconChevronDown, IconChevronRight } from "../../shared/icons";
import { ipc } from "../../shared/ipc";
import { S } from "../../shared/strings";
import type { SettingsSectionProps } from "./types";

export function PrivacySettings({
  title,
  subtitle,
  settings,
  set,
  hosts,
  unreadDiag,
  logs,
  diagLogsOpen,
  setDiagLogsOpen,
  reloadLogs,
}: SettingsSectionProps) {
  const [logsCleared, setLogsCleared] = useState(false);
  const [pruneNote, setPruneNote] = useState<string | null>(null);

  return (
    <section
      role="tabpanel"
      aria-label={S.settingsPrivacy}
      className="settings-page-section"
    >
      <header className="settings-page-header">
        <h2 className="settings-page-title">{title}</h2>
        <p className="settings-page-subtitle">{subtitle}</p>
      </header>

      <h3 className="settings-group-heading">Network &amp; Security</h3>
      <div className="settings-group-block">
        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Tracker blocklist updates</span>
            <span className="settings-row-desc">
              Keep bundled EasyPrivacy-derived tracker patterns enabled for HTML stripping.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["privacy.blocklist_updates"] !== false}
              aria-label="Tracker blocklist updates"
              data-testid="privacy-blocklist-updates"
              onChange={(_, d) => void set("privacy.blocklist_updates", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item" data-testid="diagnostics-hosts">
          <div className="settings-row-info">
            <span className="settings-row-label">{S.diagnosticsHosts}</span>
            <span className="settings-row-desc">
              Allowlisted outbound endpoints contacted during this session. Zero telemetry.
            </span>
          </div>
          <div className="settings-row-control settings-row-control--wrap">
            {hosts && hosts.length > 0 ? (
              hosts.map((h) => (
                <span key={h} className="audit-detail">
                  {h}
                </span>
              ))
            ) : (
              <Text size={200}>{S.noHosts}</Text>
            )}
          </div>
        </div>

        <div className="settings-row-item" data-testid="diagnostics-unread">
          <div className="settings-row-info">
            <span className="settings-row-label">{S.diagnosticsUnread}</span>
            <span className="settings-row-desc">
              Local cached unread compared with the latest server STATUS (UNSEEN) and IDLE push state.
            </span>
          </div>
          <div className="settings-row-control settings-row-control--wrap">
            {unreadDiag && unreadDiag.length > 0 ? (
              unreadDiag.map((u) => (
                <span key={u.account_id} className="audit-detail">
                  {u.email}: local {u.local_unread} / server {u.server_unseen ?? "—"}
                  {u.idle_active ? " · IDLE" : ""}
                </span>
              ))
            ) : (
              <Text size={200}>—</Text>
            )}
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">{S.pruneCache}</span>
            <span className="settings-row-desc">
              Clean temporary attachments and partial on-device model downloads.
            </span>
            {pruneNote && (
              <Text size={200} data-testid="prune-result">
                {pruneNote}
              </Text>
            )}
          </div>
          <div className="settings-row-control">
            <button
              type="button"
              className="link-button"
              data-testid="prune-cache"
              onClick={() =>
                void ipc
                  .pruneCache()
                  .then((n) => setPruneNote(n > 0 ? S.prunedBytes(n) : S.pruneNothing))
                  .catch(() => setPruneNote(S.pruneFailed))
              }
            >
              {S.pruneCache}
            </button>
          </div>
        </div>
      </div>

      <div className="settings-disclosure">
        <button
          type="button"
          className="settings-disclosure-trigger"
          aria-expanded={diagLogsOpen}
          data-testid="diag-logs-toggle"
          onClick={() => setDiagLogsOpen((v) => !v)}
        >
          <span className="settings-disclosure-label">
            <IconBug size={14} />
            <span>{S.logsTitle}</span>
          </span>
          {diagLogsOpen ? <IconChevronDown size={14} /> : <IconChevronRight size={14} />}
        </button>
        {diagLogsOpen && (
          <div className="settings-disclosure-body">
            <div
              className="audit"
              role="log"
              aria-label={S.logsTitle}
              data-testid="diag-logs"
            >
              {logs.length === 0 ? (
                <div className="audit-row">{S.logsEmpty}</div>
              ) : (
                logs.map((l, i) => (
                  <div key={i} className="audit-row">
                    <span className="audit-time">{new Date(l.ts).toLocaleTimeString()}</span>
                    <span className="audit-actor">{l.level}</span>
                    <span className="audit-detail">{l.msg}</span>
                  </div>
                ))
              )}
            </div>
            <div className="field-row">
              <button
                type="button"
                className="link-button"
                data-testid="logs-clear"
                onClick={() => {
                  ipc
                    .clearDiagnosticsLogs()
                    .then(() => {
                      setLogsCleared(true);
                      reloadLogs();
                    })
                    .catch(() => {});
                }}
              >
                {S.clearLogs}
              </button>
              {logsCleared && <Text size={200}>{S.logsCleared}</Text>}
            </div>
          </div>
        )}
      </div>
    </section>
  );
}
