import { useState } from "react";
import { Switch } from "@fluentui/react-components";
import { IconTrash } from "../../shared/icons";
import { ipc } from "../../shared/ipc";
import { S } from "../../shared/strings";
import { UiButton, UiSelect } from "../../shared/ui";
import { ACCOUNT_COLOR_PALETTE, type SettingsSectionProps } from "./types";

export function AccountsSettings({
  title,
  subtitle,
  settings,
  set,
  str,
  accounts,
  accountDrafts,
  setAccountDrafts,
  reload,
}: SettingsSectionProps) {
  const [confirmRemoveAccId, setConfirmRemoveAccId] = useState<number | null>(null);

  return (
    <section
      role="tabpanel"
      aria-label={S.settingsAccounts}
      className="settings-page-section"
    >
      <header className="settings-page-header">
        <h2 className="settings-page-title">{title}</h2>
        <p className="settings-page-subtitle">{subtitle}</p>
      </header>

      <h3 className="settings-group-heading">Sync Defaults</h3>
      <div className="settings-group-block">
        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="sync-interval-secs">
              Background poll interval
            </label>
            <span className="settings-row-desc">
              How often non-IDLE folders check for changes when connected.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="sync-interval-secs"
              testId="sync-interval-secs"
              value={str("accounts.sync_interval_secs") || "120"}
              options={[
                { value: "60", label: "Every 1 minute" },
                { value: "120", label: "Every 2 minutes" },
                { value: "300", label: "Every 5 minutes" },
                { value: "600", label: "Every 10 minutes" },
              ]}
              onChange={(val) => void set("accounts.sync_interval_secs", val)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">IMAP IDLE push</span>
            <span className="settings-row-desc">
              Keep a lightweight push connection open on Inbox folders.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["accounts.idle_enabled"] !== false}
              aria-label="IMAP IDLE push"
              data-testid="accounts-idle-enabled"
              onChange={(_, d) => void set("accounts.idle_enabled", d.checked)}
            />
          </div>
        </div>
      </div>

      {accounts.length > 0 && (
        <>
          <h3 className="settings-group-heading">{S.appearanceAccounts}</h3>
          <div className="settings-group-block" data-testid="appearance-accounts">
            {accounts.map((acc) => {
              const draft = accountDrafts[acc.id] ?? {
                display_name: acc.display_name ?? "",
                color: acc.color ?? ACCOUNT_COLOR_PALETTE[0],
                initials: acc.initials ?? "",
                signature: acc.signature ?? "",
              };
              const saveAppearance = (nextDraft: typeof draft) => {
                void ipc
                  .setAccountAppearance({
                    accountId: acc.id,
                    displayName: nextDraft.display_name || null,
                    color: nextDraft.color || null,
                    initials: nextDraft.initials || null,
                  })
                  .then(() => reload())
                  .catch(() => {});
              };
              return (
                <div
                  key={acc.id}
                  className="settings-row-item settings-row-item--stacked"
                  data-testid={`appearance-account-${acc.id}`}
                >
                  <div className="settings-row-info" style={{ width: "100%" }}>
                    <div
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        alignItems: "center",
                        gap: 12,
                        flexWrap: "wrap",
                      }}
                    >
                      <span className="settings-row-label">{acc.email}</span>
                      <div className="settings-row-control settings-row-control--inline">
                        <Switch
                          checked={acc.enabled}
                          aria-label={`Enable ${acc.email}`}
                          onChange={(_, d) =>
                            void ipc
                              .setAccountEnabled(acc.id, d.checked)
                              .then(() => reload())
                              .catch(() => {})
                          }
                        />
                        {confirmRemoveAccId === acc.id ? (
                          <>
                            <UiButton
                              variant="danger"
                              size="xs"
                              data-testid={`acc-confirm-remove-${acc.id}`}
                              onClick={() => {
                                void ipc
                                  .removeAccount(acc.id, true)
                                  .then(() => {
                                    setConfirmRemoveAccId(null);
                                    reload();
                                  })
                                  .catch(() => setConfirmRemoveAccId(null));
                              }}
                            >
                              Confirm
                            </UiButton>
                            <UiButton
                              variant="ghost"
                              size="xs"
                              onClick={() => setConfirmRemoveAccId(null)}
                            >
                              {S.cancel}
                            </UiButton>
                          </>
                        ) : (
                          <UiButton
                            variant="ghost"
                            size="xs"
                            data-testid={`acc-remove-${acc.id}`}
                            onClick={() => setConfirmRemoveAccId(acc.id)}
                          >
                            <IconTrash size={13} />
                            <span>{S.bannerRemove}</span>
                          </UiButton>
                        )}
                      </div>
                    </div>

                    <div
                      style={{
                        display: "flex",
                        alignItems: "center",
                        gap: 8,
                        flexWrap: "wrap",
                        marginTop: 6,
                      }}
                    >
                      <div className="account-appearance-swatches">
                        {ACCOUNT_COLOR_PALETTE.map((hex) => (
                          <button
                            key={hex}
                            type="button"
                            className={`color-swatch-btn${
                              draft.color === hex ? " is-active" : ""
                            }`}
                            style={{ background: hex }}
                            aria-label={`Set color ${hex} for ${acc.email}`}
                            data-testid={`acc-swatch-${acc.id}-${hex.slice(1)}`}
                            onClick={() => {
                              const next = { ...draft, color: hex };
                              setAccountDrafts((m) => ({ ...m, [acc.id]: next }));
                              saveAppearance(next);
                            }}
                          />
                        ))}
                      </div>
                      <input
                        type="text"
                        className="jan-baseurl-input"
                        style={{ width: 150 }}
                        placeholder="Display name"
                        value={draft.display_name}
                        data-testid={`acc-name-${acc.id}`}
                        onChange={(e) => {
                          const next = { ...draft, display_name: e.target.value };
                          setAccountDrafts((m) => ({ ...m, [acc.id]: next }));
                        }}
                        onBlur={() => saveAppearance(draft)}
                      />
                      <input
                        type="text"
                        className="jan-baseurl-input"
                        style={{ width: 56, textTransform: "uppercase" }}
                        maxLength={3}
                        placeholder="AA"
                        value={draft.initials}
                        data-testid={`acc-initials-${acc.id}`}
                        onChange={(e) => {
                          const next = { ...draft, initials: e.target.value };
                          setAccountDrafts((m) => ({ ...m, [acc.id]: next }));
                        }}
                        onBlur={() => saveAppearance(draft)}
                      />
                    </div>

                    <div style={{ marginTop: 8 }}>
                      <label
                        className="settings-row-desc"
                        htmlFor={`acc-sig-${acc.id}`}
                        style={{ display: "block", marginBottom: 4 }}
                      >
                        {S.accountSignature}
                      </label>
                      <textarea
                        id={`acc-sig-${acc.id}`}
                        rows={2}
                        className="jan-baseurl-input"
                        style={{ width: "100%", fontFamily: "inherit" }}
                        placeholder={S.accountSignaturePlaceholder}
                        value={draft.signature}
                        data-testid={`acc-signature-${acc.id}`}
                        onChange={(e) => {
                          const next = { ...draft, signature: e.target.value };
                          setAccountDrafts((m) => ({ ...m, [acc.id]: next }));
                        }}
                        onBlur={() => {
                          void ipc
                            .setAccountSignature(acc.id, draft.signature || null)
                            .then(() => reload())
                            .catch(() => {});
                        }}
                      />
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        </>
      )}
    </section>
  );
}
