import { useState } from "react";
import { Switch, Text } from "@fluentui/react-components";
import { ipc } from "../../shared/ipc";
import { S } from "../../shared/strings";
import { Kbd, UiSelect } from "../../shared/ui";
import {
  KEYMAP_SCHEMES,
  readKeymapScheme,
  shortcutRows,
  writeKeymapScheme,
  type KeymapScheme,
} from "../keymap";
import type { SettingsSectionProps } from "./types";

export function KeyboardSettings({
  title,
  subtitle,
  settings,
  set,
  str,
  reload,
}: SettingsSectionProps) {
  const [keymap, setKeymap] = useState<KeymapScheme>(() => readKeymapScheme());
  const [hotkey, setHotkey] = useState("");
  const [hotkeyNote, setHotkeyNote] = useState<string | null>(null);

  const saveHotkey = () => {
    setHotkeyNote(null);
    ipc
      .setPanelHotkey(hotkey)
      .then(() => {
        setHotkeyNote(S.hotkeySaved);
        reload();
      })
      .catch((e) => setHotkeyNote(String(e)));
  };

  return (
    <section
      role="tabpanel"
      aria-label={S.settingsKeyboard}
      className="settings-page-section"
    >
      <header className="settings-page-header">
        <h2 className="settings-page-title">{title}</h2>
        <p className="settings-page-subtitle">{subtitle}</p>
      </header>

      <h3 className="settings-group-heading">Keybindings &amp; Global Hotkey</h3>
      <div className="settings-group-block">
        <div className="settings-row-item">
          <div className="settings-row-info">
            <span className="settings-row-label">Single-key shortcuts</span>
            <span className="settings-row-desc">
              Enable single-letter triage keys (j/k, e, u, s, h, c, r, /).
            </span>
          </div>
          <div className="settings-row-control">
            <Switch
              checked={settings["keyboard.enabled"] !== false}
              aria-label="Single-key shortcuts"
              data-testid="keyboard-enabled-switch"
              onChange={(_, d) => void set("keyboard.enabled", d.checked)}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="keymap-choice">
              {S.keymapChoice}
            </label>
            <span className="settings-row-desc">
              Choose cracktivity or Gmail-style keyboard bindings.
            </span>
          </div>
          <div className="settings-row-control">
            <UiSelect
              id="keymap-choice"
              testId="keymap-choice"
              value={keymap}
              options={KEYMAP_SCHEMES.map((k) => ({
                value: k.id,
                label: k.label,
              }))}
              onChange={(val) => {
                const scheme = val as KeymapScheme;
                writeKeymapScheme(scheme);
                setKeymap(scheme);
              }}
            />
          </div>
        </div>

        <div className="settings-row-item">
          <div className="settings-row-info">
            <label className="settings-row-label" htmlFor="panel-hotkey">
              {S.panelHotkey}
            </label>
            <span className="settings-row-desc">{S.hotkeyImeNote}</span>
            {hotkeyNote && (
              <Text size={200} data-testid="hotkey-note">
                {hotkeyNote}
              </Text>
            )}
          </div>
          <div className="settings-row-control settings-row-control--inline">
            <input
              id="panel-hotkey"
              data-testid="panel-hotkey"
              value={hotkey}
              placeholder={str("panel.hotkey") || S.hotkeyDefault}
              onChange={(e) => setHotkey(e.target.value)}
            />
            <button
              type="button"
              className="link-button"
              onClick={saveHotkey}
              data-testid="hotkey-save"
            >
              {S.hotkeySave}
            </button>
          </div>
        </div>
      </div>

      <h3 className="settings-group-heading">Active Cheat Sheet</h3>
      <div className="settings-group-block">
        {shortcutRows(keymap).map(([keys, desc]) => (
          <div key={keys} className="settings-row-item">
            <span className="settings-row-label">{desc}</span>
            <Kbd size="xs">{keys}</Kbd>
          </div>
        ))}
        <div className="settings-row-item">
          <span className="settings-row-label">Split view right / down</span>
          <Kbd size="xs">Ctrl+\ / Ctrl+Shift+\</Kbd>
        </div>
      </div>
    </section>
  );
}
