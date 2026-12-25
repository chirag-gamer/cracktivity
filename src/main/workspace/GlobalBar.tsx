import {
  IconCalendar,
  IconCompose,
  IconDismiss,
  IconSearch,
  IconSettings,
  IconSplitVertical,
} from "../../shared/icons";
import { S } from "../../shared/strings";

export interface GlobalBarProps {
  paneCount: number;
  calendarOpen: boolean;
  onCompose: () => void;
  onFocusSearch: () => void;
  onResetLayout: () => void;
  onToggleCalendar: () => void;
  onOpenSettings: () => void;
  onExitSplit: () => void;
}

/**
 * Thin top bar rendered in Split mode (2–5 panes) when AccountRail and
 * AccountPane are hidden (C0b).
 */
export function GlobalBar({
  paneCount,
  calendarOpen,
  onCompose,
  onFocusSearch,
  onResetLayout,
  onToggleCalendar,
  onOpenSettings,
  onExitSplit,
}: GlobalBarProps) {
  return (
    <div className="split-global-bar" data-testid="split-global-bar">
      <div className="split-global-bar__left">
        <button
          type="button"
          className="primary-button split-global-btn"
          onClick={onCompose}
          title="Compose (C)"
        >
          <IconCompose size={13} />
          <span>{S.compose}</span>
        </button>
        <button
          type="button"
          className="subtle-button split-global-btn"
          onClick={onFocusSearch}
          title="Search (/)"
        >
          <IconSearch size={13} />
          <span>{S.search}</span>
        </button>
      </div>
      <div className="split-global-bar__right">
        <span className="split-global-count">{paneCount} panes</span>
        <button
          type="button"
          className="subtle-button split-global-btn"
          onClick={onResetLayout}
          title={S.resetLayout}
          data-testid="split-reset-layout"
        >
          <IconSplitVertical size={13} />
          <span>{S.resetLayout}</span>
        </button>
        <button
          type="button"
          className={`subtle-button split-global-btn${calendarOpen ? " is-active" : ""}`}
          onClick={onToggleCalendar}
          title={S.calendar}
          data-testid="split-calendar-btn"
        >
          <IconCalendar size={13} />
          <span>{S.calendar}</span>
        </button>
        <button
          type="button"
          className="subtle-button split-global-btn"
          onClick={onOpenSettings}
          title={S.settings}
        >
          <IconSettings size={13} />
          <span>{S.settings}</span>
        </button>
        <button
          type="button"
          className="subtle-button split-global-btn"
          onClick={onExitSplit}
          data-testid="split-exit-btn"
        >
          <IconDismiss size={13} />
          <span>{S.exitSplit}</span>
        </button>
      </div>
    </div>
  );
}
