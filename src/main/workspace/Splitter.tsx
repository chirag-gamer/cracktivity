import { useRef, useState } from "react";

export interface SplitterProps {
  label: string;
  value: number;
  min: number;
  max: number;
  defaultValue: number;
  className?: string;
  testId?: string;
  onChange: (next: number) => void;
  onDragStateChange?: (dragging: boolean) => void;
}

/**
 * Pointer-capture divider (Phase C2): replaces window mousemove/mouseup
 * resizers with setPointerCapture, rAF-throttled updates, and full keyboard
 * support (ArrowLeft/ArrowRight/Home/End + double-click reset).
 */
export function Splitter({
  label,
  value,
  min,
  max,
  defaultValue,
  className = "",
  testId,
  onChange,
  onDragStateChange,
}: SplitterProps) {
  const [dragging, setDragging] = useState(false);
  const dragRef = useRef<{
    pointerId: number;
    startX: number;
    startValue: number;
    rafId: number | null;
    pending: number | null;
  } | null>(null);

  const clamp = (n: number) => Math.max(min, Math.min(max, Math.round(n)));

  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    dragRef.current = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startValue: value,
      rafId: null,
      pending: null,
    };
    setDragging(true);
    onDragStateChange?.(true);
  };

  const onPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (!d || d.pointerId !== e.pointerId) return;
    d.pending = clamp(d.startValue + (e.clientX - d.startX));
    if (d.rafId === null) {
      d.rafId = window.requestAnimationFrame(() => {
        const cur = dragRef.current;
        if (!cur) return;
        cur.rafId = null;
        if (cur.pending !== null) onChange(cur.pending);
      });
    }
  };

  const endDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (!d || d.pointerId !== e.pointerId) return;
    if (d.rafId !== null) window.cancelAnimationFrame(d.rafId);
    if (d.pending !== null) onChange(d.pending);
    dragRef.current = null;
    try {
      if (e.currentTarget.hasPointerCapture?.(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
    } catch {
      // Ignore if capture was already released
    }
    setDragging(false);
    onDragStateChange?.(false);
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      onChange(clamp(value + (e.key === "ArrowRight" ? 16 : -16)));
    } else if (e.key === "Home") {
      e.preventDefault();
      onChange(min);
    } else if (e.key === "End") {
      e.preventDefault();
      onChange(max);
    }
  };

  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={value}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={0}
      data-testid={testId}
      className={`pane-resizer ${className}${dragging ? " is-dragging" : ""}`}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onDoubleClick={() => onChange(defaultValue)}
      onKeyDown={onKeyDown}
    />
  );
}
