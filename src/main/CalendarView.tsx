/**
 * Calendar (FR-38, D-055): events built only from invites (.ics) in mail —
 * no calendar server. Left: month grid with event dots; right: agenda
 * grouped by day with time / title / place · organizer, RSVP chips
 * (iMIP REPLY to the organizer) and a Join button for Meet/Zoom/Teams.
 * Past events are dimmed; a dismissible toast confirms each reply.
 */
import { useCallback, useEffect, useMemo, useState } from "react";
import { IconArrowLeft, IconArrowRight, IconDismiss } from "../shared/icons";
import { ipc } from "../shared/ipc";
import { S } from "../shared/strings";
import type { CalendarEvent } from "../shared/types";

const DAY = 86_400_000;
const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate());
const sameDay = (a: Date, b: Date) =>
  a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
const time = (ms: number) =>
  new Date(ms).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });

function dayLabel(d: Date, today: Date): string {
  if (sameDay(d, today)) return S.calendarToday;
  if (sameDay(d, new Date(today.getTime() + DAY))) return S.calendarTomorrow;
  return d.toLocaleDateString(undefined, { weekday: "long", month: "short", day: "numeric" });
}

const CHOICES = [
  ["yes", S.rsvpYes, "ACCEPTED"],
  ["maybe", S.rsvpMaybe, "TENTATIVE"],
  ["no", S.rsvpNo, "DECLINED"],
] as const;

export function CalendarView({ now = () => new Date() }: { now?: () => Date }) {
  const today = startOfDay(now());
  const [month, setMonth] = useState(new Date(today.getFullYear(), today.getMonth(), 1));
  const [events, setEvents] = useState<CalendarEvent[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [busy, setBusy] = useState<number | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  // Window: the shown month (for dots) plus the next 60 days (agenda).
  const range = useMemo(() => {
    const from = new Date(month.getFullYear(), month.getMonth(), 1).getTime() - 7 * DAY;
    const to = Math.max(
      new Date(month.getFullYear(), month.getMonth() + 1, 1).getTime() + 7 * DAY,
      today.getTime() + 60 * DAY,
    );
    return { from, to };
  }, [month, today]);

  const load = useCallback(() => {
    ipc
      .calendarEvents(range.from, range.to)
      .then((e) => {
        setEvents(e);
        setError(null);
      })
      .catch((e) => setError(String(e)));
  }, [range.from, range.to]);

  useEffect(() => {
    load();
  }, [load]);

  const rsvp = (ev: CalendarEvent, choice: "yes" | "maybe" | "no", label: string) => {
    setBusy(ev.id);
    ipc
      .calendarRsvp(ev.id, choice)
      .then(() => {
        setToast(S.rsvpSent(label, ev.summary ?? "Invitation"));
        load();
      })
      .catch((e) => setToast(String(e)))
      .finally(() => setBusy(null));
  };

  // Month grid (Sunday-first, 6 weeks).
  const gridStart = new Date(month.getFullYear(), month.getMonth(), 1 - month.getDay());
  const cells = Array.from({ length: 42 }, (_, i) =>
    new Date(gridStart.getFullYear(), gridStart.getMonth(), gridStart.getDate() + i),
  );
  const hasEvent = (d: Date) => events.some((e) => sameDay(new Date(e.start_ms), d));

  const upcoming = events
    .filter((e) => (e.end_ms ?? e.start_ms) >= today.getTime())
    .sort((a, b) => a.start_ms - b.start_ms);
  const groups: { day: Date; items: CalendarEvent[] }[] = [];
  for (const e of upcoming) {
    const d = startOfDay(new Date(e.start_ms));
    const g = groups.find((x) => sameDay(x.day, d));
    if (g) g.items.push(e);
    else groups.push({ day: d, items: [e] });
  }
  const nowMs = now().getTime();

  return (
    <section className="calendar-view" data-testid="calendar-view" aria-label={S.calendar}>
      <header className="calendar-head">
        <div>
          <h1 className="calendar-title">{S.calendar}</h1>
          <p className="calendar-sub">{S.calendarSubtitle}</p>
        </div>
        <button
          type="button"
          className="ui-btn ui-btn--ghost"
          disabled={refreshing}
          onClick={() => {
            setRefreshing(true);
            ipc
              .calendarRefresh()
              .catch(() => 0)
              .finally(() => {
                setRefreshing(false);
                load();
              });
          }}
          data-testid="calendar-refresh"
        >
          {refreshing ? "Refreshing…" : S.calendarRefresh}
        </button>
      </header>
      {error && <p className="mail-status mail-status--warn">{error}</p>}
      <div className="calendar-body">
        <div className="calendar-month" aria-label="Month">
          <div className="calendar-month__nav">
            <span className="calendar-month__label">
              {month.toLocaleDateString(undefined, { month: "long", year: "numeric" })}
            </span>
            <span>
              <button
                type="button"
                className="icon-btn"
                aria-label="Previous month"
                onClick={() => setMonth(new Date(month.getFullYear(), month.getMonth() - 1, 1))}
              >
                <IconArrowLeft size={14} />
              </button>
              <button
                type="button"
                className="icon-btn"
                aria-label="Next month"
                onClick={() => setMonth(new Date(month.getFullYear(), month.getMonth() + 1, 1))}
              >
                <IconArrowRight size={14} />
              </button>
            </span>
          </div>
          <div className="calendar-grid" role="grid">
            {["S", "M", "T", "W", "T", "F", "S"].map((d, i) => (
              <span key={`h${i}`} className="calendar-grid__dow">
                {d}
              </span>
            ))}
            {cells.map((d) => (
              <span
                key={d.toISOString()}
                className={`calendar-grid__day${d.getMonth() !== month.getMonth() ? " is-other" : ""}${
                  sameDay(d, today) ? " is-today" : ""
                }`}
              >
                {d.getDate()}
                {hasEvent(d) && <i className="calendar-dot" aria-label="has events" />}
              </span>
            ))}
          </div>
        </div>

        <div className="calendar-agenda" data-testid="calendar-agenda">
          {groups.length === 0 && <p className="calendar-empty">{S.calendarEmpty}</p>}
          {groups.map((g) => (
            <div key={g.day.toISOString()} className="agenda-day">
              <h2 className="agenda-day__label">{dayLabel(g.day, today)}</h2>
              {g.items.map((ev) => {
                const past = (ev.end_ms ?? ev.start_ms) < nowMs;
                const cancelled = ev.status === "CANCELLED";
                const who = ev.organizer_cn || ev.organizer;
                return (
                  <article
                    key={ev.id}
                    className={`agenda-event${past ? " is-past" : ""}${cancelled ? " is-cancelled" : ""}`}
                    data-testid="agenda-event"
                  >
                    <div className="agenda-event__time">
                      {ev.all_day
                        ? S.calendarAllDay
                        : `${time(ev.start_ms)}${ev.end_ms ? ` – ${time(ev.end_ms)}` : ""}`}
                      {ev.recurring && <span className="agenda-event__repeats">{S.calendarRepeats}</span>}
                    </div>
                    <span className="agenda-event__bar" aria-hidden="true" />
                    <div className="agenda-event__main">
                      <div className="agenda-event__title">
                        {ev.summary || "(untitled event)"}
                        {cancelled && <span className="agenda-event__tag">{S.calendarCancelled}</span>}
                      </div>
                      {(ev.location || who) && (
                        <div className="agenda-event__meta">
                          {[ev.location, who].filter(Boolean).join(" · ")}
                        </div>
                      )}
                      {ev.can_rsvp && !cancelled && (
                        <div className="agenda-event__rsvp" role="group" aria-label={S.calendarGoing}>
                          <span className="agenda-event__going">{S.calendarGoing}</span>
                          {CHOICES.map(([choice, label, partstat]) => (
                            <button
                              key={choice}
                              type="button"
                              className={`rsvp-chip${ev.my_partstat === partstat ? " is-selected" : ""}`}
                              aria-pressed={ev.my_partstat === partstat}
                              disabled={busy === ev.id || past}
                              onClick={() => rsvp(ev, choice, label)}
                              data-testid={`rsvp-${choice}`}
                            >
                              {label}
                            </button>
                          ))}
                        </div>
                      )}
                    </div>
                    {ev.join_url && !cancelled && (
                      <button
                        type="button"
                        className="join-btn"
                        disabled={past}
                        onClick={() => ipc.openExternalUrl(ev.join_url!).catch(() => {})}
                        data-testid="calendar-join"
                      >
                        {S.calendarJoin}
                      </button>
                    )}
                  </article>
                );
              })}
            </div>
          ))}
        </div>
      </div>
      {toast && (
        <div className="calendar-toast" role="status" data-testid="calendar-toast">
          <span>{toast}</span>
          <button type="button" aria-label="Dismiss" onClick={() => setToast(null)}>
            <IconDismiss size={12} />
          </button>
        </div>
      )}
    </section>
  );
}
