/**
 * Add-account dialog (FR-1): preset pick -> OAuth or App Password / custom IMAP+SMTP
 * -> live connection test -> verified save & sync.
 */
import { useEffect, useState } from "react";
import {
  Dialog,
  DialogActions,
  DialogBody,
  DialogContent,
  DialogSurface,
  DialogTitle,
  Field,
  Input,
  Spinner,
  Text,
} from "@fluentui/react-components";
import {
  IconCheckCircle,
  IconDismissCircle,
  IconExternal,
  IconKey,
  IconMail,
  IconServer,
  IconShield,
} from "../shared/icons";
import { ipc } from "../shared/ipc";
import { S } from "../shared/strings";
import type { AccountSummary, ConnectionTestResult } from "../shared/types";
import { UiSelect } from "../shared/ui";

/** Mirrors src-tauri/src/platform/providers.rs (verified presets, D-021). */
const PROVIDERS = [
  {
    id: "gmail",
    label: "Gmail",
    server: "imap.gmail.com:993 · smtp.gmail.com:465",
    note: "Sign in with Google or use a 16-character App Password (spaces are stripped automatically).",
    url: "https://myaccount.google.com/apppasswords",
    supportsOAuth: true,
  },
  {
    id: "outlook",
    label: "Outlook / Microsoft 365",
    server: "outlook.office365.com:993 · smtp.office365.com:587",
    note: "Microsoft personal and M365 accounts require OAuth2 sign-in.",
    url: null,
    supportsOAuth: true,
  },
  {
    id: "icloud",
    label: "iCloud",
    server: "imap.mail.me.com:993 · smtp.mail.me.com:587",
    note: "App-specific password from account.apple.com.",
    url: "https://account.apple.com/account/manage",
    supportsOAuth: false,
  },
  {
    id: "zoho",
    label: "Zoho Mail",
    server: "imap.zoho.com:993 · smtp.zoho.com:465",
    note: "Enable IMAP access in Zoho Mail settings and use an App Password if 2FA is on.",
    url: "https://accounts.zoho.com/home#security/appPasswords",
    supportsOAuth: false,
  },
  {
    id: "yahoo",
    label: "Yahoo Mail",
    server: "imap.mail.yahoo.com:993 · smtp.mail.yahoo.com:465",
    note: "Account Security -> Generate app password.",
    url: "https://login.yahoo.com/account/security",
    supportsOAuth: false,
  },
  {
    id: "generic",
    label: "Other (IMAP)",
    server: "Custom TLS/STARTTLS IMAP (993/143) & SMTP (465/587)",
    note: "Enter the IMAP/SMTP host, port, and TLS settings from your provider.",
    url: null,
    supportsOAuth: false,
  },
] as const;

export function AddAccountDialog({
  open,
  onClose,
  onAdded,
  editAccount = null,
}: {
  open: boolean;
  onClose: () => void;
  onAdded: () => void;
  editAccount?: AccountSummary | null;
}) {
  const [provider, setProvider] = useState<string>("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [host, setHost] = useState("");
  const [imapPort, setImapPort] = useState<number>(993);
  const [imapTls, setImapTls] = useState<"implicit_tls" | "starttls">("implicit_tls");
  const [smtpHost, setSmtpHost] = useState("");
  const [smtpPort, setSmtpPort] = useState<number>(587);
  const [smtpUsername, setSmtpUsername] = useState("");
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [showOAuthAdvanced, setShowOAuthAdvanced] = useState(false);
  const [showOAuthHelp, setShowOAuthHelp] = useState(false);
  const [googleClientId, setGoogleClientId] = useState("");
  const [googleClientSecret, setGoogleClientSecret] = useState("");
  const [outlookClientId, setOutlookClientId] = useState("");
  const [busy, setBusy] = useState(false);
  const [testing, setTesting] = useState(false);
  const [oauthBusy, setOauthBusy] = useState(false);
  const [testResult, setTestResult] = useState<ConnectionTestResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  const preset = PROVIDERS.find((p) => p.id === provider) ?? null;
  const oauthClientId = provider === "outlook" ? outlookClientId : googleClientId;

  useEffect(() => {
    if (!open) return;
    if (editAccount) {
      setProvider(editAccount.provider === "imap" ? "generic" : editAccount.provider);
      setEmail(editAccount.email);
      setPassword("");
      setHost(editAccount.imap_host ?? "");
      const port = editAccount.imap_port ?? 993;
      setImapPort(port);
      setImapTls(port === 143 ? "starttls" : "implicit_tls");
      setSmtpHost(editAccount.smtp_host ?? "");
      setSmtpPort(editAccount.smtp_port ?? 587);
      const customEndpoints = Boolean(
        editAccount.imap_host || editAccount.smtp_host || editAccount.provider === "imap",
      );
      setShowAdvanced(customEndpoints);
      setTestResult(null);
      setError(null);
    } else {
      setProvider("");
      setEmail("");
      setPassword("");
      setHost("");
      setSmtpHost("");
      setSmtpUsername("");
      setShowAdvanced(false);
      setShowOAuthAdvanced(false);
      setShowOAuthHelp(false);
      setTestResult(null);
      setError(null);
    }
    let cancelled = false;
    void ipc
      .getSettings()
      .then((s) => {
        if (cancelled || !s) return;
        const g = s["oauth.google.client_id"];
        const o = s["oauth.outlook.client_id"];
        if (typeof g === "string" && g.trim()) setGoogleClientId(g);
        if (typeof o === "string" && o.trim()) setOutlookClientId(o);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [open, editAccount]);

  const resolveEndpointInputs = () => {
    const trimmedImap = host.trim();
    const trimmedSmtp =
      smtpHost.trim() ||
      (/^imap\./i.test(trimmedImap)
        ? trimmedImap.replace(/^imap\./i, "smtp.")
        : "");
    const customActive = provider === "generic" || showAdvanced;
    return {
      trimmedImap: customActive ? trimmedImap : undefined,
      trimmedSmtp: customActive ? trimmedSmtp : undefined,
      effectiveImapPort: customActive ? imapPort : undefined,
      effectiveSmtpPort: customActive ? smtpPort : undefined,
    };
  };

  const resetForm = () => {
    setProvider("");
    setEmail("");
    setPassword("");
    setHost("");
    setImapPort(993);
    setImapTls("implicit_tls");
    setSmtpHost("");
    setSmtpPort(587);
    setSmtpUsername("");
    setShowAdvanced(false);
    setShowOAuthAdvanced(false);
    setShowOAuthHelp(false);
    setGoogleClientSecret("");
    setTestResult(null);
    setError(null);
  };

  const runConnectionTest = async () => {
    setTesting(true);
    setError(null);
    setTestResult(null);
    try {
      const { trimmedImap, trimmedSmtp, effectiveImapPort, effectiveSmtpPort } =
        resolveEndpointInputs();
      const res = await ipc.testAccountConnection(provider, email.trim(), password, {
        imapHost: trimmedImap,
        imapPort: effectiveImapPort,
        imapTls,
        smtpHost: trimmedSmtp,
        smtpPort: effectiveSmtpPort,
        smtpUsername: smtpUsername.trim() || undefined,
      });
      setTestResult(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setTesting(false);
    }
  };

  const connectOAuth = async () => {
    setOauthBusy(true);
    setError(null);
    try {
      if (editAccount) {
        await ipc.oauthReauthAccount(editAccount.id);
      } else {
        await ipc.oauthConnectAccount(
          provider,
          email.trim() || undefined,
          oauthClientId.trim() || undefined,
          provider === "gmail" ? googleClientSecret.trim() || undefined : undefined,
        );
      }
      onAdded();
      onClose();
      resetForm();
    } catch (e) {
      const msg = String(e);
      setError(msg);
      if (/client id|advanced oauth|application not found/i.test(msg)) {
        setShowOAuthAdvanced(true);
      }
    } finally {
      setOauthBusy(false);
    }
  };

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      const { trimmedImap, trimmedSmtp, effectiveImapPort, effectiveSmtpPort } =
        resolveEndpointInputs();
      if (editAccount) {
        await ipc.updateAccountEndpoints({
          accountId: editAccount.id,
          imapHost: trimmedImap ?? null,
          imapPort: effectiveImapPort ?? null,
          imapTls,
          smtpHost: trimmedSmtp ?? null,
          smtpPort: effectiveSmtpPort ?? null,
          smtpUsername: smtpUsername.trim() || null,
          password: password || null,
          verifyConnection: password.length > 0,
        });
      } else {
        await ipc.addAccount(
          provider,
          email.trim(),
          password,
          trimmedImap,
          effectiveImapPort,
          trimmedSmtp,
          effectiveSmtpPort,
          {
            imapTls,
            smtpUsername: smtpUsername.trim() || undefined,
            verifyConnection: true,
          },
        );
      }
      onAdded();
      onClose();
      resetForm();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const showCustomServerFields = Boolean(preset) && (provider === "generic" || showAdvanced);
  const showPasswordFields = Boolean(preset) && (provider !== "outlook" || showAdvanced || Boolean(editAccount));

  return (
    <Dialog open={open} onOpenChange={(_, d) => !d.open && onClose()}>
      <DialogSurface
        className="add-account-surface"
        backdrop={{ className: "dialog-blur-backdrop" }}
      >
        <DialogBody>
          <DialogTitle>
            <span className="dialog-title-row">
              <span className="dialog-title-icon">
                <IconMail size={16} />
              </span>
              <span>
                {editAccount ? S.editAccountTitle : S.addAccountTitle}
              </span>
            </span>
          </DialogTitle>
          <DialogContent className="add-account-body">
            {!editAccount && (
              <Field label={S.provider}>
                <UiSelect
                  id="account-provider-select"
                  testId="provider-dropdown"
                  ariaLabel={S.provider}
                  value={provider}
                  options={[
                    { value: "", label: "Select one" },
                    ...PROVIDERS.map((p) => ({ value: p.id, label: p.label })),
                  ]}
                  onChange={(val) => {
                    setProvider(val);
                    setShowAdvanced(false);
                    setShowOAuthAdvanced(false);
                    setShowOAuthHelp(false);
                    setTestResult(null);
                    setError(null);
                  }}
                />
              </Field>
            )}

            {!preset && !editAccount && (
              <Text size={200} className="hint" data-testid="add-account-select-hint">
                Select an email provider or IMAP option above to continue.
              </Text>
            )}

            {preset && (
              <div
                className="add-account-provider-panel"
                data-testid={`provider-panel-${preset.id}`}
                style={{ display: "flex", flexDirection: "column", gap: 10 }}
              >
                <div className="provider-guide-card">
                  <div className="provider-guide-server">
                    <IconServer size={12} />
                    <code>{preset.server}</code>
                  </div>
                  <Text size={200} className="provider-guide-note">
                    <IconKey
                      size={12}
                      style={{ display: "inline", verticalAlign: "-2px", marginRight: 5 }}
                    />
                    {preset.note}
                    {preset.url && (
                      <>
                        {" "}
                        <a
                          href={preset.url}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="provider-guide-link"
                          data-testid="provider-password-link"
                          onClick={(e) => {
                            e.preventDefault();
                            if (preset.url) {
                              void ipc.openExternalUrl(preset.url);
                            }
                          }}
                        >
                          <span>{S.providerPage}</span>
                          <IconExternal size={11} />
                        </a>
                      </>
                    )}
                  </Text>
                  {provider === "gmail" && (
                    <ol
                      data-testid="gmail-app-password-guide"
                      style={{ margin: "6px 0 2px 18px", padding: 0, fontSize: 12, lineHeight: 1.5 }}
                    >
                      <li>
                        Turn on <strong>2-Step Verification</strong> on your Google Account if it is not enabled yet.
                      </li>
                      <li>
                        Open <strong>Google App Passwords</strong> above, enter an app name (e.g. <code>Cracktivity</code>), and click <strong>Create</strong>.
                      </li>
                      <li>
                        Copy the 16-character password and paste it below (spaces are stripped automatically), or use Google OAuth below.
                      </li>
                    </ol>
                  )}
                </div>

                {preset.supportsOAuth && (
                  <div
                    className="oauth-advanced-panel"
                    style={{ display: "flex", flexDirection: "column", gap: 6 }}
                  >
                    <div style={{ display: "flex", alignItems: "center", gap: 10, flexWrap: "wrap" }}>
                      <button
                        type="button"
                        className="primary-button"
                        data-testid="oauth-connect-btn"
                        disabled={oauthBusy || busy}
                        onClick={() => void connectOAuth()}
                      >
                        {oauthBusy
                          ? "Waiting for browser…"
                          : editAccount
                            ? S.oauthSignInAgain
                            : provider === "outlook"
                              ? S.oauthConnectMicrosoft
                              : S.oauthConnectGoogle}
                      </button>
                      <button
                        type="button"
                        className="link-button"
                        data-testid="toggle-advanced-oauth"
                        onClick={() => setShowOAuthAdvanced((v) => !v)}
                      >
                        {S.advancedOAuth}
                      </button>
                    </div>
                    {showOAuthAdvanced && (
                      <div className="oauth-advanced-panel" data-testid="oauth-advanced-panel">
                        <Field label={S.oauthClientIdLabel}>
                          <Input
                            value={oauthClientId}
                            placeholder={
                              provider === "outlook"
                                ? "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"
                                : "1234567890-abc.apps.googleusercontent.com"
                            }
                            onChange={(_, d) =>
                              provider === "outlook"
                                ? setOutlookClientId(d.value)
                                : setGoogleClientId(d.value)
                            }
                            data-testid="oauth-client-id"
                          />
                        </Field>
                        {provider === "gmail" && (
                          <Field label={S.oauthClientSecretLabel}>
                            <Input
                              type="password"
                              value={googleClientSecret}
                              placeholder="GOCSPX-…"
                              onChange={(_, d) => setGoogleClientSecret(d.value)}
                              data-testid="oauth-client-secret"
                            />
                          </Field>
                        )}
                        <div>
                          <button
                            type="button"
                            className="link-button"
                            data-testid="oauth-setup-help"
                            onClick={() => setShowOAuthHelp((v) => !v)}
                          >
                            {S.oauthHelpToggle}
                          </button>
                        </div>
                        {showOAuthHelp && (
                          <div className="oauth-help-box" data-testid="oauth-help-steps">
                            {provider === "gmail" ? (
                              <>
                                <strong>Google Cloud OAuth (free Desktop app):</strong>
                                <ol>
                                  <li>Open Google Cloud Console → APIs &amp; Services → Enable <strong>Gmail API</strong>.</li>
                                  <li>OAuth consent screen → External (add your Gmail under Test users while in Testing; or Publish to avoid 7-day token expiry).</li>
                                  <li>Credentials → Create OAuth client ID → <strong>Desktop app</strong> (<code>http://127.0.0.1</code> loopback) and paste the Client ID &amp; optional Client Secret above.</li>
                                </ol>
                              </>
                            ) : (
                              <>
                                <strong>Microsoft Entra ID (Outlook / M365):</strong>
                                <ol>
                                  <li>Sign in to Microsoft Entra admin center → App registrations → New registration (free personal/dev directory).</li>
                                  <li>Supported account types: <strong>Accounts in any organizational directory and personal Microsoft accounts</strong>.</li>
                                  <li>Redirect URI: <strong>Mobile and desktop applications</strong> → <code>http://localhost</code>.</li>
                                  <li>API permissions → Delegated → <code>IMAP.AccessAsUser.All</code>, <code>SMTP.Send</code>, <code>offline_access</code>, then paste Application (client) ID above.</li>
                                </ol>
                              </>
                            )}
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                )}

                <Field label={provider === "outlook" && !showPasswordFields ? `${S.email} (optional sign-in hint)` : S.email}>
                  <Input
                    type="email"
                    placeholder={
                      provider === "gmail"
                        ? "you@gmail.com"
                        : provider === "outlook"
                          ? "you@outlook.com"
                          : "you@example.com"
                    }
                    value={email}
                    disabled={Boolean(editAccount)}
                    onChange={(_, d) => setEmail(d.value)}
                    data-testid="account-email"
                  />
                </Field>

                {showPasswordFields && (
                  <Field label={editAccount ? "New app password (leave blank to keep existing)" : S.appPassword}>
                    <Input
                      type="password"
                      placeholder="•••• •••• •••• ••••"
                      value={password}
                      onChange={(_, d) => setPassword(d.value)}
                      data-testid="account-password"
                    />
                  </Field>
                )}

                {provider !== "generic" && (
                  <div>
                    <button
                      type="button"
                      className="link-button"
                      data-testid="toggle-advanced-server"
                      onClick={() => setShowAdvanced((v) => !v)}
                    >
                      {showAdvanced ? "Hide server & TLS options" : "Server & TLS options"}
                    </button>
                  </div>
                )}

                {showCustomServerFields && (
                  <>
                    <Field label={S.imapHost}>
                      <Input
                        value={host}
                        placeholder="imap.example.com"
                        onChange={(_, d) => setHost(d.value)}
                        data-testid="account-host"
                      />
                    </Field>
                    <Field label={S.imapTlsLabel}>
                      <UiSelect
                        id="account-imap-tls"
                        testId="account-imap-tls"
                        ariaLabel={S.imapTlsLabel}
                        value={imapTls}
                        options={[
                          { value: "implicit_tls", label: "993 (Implicit TLS / SSL)" },
                          { value: "starttls", label: "143 (STARTTLS)" },
                        ]}
                        onChange={(val) => {
                          const nextTls =
                            val === "starttls" ? "starttls" : "implicit_tls";
                          setImapTls(nextTls);
                          setImapPort(nextTls === "starttls" ? 143 : 993);
                        }}
                      />
                    </Field>
                    <Field label="SMTP server host">
                      <Input
                        value={smtpHost}
                        placeholder={
                          /^imap\./i.test(host.trim())
                            ? host.trim().replace(/^imap\./i, "smtp.")
                            : "smtp.example.com"
                        }
                        onChange={(_, d) => setSmtpHost(d.value)}
                        data-testid="account-smtp-host"
                      />
                    </Field>
                    <Field label="SMTP port & TLS mode">
                      <UiSelect
                        id="account-smtp-port"
                        testId="account-smtp-port"
                        ariaLabel="SMTP port & TLS mode"
                        value={String(smtpPort)}
                        options={[
                          { value: "587", label: "587 (STARTTLS)" },
                          { value: "465", label: "465 (Implicit TLS / SSL)" },
                          { value: "25", label: "25 (Plain / Relay)" },
                        ]}
                        onChange={(val) => setSmtpPort(Number(val))}
                      />
                    </Field>
                    <Field label={S.smtpUsernameLabel}>
                      <Input
                        value={smtpUsername}
                        placeholder="Defaults to your email address"
                        onChange={(_, d) => setSmtpUsername(d.value)}
                        data-testid="account-smtp-username"
                      />
                    </Field>
                  </>
                )}
              </div>
            )}

            {testResult && (
              <div
                className={`connection-test-banner${
                  testResult.imap_ok && testResult.smtp_ok ? " is-ok" : ""
                }`}
                data-testid="connection-test-banner"
              >
                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  {testResult.imap_ok ? (
                    <IconCheckCircle size={13} />
                  ) : (
                    <IconDismissCircle size={13} />
                  )}
                  <span>
                    IMAP:{" "}
                    {testResult.imap_ok
                      ? "Connected"
                      : testResult.imap_error ?? "Failed"}
                  </span>
                </div>
                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  {testResult.smtp_ok ? (
                    <IconCheckCircle size={13} />
                  ) : (
                    <IconDismissCircle size={13} />
                  )}
                  <span>
                    SMTP:{" "}
                    {testResult.smtp_ok
                      ? "Connected"
                      : testResult.smtp_error ?? "Failed"}
                  </span>
                </div>
                {testResult.capabilities.length > 0 && (
                  <Text size={200} className="hint">
                    Capabilities: {testResult.capabilities.slice(0, 6).join(", ")}
                  </Text>
                )}
              </div>
            )}

            {error && (
              <div className="dialog-error-banner" role="alert">
                <Text size={200} className="error-text">
                  {error}
                </Text>
              </div>
            )}

            <div className="dialog-security-foot">
              <IconShield size={13} />
              <span>Stored in Windows Credential Manager (never plaintext on disk)</span>
            </div>
          </DialogContent>
          <DialogActions>
            {(busy || testing || oauthBusy) && <Spinner size="tiny" />}
            <button type="button" className="link-button" onClick={onClose}>
              {S.cancel}
            </button>
            {showPasswordFields && (
              <>
                <button
                  type="button"
                  className="link-button"
                  data-testid="test-connection-btn"
                  disabled={busy || testing || !email.includes("@") || password.length === 0}
                  onClick={() => void runConnectionTest()}
                >
                  {testing ? S.testingConnection : S.testConnection}
                </button>
                <button
                  type="button"
                  className="primary-button"
                  onClick={() => void submit()}
                  disabled={
                    busy ||
                    testing ||
                    !email.includes("@") ||
                    (!editAccount && password.length === 0)
                  }
                  data-testid="add-account-submit"
                >
                  {editAccount ? "Save" : S.add}
                </button>
              </>
            )}
          </DialogActions>
        </DialogBody>
      </DialogSurface>
    </Dialog>
  );
}
