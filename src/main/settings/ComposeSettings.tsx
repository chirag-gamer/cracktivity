import { useCallback, useEffect, useState } from "react";
import { Switch, Text } from "@fluentui/react-components";
import { ipc } from "../../shared/ipc";
import { S } from "../../shared/strings";
import type { TemplateRow } from "../../shared/types";
import { UiSelect } from "../../shared/ui";
import type { SettingsSectionProps } from "./types";

export function ComposeSettings({
  title,
  subtitle,
  settings,
  set,
  bool,
  str,
  reload,
}: SettingsSectionProps) {
  const [templates, setTemplates] = useState<TemplateRow[]>([]);
  const [tplName, setTplName] = useState("");
  const [tplSubj, setTplSubj] = useState("");
  const [tplBody, setTplBody] = useState("");

  const loadTemplates = useCallback(() => {
    void ipc
      .listTemplates(null)
      .then((rows) => setTemplates(Array.isArray(rows) ? rows : []))
      .catch(() => {});
  }, []);

  useEffect(() => {
    loadTemplates();
  }, [loadTemplates]);

  const handleCreateTemplate = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!tplName.trim()) return;
    await ipc.upsertTemplate({
      accountId: null,
      name: tplName.trim(),
      subject: tplSubj,
      bodyText: tplBody,
    });
    setTplName("");
    setTplSubj("");
    setTplBody("");
    loadTemplates();
  };

  return (
    <section
      role="tabpanel"
      aria-label={S.settingsCompose}
      className="settings-page-section"
    >
      <header className="settings-page-header">
        <h2 className="settings-page-title">{title}</h2>
        <p className="settings-page-subtitle">{subtitle}</p>
      </header>

      <h3 className="settings-group-heading">Sending &amp; Reply Behavior</h3>
      <div className="settings-group-block">
        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="undo-delay-secs">
              {S.undoSendDelayLabel}
            </label>
            <span className="settings-row-desc">{S.undoSendDelayDesc}</span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="undo-delay-secs"
              testId="undo-delay-secs"
              value={str("compose.undo_delay_secs") || "10"}
              options={[
                { value: "0", label: "Off (send immediately)" },
                { value: "5", label: "5 seconds" },
                { value: "10", label: "10 seconds" },
                { value: "20", label: "20 seconds" },
                { value: "30", label: "30 seconds" },
              ]}
              onChange={(val) =>
                void ipc
                  .setSetting("compose.undo_delay_secs", val)
                  .then(reload)
                  .catch(() => {})
              }
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="compose-reply-quote">
              Reply quote placement
            </label>
            <span className="settings-row-desc">
              Where quoted history sits relative to your reply draft.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="compose-reply-quote"
              testId="compose-reply-quote"
              value={str("compose.reply_quote_position") || "below"}
              options={[
                { value: "below", label: "Top-post above quote" },
                { value: "above", label: "Bottom-post below quote" },
              ]}
              onChange={(val) => void set("compose.reply_quote_position", val)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Default to Reply all</span>
            <span className="settings-row-desc">
              Use Reply all as the default action on multi-recipient messages.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={bool("compose.default_reply_all")}
              aria-label="Default to Reply all"
              data-testid="compose-default-reply-all"
              onChange={(_, d) => void set("compose.default_reply_all", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Plain text by default</span>
            <span className="settings-row-desc">
              Send outgoing messages as clean UTF-8 plain text.
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["compose.plain_text"] !== false}
              aria-label="Plain text by default"
              data-testid="compose-plain-text"
              onChange={(_, d) => void set("compose.plain_text", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="compose-spellcheck">
              Spell-check language
            </label>
            <span className="settings-row-desc">
              Language tag passed to the webview spellchecker.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="compose-spellcheck"
              testId="compose-spellcheck"
              value={str("compose.spellcheck_lang") || "en-US"}
              options={[
                { value: "en-US", label: "English (US)" },
                { value: "en-GB", label: "English (UK)" },
                { value: "off", label: "Off" },
              ]}
              onChange={(val) => void set("compose.spellcheck_lang", val)}
            />
          </div>
        </div>
      </div>

      <h3 className="settings-group-heading">{S.templatesTitle}</h3>
      <div className="settings-group-block" data-testid="compose-templates-panel">
        <div className="settings-row-item settings-row-item--stacked">
          <form className="rules-form" style={{ width: "100%" }} onSubmit={(e) => void handleCreateTemplate(e)}>
            <div className="rules-form-row">
              <input
                type="text"
                className="jan-baseurl-input"
                placeholder="Template name"
                value={tplName}
                data-testid="settings-template-name"
                onChange={(e) => setTplName(e.target.value)}
              />
              <input
                type="text"
                className="jan-baseurl-input"
                placeholder="Subject (supports {{subject}})"
                value={tplSubj}
                onChange={(e) => setTplSubj(e.target.value)}
              />
            </div>
            <textarea
              rows={3}
              className="jan-baseurl-input"
              style={{ width: "100%", fontFamily: "inherit" }}
              placeholder="Body (supports {{recipient_name}}, {{my_name}})"
              value={tplBody}
              data-testid="settings-template-body"
              onChange={(e) => setTplBody(e.target.value)}
            />
            <button
              type="submit"
              className="primary-button"
              data-testid="settings-template-add"
              disabled={!tplName.trim()}
            >
              Add template
            </button>
          </form>
          {templates.length === 0 ? (
            <Text size={200} className="muted-text" style={{ marginTop: 8 }}>
              No templates saved yet.
            </Text>
          ) : (
            <div className="rules-list" style={{ marginTop: 8, width: "100%" }}>
              {templates.map((t) => (
                <div key={t.id} className="rules-list-row">
                  <span>
                    <strong>{t.name}</strong>
                    {t.subject ? ` — ${t.subject}` : ""}
                  </span>
                  <button
                    type="button"
                    className="link-button"
                    onClick={() => void ipc.deleteTemplate(t.id).then(loadTemplates)}
                  >
                    Delete
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
