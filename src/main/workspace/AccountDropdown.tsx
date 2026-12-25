import { useEffect, useRef, useState } from "react";
import { IconChevronDown, IconInbox } from "../../shared/icons";
import { S } from "../../shared/strings";
import type { AccountSummary } from "../../shared/types";
import { tileColor } from "../AccountRail";

export interface AccountDropdownProps {
  accounts: AccountSummary[];
  selectedAccountId: number | null;
  compact?: boolean;
  openSignal?: number;
  onSelect: (accountId: number | null) => void;
}

export function AccountDropdown({
  accounts,
  selectedAccountId,
  compact = false,
  openSignal = 0,
  onSelect,
}: AccountDropdownProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (openSignal > 0) setOpen(true);
  }, [openSignal]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  const activeAccount =
    selectedAccountId !== null
      ? accounts.find((a) => a.id === selectedAccountId)
      : undefined;
  const totalUnread = accounts.reduce((n, a) => n + a.unread, 0);
  const label = activeAccount
    ? activeAccount.display_name || activeAccount.email
    : S.allAccounts;

  return (
    <div className="pane-dropdown" ref={rootRef}>
      <button
        type="button"
        className="pane-dropdown__trigger"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={`Account: ${label}`}
        title={label}
        data-testid="pane-account-dropdown"
        onClick={(e) => {
          e.stopPropagation();
          setOpen((v) => !v);
        }}
      >
        {activeAccount ? (
          <span
            className="pane-account-dot"
            style={{ background: tileColor(activeAccount) }}
            aria-hidden="true"
          />
        ) : (
          <IconInbox size={13} />
        )}
        {!compact && <span className="pane-dropdown__label">{label}</span>}
        <IconChevronDown size={11} />
      </button>
      {open && (
        <div
          className="pane-dropdown__menu"
          role="listbox"
          aria-label={S.settingsAccounts}
        >
          <button
            type="button"
            role="option"
            aria-selected={selectedAccountId === null}
            className={`pane-dropdown__item${selectedAccountId === null ? " is-selected" : ""}`}
            onClick={() => {
              onSelect(null);
              setOpen(false);
            }}
          >
            <IconInbox size={13} />
            <span className="pane-dropdown__item-label">{S.allAccounts}</span>
            {totalUnread > 0 && (
              <span className="pane-dropdown__count">{totalUnread}</span>
            )}
          </button>
          {accounts.map((acc) => {
            const isSel = selectedAccountId === acc.id;
            const accLabel = acc.display_name || acc.email;
            return (
              <button
                key={acc.id}
                type="button"
                role="option"
                aria-selected={isSel}
                className={`pane-dropdown__item${isSel ? " is-selected" : ""}`}
                onClick={() => {
                  onSelect(acc.id);
                  setOpen(false);
                }}
              >
                <span
                  className="pane-account-dot"
                  style={{ background: tileColor(acc) }}
                  aria-hidden="true"
                />
                <span className="pane-dropdown__item-label">{accLabel}</span>
                {acc.unread > 0 && (
                  <span className="pane-dropdown__count">{acc.unread}</span>
                )}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}
