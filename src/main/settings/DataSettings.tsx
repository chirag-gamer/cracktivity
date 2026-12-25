import { useState } from "react";
import { Switch, Text } from "@fluentui/react-components";
import { ipc } from "../../shared/ipc";
import { S } from "../../shared/strings";
import { UiButton } from "../../shared/ui";
import type { SettingsSectionProps } from "./types";

export function DataSettings({
  title,
  subtitle,
  set,
  bool,
  storage,
}: SettingsSectionProps) {
  const [exportPath, setExportPath] = useState("");
  const [backupPath, setBackupPath] = useState("");
  const [dataNote, setDataNote] = useState<string | null>(null);

  return (
    <section
      role="tabpanel"
      aria-label={S.settingsData}
      className="settings-page-section"
    >
      <header className="settings-page-header">
        <h2 className="settings-page-title">{title}</h2>
        <p className="settings-page-subtitle">{subtitle}</p>
      </header>

      <h3 className="settings-group-heading">Search &amp; Local Store</h3>
      <div className="settings-group-block">
        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">{S.settingsSearch}</span>
            <span className="settings-row-desc">
              Extend full-text search across connected IMAP folders.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={bool("search.also_server")}
              aria-label={S.settingsSearch}
              data-testid="search-also-server"
              onChange={(_, d) => void set("search.also_server", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item" data-testid="storage-usage">
          <div className="settings-row-info">
            <span className="settings-row-label">{S.settingsStorage}</span>
            <span className="settings-row-desc">
              Local SQLCipher encrypted database and on-device model weights.
            </span>
          </div>
          <div className="settings-row-control settings-row-control--inline">
            {storage && (
              <>
                <span>
                  {S.storageDb}: {Math.round(storage.db_bytes / 1e6)} MB
                </span>
                <span>
                  {S.storageModels}: {Math.round(storage.models_bytes / 1e6)} MB
                </span>
              </>
            )}
          </div>
        </div>
      </div>

      <h3 className="settings-group-heading">Export, Backup &amp; System Registration</h3>
      <div className="settings-group-block">
        <div className="settings-row-item settings-row-item--stacked">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="export-mbox-path">
              Export cached mailbox (.mbox)
            </label>
          </div>
          <div className="settings-row-control settings-row-control--inline" style={{ width: "100%" }}>
            <input
              id="export-mbox-path"
              type="text"
              className="jan-baseurl-input"
              style={{ flex: 1 }}
              placeholder="C:\\Users\\you\\Documents\\cracktivity.mbox"
              value={exportPath}
              data-testid="data-export-mbox-path"
              onChange={(e) => setExportPath(e.target.value)}
            />
            <UiButton
              variant="secondary"
              size="sm"
              disabled={!exportPath.trim()}
              data-testid="data-export-mbox-btn"
              onClick={() => {
                setDataNote(null);
                void ipc
                  .exportMbox(exportPath.trim(), null)
                  .then((n) => setDataNote(`Exported ${n} messages to ${exportPath.trim()}`))
                  .catch((e) => setDataNote(String(e)));
              }}
            >
              Export .mbox
            </UiButton>
          </div>
        </div>

        <div className="settings-row-item settings-row-item--stacked">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="backup-db-path">
              Backup encrypted database
            </label>
            <span className="settings-row-desc">
              Creates a copy of your SQLCipher-encrypted database (DEK stays in Credential Manager).
            </span>
          </div>
          <div className="settings-row-control settings-row-control--inline" style={{ width: "100%" }}>
            <input
              id="backup-db-path"
              type="text"
              className="jan-baseurl-input"
              style={{ flex: 1 }}
              placeholder="C:\\Users\\you\\Documents\\cracktivity-backup.db"
              value={backupPath}
              data-testid="data-backup-db-path"
              onChange={(e) => setBackupPath(e.target.value)}
            />
            <UiButton
              variant="secondary"
              size="sm"
              disabled={!backupPath.trim()}
              data-testid="data-backup-db-btn"
              onClick={() => {
                setDataNote(null);
                void ipc
                  .backupEncryptedDb(backupPath.trim())
                  .then((bytes) => setDataNote(`Backed up ${Math.round(bytes / 1024)} KB`))
                  .catch((e) => setDataNote(String(e)));
              }}
            >
              Backup DB
            </UiButton>
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Temporary preview emails</span>
            <span className="settings-row-desc">
              Load 2 offline preview accounts (6 rich threads, drafts, rules, snooze, screener) or clear them anytime.
            </span>
          </div>
          <div className="settings-row-control settings-row-control--inline">
            <UiButton
              variant="secondary"
              size="sm"
              data-testid="data-seed-temp-btn"
              onClick={() => {
                setDataNote(null);
                void ipc
                  .seedTempPreview()
                  .then(() => setDataNote("Loaded temporary preview emails"))
                  .catch((e) => setDataNote(String(e)));
              }}
            >
              Load temp data
            </UiButton>
            <UiButton
              variant="secondary"
              size="sm"
              data-testid="data-clear-temp-btn"
              onClick={() => {
                setDataNote(null);
                void ipc
                  .clearTempPreview()
                  .then((n) => setDataNote(`Cleared ${n} temporary account(s)`))
                  .catch((e) => setDataNote(String(e)));
              }}
            >
              Clear temp data
            </UiButton>
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Default mailto: client</span>
            <span className="settings-row-desc">
              Open Windows Default Apps to assign cracktivity for mailto links.
            </span>
          </div>
          <div className="settings-row-control">
            <UiButton
              variant="secondary"
              size="sm"
              data-testid="data-default-mailto"
              onClick={() => void ipc.openWindowsDefaultApps()}
            >
              Open Default Apps
            </UiButton>
          </div>
        </div>

        {dataNote && (
          <div className="settings-row-item">
            <Text size={200} data-testid="data-result-note">
              {dataNote}
            </Text>
          </div>
        )}
      </div>
    </section>
  );
}
