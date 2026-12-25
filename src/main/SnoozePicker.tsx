import { useMemo, useState } from "react";
import { Switch } from "@fluentui/react-components";
import { IconClock, IconDismiss } from "../shared/icons";
import { S } from "../shared/strings";
import { formatParsedTime, parsePlainTime, snoozePresets } from "../shared/timeParse";

export interface SnoozePickerProps {
  open: boolean;
  defaultReturnOnReply: boolean;
  workdayStartHour?: number;
  onConfirm: (snoozedUntilMs: number, returnOnReply: boolean) => void;
  onClose: () => void;
}

/**
 * Local snooze picker (Phase G, FR-37 / D-062). Presets + plain-English
 * custom time input + remembered "Return early if someone replies" toggle.
 */
export function SnoozePicker({
  open,
  defaultReturnOnReply,
  workdayStartHour = 8,
  onConfirm,
  onClose,
}: SnoozePickerProps) {
  const [customInput, setCustomInput] = useState("");
  const [returnOnReply, setReturnOnReply] = useState(defaultReturnOnReply);
  const presets = useMemo(
    () => (open ? snoozePresets(Date.now(), workdayStartHour) : []),
    [open, workdayStartHour],
  );
  const parsed = useMemo(
    () => parsePlainTime(customInput, Date.now(), workdayStartHour),
    [customInput, workdayStartHour],
  );

  if (!open) return null;

  return (
    <div
      className="snooze-popover"
      role="dialog"
      aria-label={S.snoozeAction}
      data-testid="snooze-picker"
      onClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          onClose();
        }
      }}
    >
      <div className="snooze-popover__head">
        <span className="snooze-popover__title">
          <IconClock size={14} />
          <span>{S.snoozeAction}</span>
        </span>
        <button
          type="button"
          className="icon-button"
          aria-label={S.cancel}
          onClick={onClose}
        >
          <IconDismiss size={13} />
        </button>
      </div>

      <div className="snooze-presets">
        {presets
          .filter((p) => p.parsed.epochMs != null)
          .map((p) => (
            <button
              key={p.id}
              type="button"
              className="snooze-preset-btn"
              data-testid={`snooze-preset-${p.id}`}
              onClick={() => onConfirm(p.parsed.epochMs!, returnOnReply)}
            >
              <span>{p.label}</span>
              <span className="snooze-preset-time">{formatParsedTime(p.parsed.epochMs!)}</span>
            </button>
          ))}
      </div>

      <form
        className="snooze-custom-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (parsed?.epochMs != null) onConfirm(parsed.epochMs, returnOnReply);
        }}
      >
        <input
          type="text"
          className="snooze-custom-input"
          placeholder='Or type: "tomorrow 9am", "in 3h", "next mon"'
          aria-label="Custom snooze time"
          data-testid="snooze-custom-input"
          value={customInput}
          autoFocus
          onChange={(e) => setCustomInput(e.target.value)}
        />
        {parsed?.epochMs != null && (
          <button
            type="submit"
            className="primary-button snooze-custom-apply"
            data-testid="snooze-custom-submit"
          >
            {parsed.label}
          </button>
        )}
      </form>

      <div className="snooze-toggle-row">
        <Switch
          checked={returnOnReply}
          label={S.snoozeReturnOnReply}
          data-testid="snooze-return-on-reply"
          onChange={(_, d) => setReturnOnReply(d.checked)}
        />
      </div>

      <p className="snooze-local-hint">{S.snoozeLocalHint}</p>
    </div>
  );
}
