/**
 * Accessible WAI-ARIA HTML context menu (E-1): portal over `document.body`,
 * keyboard navigation (ArrowUp/Down/Left/Right, Enter, Space, Escape),
 * viewport clamping, and one-level submenus. Never leaks into native menus.
 */
import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { IconCheck, IconChevronRight } from "./icons";

export interface ContextMenuEntry {
  id: string;
  label: string;
  shortcut?: string;
  icon?: React.ReactNode;
  danger?: boolean;
  disabled?: boolean;
  checked?: boolean;
  dividerBefore?: boolean;
  submenu?: ContextMenuEntry[];
  onSelect?: () => void;
}

export interface ContextMenuProps {
  open: boolean;
  x: number;
  y: number;
  items: ContextMenuEntry[];
  onClose: () => void;
  ariaLabel?: string;
  testId?: string;
}

const MENU_EST_WIDTH = 220;
const MENU_EST_HEIGHT = 280;

export function ContextMenu({
  open,
  x,
  y,
  items,
  onClose,
  ariaLabel = "Context menu",
  testId = "context-menu",
}: ContextMenuProps) {
  const menuRef = useRef<HTMLDivElement | null>(null);
  const openerRef = useRef<HTMLElement | null>(null);
  const [focusIdx, setFocusIdx] = useState(0);
  const [openSubId, setOpenSubId] = useState<string | null>(null);
  const [subFocusIdx, setSubFocusIdx] = useState(0);
  const [pos, setPos] = useState({ left: x, top: y });

  useEffect(() => {
    if (!open) return;
    openerRef.current = document.activeElement as HTMLElement | null;
    const firstEnabled = Math.max(
      0,
      items.findIndex((it) => !it.disabled),
    );
    setFocusIdx(firstEnabled);
    setOpenSubId(null);
    setSubFocusIdx(0);
    setPos({
      left: Math.max(8, Math.min(x, (window.innerWidth || 1024) - MENU_EST_WIDTH - 8)),
      top: Math.max(8, Math.min(y, (window.innerHeight || 768) - MENU_EST_HEIGHT - 8)),
    });
    return () => {
      if (openerRef.current && document.body.contains(openerRef.current)) {
        openerRef.current.focus();
      }
    };
  }, [open, x, y, items]);

  useLayoutEffect(() => {
    if (!open || !menuRef.current) return;
    const rect = menuRef.current.getBoundingClientRect();
    const vw = window.innerWidth || 1024;
    const vh = window.innerHeight || 768;
    const clampedLeft = Math.max(8, Math.min(x, vw - Math.max(rect.width, 160) - 8));
    const clampedTop = Math.max(8, Math.min(y, vh - Math.max(rect.height, 80) - 8));
    setPos({ left: clampedLeft, top: clampedTop });
    menuRef.current.focus();
  }, [open, x, y]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: PointerEvent | MouseEvent) => {
      const target = e.target as Node | null;
      if (menuRef.current && target && !menuRef.current.contains(target)) {
        onClose();
      }
    };
    const onWindowChange = () => onClose();
    document.addEventListener("mousedown", onPointerDown, true);
    window.addEventListener("blur", onWindowChange);
    window.addEventListener("resize", onWindowChange);
    return () => {
      document.removeEventListener("mousedown", onPointerDown, true);
      window.removeEventListener("blur", onWindowChange);
      window.removeEventListener("resize", onWindowChange);
    };
  }, [open, onClose]);

  if (!open || items.length === 0) return null;

  const moveIndex = (list: ContextMenuEntry[], current: number, delta: number) => {
    const enabled = list
      .map((item, idx) => (!item.disabled ? idx : -1))
      .filter((idx) => idx >= 0);
    if (enabled.length === 0) return current;
    const posInEnabled = enabled.indexOf(current);
    if (posInEnabled === -1) return enabled[0]!;
    const nextPos = (posInEnabled + delta + enabled.length) % enabled.length;
    return enabled[nextPos]!;
  };

  const activeItem = items[focusIdx];
  const activeSub = activeItem?.id === openSubId ? activeItem.submenu : undefined;

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (openSubId) {
        setOpenSubId(null);
      } else {
        onClose();
      }
      return;
    }
    if (activeSub && activeSub.length > 0) {
      if (e.key === "ArrowLeft") {
        e.preventDefault();
        setOpenSubId(null);
        return;
      }
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setSubFocusIdx((idx) => moveIndex(activeSub, idx, 1));
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setSubFocusIdx((idx) => moveIndex(activeSub, idx, -1));
        return;
      }
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        const chosen = activeSub[subFocusIdx];
        if (chosen && !chosen.disabled && chosen.onSelect) {
          chosen.onSelect();
          onClose();
        }
        return;
      }
    }

    if (e.key === "ArrowDown") {
      e.preventDefault();
      setOpenSubId(null);
      setFocusIdx((idx) => moveIndex(items, idx, 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setOpenSubId(null);
      setFocusIdx((idx) => moveIndex(items, idx, -1));
    } else if (e.key === "ArrowRight") {
      if (activeItem && !activeItem.disabled && activeItem.submenu?.length) {
        e.preventDefault();
        setOpenSubId(activeItem.id);
        setSubFocusIdx(Math.max(0, activeItem.submenu.findIndex((s) => !s.disabled)));
      }
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      if (!activeItem || activeItem.disabled) return;
      if (activeItem.submenu?.length) {
        setOpenSubId(activeItem.id);
        setSubFocusIdx(Math.max(0, activeItem.submenu.findIndex((s) => !s.disabled)));
      } else if (activeItem.onSelect) {
        activeItem.onSelect();
        onClose();
      }
    }
  };

  return createPortal(
    <div
      ref={menuRef}
      role="menu"
      tabIndex={-1}
      aria-label={ariaLabel}
      data-testid={testId}
      className="ctx-menu"
      style={{ left: pos.left, top: pos.top }}
      onKeyDown={handleKeyDown}
    >
      {items.map((item, idx) => {
        const hasSub = Boolean(item.submenu && item.submenu.length > 0);
        const subOpen = hasSub && openSubId === item.id;
        return (
          <React.Fragment key={item.id}>
            {item.dividerBefore && <div className="ctx-menu__sep" role="separator" />}
            <div className="ctx-menu__row-wrap">
              <button
                type="button"
                role="menuitem"
                aria-disabled={item.disabled || undefined}
                aria-haspopup={hasSub ? "menu" : undefined}
                aria-expanded={hasSub ? subOpen : undefined}
                disabled={item.disabled}
                data-testid={`ctx-item-${item.id}`}
                className={`ctx-menu__item${focusIdx === idx ? " is-focused" : ""}${
                  item.danger ? " is-danger" : ""
                }`}
                onMouseEnter={() => {
                  setFocusIdx(idx);
                  setOpenSubId(hasSub && !item.disabled ? item.id : null);
                  if (hasSub && item.submenu) {
                    setSubFocusIdx(Math.max(0, item.submenu.findIndex((s) => !s.disabled)));
                  }
                }}
                onClick={() => {
                  if (item.disabled) return;
                  if (hasSub) {
                    setOpenSubId(subOpen ? null : item.id);
                    return;
                  }
                  item.onSelect?.();
                  onClose();
                }}
              >
                <span className="ctx-menu__icon" aria-hidden="true">
                  {item.checked ? <IconCheck size={13} /> : item.icon ?? null}
                </span>
                <span className="ctx-menu__label">{item.label}</span>
                {item.shortcut && <kbd className="ctx-menu__kbd">{item.shortcut}</kbd>}
                {hasSub && (
                  <span className="ctx-menu__arrow" aria-hidden="true">
                    <IconChevronRight size={12} />
                  </span>
                )}
              </button>

              {subOpen && item.submenu && (
                <div
                  role="menu"
                  className="ctx-menu ctx-menu--sub"
                  data-testid={`ctx-submenu-${item.id}`}
                >
                  {item.submenu.map((sub, sIdx) => (
                    <React.Fragment key={sub.id}>
                      {sub.dividerBefore && (
                        <div className="ctx-menu__sep" role="separator" />
                      )}
                      <button
                        type="button"
                        role="menuitem"
                        disabled={sub.disabled}
                        data-testid={`ctx-item-${sub.id}`}
                        className={`ctx-menu__item${
                          subFocusIdx === sIdx ? " is-focused" : ""
                        }${sub.danger ? " is-danger" : ""}`}
                        onMouseEnter={() => setSubFocusIdx(sIdx)}
                        onClick={() => {
                          if (sub.disabled) return;
                          sub.onSelect?.();
                          onClose();
                        }}
                      >
                        <span className="ctx-menu__icon" aria-hidden="true">
                          {sub.checked ? <IconCheck size={13} /> : sub.icon ?? null}
                        </span>
                        <span className="ctx-menu__label">{sub.label}</span>
                        {sub.shortcut && <kbd className="ctx-menu__kbd">{sub.shortcut}</kbd>}
                      </button>
                    </React.Fragment>
                  ))}
                </div>
              )}
            </div>
          </React.Fragment>
        );
      })}
    </div>,
    document.body,
  );
}
