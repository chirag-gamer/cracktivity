/** `?` keyboard shortcuts cheat sheet overlay (FR-30). */
import {
  Dialog,
  DialogActions,
  DialogBody,
  DialogContent,
  DialogSurface,
  DialogTitle,
} from "@fluentui/react-components";
import { IconDismiss, IconKeyboard } from "../shared/icons";
import { S } from "../shared/strings";
import { IconButton, Kbd } from "../shared/ui";
import { KEYMAP_SCHEMES, shortcutRows, type KeymapScheme } from "./keymap";

export function ShortcutsOverlay({
  open,
  onClose,
  scheme = "cracktivity",
}: {
  open: boolean;
  onClose: () => void;
  scheme?: KeymapScheme;
}) {
  const rows: [string, string][] = [
    ...shortcutRows(scheme),
    ["Ctrl+K", S.shortcutPalette],
    ["Ctrl+1..9", S.shortcutAccounts],
    ["Esc", S.shortcutEsc],
    ["?", S.shortcutSelf],
  ];
  const schemeLabel =
    KEYMAP_SCHEMES.find((k) => k.id === scheme)?.label ?? scheme;
  return (
    <Dialog open={open} onOpenChange={(_, d) => !d.open && onClose()}>
      <DialogSurface
        className="shortcuts-surface"
        backdrop={{ className: "dialog-blur-backdrop" }}
      >
        <DialogBody>
          <DialogTitle>
            <span className="dialog-title-row">
              <span className="dialog-title-icon">
                <IconKeyboard size={15} />
              </span>
              <span>
                {S.shortcutsTitle} · {schemeLabel}
              </span>
              <span style={{ marginLeft: "auto" }}>
                <IconButton label={S.cancel} size="xs" onClick={onClose}>
                  <IconDismiss size={14} />
                </IconButton>
              </span>
            </span>
          </DialogTitle>
          <DialogContent>
            <table className="shortcut-table" data-testid="shortcuts-overlay">
              <tbody>
                {rows.map(([k, v]) => (
                  <tr key={k}>
                    <td className="key">
                      <Kbd>{k}</Kbd>
                    </td>
                    <td className="shortcut-desc">{v}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </DialogContent>
          <DialogActions>
            <button type="button" className="link-button" onClick={onClose}>
              {S.cancel}
            </button>
          </DialogActions>
        </DialogBody>
      </DialogSurface>
    </Dialog>
  );
}
