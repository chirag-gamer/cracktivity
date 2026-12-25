import { useEffect, useRef, useState } from "react";
import { IconDismiss, IconMore, IconSearch } from "../../shared/icons";
import { S } from "../../shared/strings";
import type {
  AccountSummary,
  CustomFolderNode,
  FolderCount,
  FolderRole,
  ImportanceFilter,
  ViewScope,
} from "../../shared/types";
import { AccountDropdown } from "./AccountDropdown";
import { FolderDropdown } from "./FolderDropdown";

export interface PaneHeaderProps {
  paneId: string;
  paneWidth: number;
  focused: boolean;
  accounts: AccountSummary[];
  scope: ViewScope;
  filter: ImportanceFilter;
  folderCounts: FolderCount[];
  customFolders: CustomFolderNode[];
  searchValue: string;
  accountMenuSignal: number;
  folderMenuSignal: number;
  onChangeSearch: (q: string) => void;
  onSelectAccount: (accountId: number | null) => void;
  onSelectFolder: (folder: FolderRole, filter?: ImportanceFilter) => void;
  onSelectCustomFolder: (node: CustomFolderNode) => void;
  onMovePane: (direction: "left" | "right" | "above" | "below") => void;
  onDuplicate: () => void;
  onExitSplit: () => void;
  onResetLayout: () => void;
  onClose: () => void;
}

export function PaneHeader({
  paneId,
  paneWidth,
  focused,
  accounts,
  scope,
  filter,
  folderCounts,
  customFolders,
  searchValue,
  accountMenuSignal,
  folderMenuSignal,
  onChangeSearch,
  onSelectAccount,
  onSelectFolder,
  onSelectCustomFolder,
  onMovePane,
  onDuplicate,
  onExitSplit,
  onResetLayout,
  onClose,
}: PaneHeaderProps) {
  const [searchOpen, setSearchOpen] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  const selectedAccountId =
    scope.kind === "account"
      ? scope.id
      : scope.kind === "custom_folder"
        ? scope.accountId
        : null;

  const isVeryNarrow = paneWidth > 0 && paneWidth < 280;
  const isNarrow = paneWidth > 0 && paneWidth < 360;

  useEffect(() => {
    if (!menuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (!menuRef.current?.contains(e.target as Node)) setMenuOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setMenuOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [menuOpen]);

  return (
    <div
      className={`split-pane-header${focused ? " is-focused" : ""}`}
      data-testid={`pane-header-${paneId}`}
      draggable
      onDragStart={(e) => {
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("application/x-cracktivity-pane", paneId);
        e.dataTransfer.setData("text/plain", paneId);
        const paneEl = e.currentTarget.closest(".split-mailbox-pane") as HTMLElement | null;
        if (paneEl && e.dataTransfer.setDragImage) {
          e.dataTransfer.setDragImage(paneEl, 24, 16);
        }
      }}
    >
      <div className="split-pane-header__pickers">
        <AccountDropdown
          accounts={accounts}
          selectedAccountId={selectedAccountId}
          compact={isVeryNarrow}
          openSignal={accountMenuSignal}
          onSelect={onSelectAccount}
        />
        <FolderDropdown
          scope={scope}
          filter={filter}
          folderCounts={folderCounts}
          customFolders={customFolders}
          compact={isVeryNarrow}
          openSignal={folderMenuSignal}
          onSelectFolder={onSelectFolder}
          onSelectCustomFolder={onSelectCustomFolder}
        />
      </div>

      {searchOpen && !isNarrow && (
        <input
          type="search"
          className="split-pane-header__search"
          placeholder={S.paneSearchPlaceholder}
          aria-label={S.paneSearchPlaceholder}
          value={searchValue}
          autoFocus
          onChange={(e) => onChangeSearch(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              onChangeSearch("");
              setSearchOpen(false);
            }
          }}
        />
      )}

      <div className="split-pane-header__actions">
        {!isNarrow && (
          <button
            type="button"
            className={`split-pane-icon-btn${searchOpen ? " is-active" : ""}`}
            title={S.paneSearchPlaceholder}
            aria-label={S.paneSearchPlaceholder}
            onClick={() => {
              if (searchOpen) onChangeSearch("");
              setSearchOpen((v) => !v);
            }}
          >
            <IconSearch size={13} />
          </button>
        )}

        <div className="pane-dropdown" ref={menuRef}>
          <button
            type="button"
            className="split-pane-icon-btn"
            title="Pane actions"
            aria-label="Pane actions"
            aria-expanded={menuOpen}
            data-testid={`pane-more-${paneId}`}
            onClick={() => setMenuOpen((v) => !v)}
          >
            <IconMore size={13} />
          </button>
          {menuOpen && (
            <div className="pane-dropdown__menu pane-dropdown__menu--right" role="menu">
              {isNarrow && (
                <button
                  type="button"
                  role="menuitem"
                  className="pane-dropdown__item"
                  onClick={() => {
                    setMenuOpen(false);
                    setSearchOpen((v) => !v);
                  }}
                >
                  <span className="pane-dropdown__item-label">
                    {searchOpen ? "Clear filter" : S.paneSearchPlaceholder}
                  </span>
                </button>
              )}
              <button
                type="button"
                role="menuitem"
                className="pane-dropdown__item"
                onClick={() => {
                  setMenuOpen(false);
                  onMovePane("left");
                }}
              >
                <span className="pane-dropdown__item-label">{S.paneMoveTo} left</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="pane-dropdown__item"
                onClick={() => {
                  setMenuOpen(false);
                  onMovePane("right");
                }}
              >
                <span className="pane-dropdown__item-label">{S.paneMoveTo} right</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="pane-dropdown__item"
                onClick={() => {
                  setMenuOpen(false);
                  onMovePane("above");
                }}
              >
                <span className="pane-dropdown__item-label">{S.paneMoveTo} top</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="pane-dropdown__item"
                onClick={() => {
                  setMenuOpen(false);
                  onMovePane("below");
                }}
              >
                <span className="pane-dropdown__item-label">{S.paneMoveTo} bottom</span>
              </button>
              <div className="pane-dropdown__divider" role="separator" />
              <button
                type="button"
                role="menuitem"
                className="pane-dropdown__item"
                onClick={() => {
                  setMenuOpen(false);
                  onDuplicate();
                }}
              >
                <span className="pane-dropdown__item-label">{S.paneDuplicate}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="pane-dropdown__item"
                onClick={() => {
                  setMenuOpen(false);
                  onResetLayout();
                }}
              >
                <span className="pane-dropdown__item-label">{S.resetLayout}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="pane-dropdown__item"
                onClick={() => {
                  setMenuOpen(false);
                  onExitSplit();
                }}
              >
                <span className="pane-dropdown__item-label">{S.exitSplit}</span>
              </button>
            </div>
          )}
        </div>

        <button
          type="button"
          className="split-pane-icon-btn"
          title={S.paneClose}
          aria-label={S.paneClose}
          data-testid={`pane-close-${paneId}`}
          onClick={onClose}
        >
          <IconDismiss size={13} />
        </button>
      </div>
    </div>
  );
}
