/**
 * Inline calendar invite card inside the reader (FR-38): shows meeting title,
 * date/time, location · organizer, Yes / Maybe / No iMIP RSVP buttons, and
 * Meet/Zoom/Teams Join action when an event was extracted from this message.
 */
import { useEffect, useState } from "react";
import { IconCalendar, IconExternal } from "../shared/icons";
import { ipc } from "../shared/ipc";
import { S } from "../shared/strings";
import type { CalendarEvent } from "../shared/types";

const CHOICES = [
  ["yes", S.rsvpYes, "ACCEPTED"],
  ["maybe", S.rsvpMaybe, "TENTATIVE"],
  ["no", S.rsvpNo, "DECLINED"],
] as const;

function formatInviteTime(ev: CalendarEvent): string {
  const start = new Date(ev.start_ms);
  const datePart = start.toLocaleDateString(undefined, {
    weekday: "short",
    month: "short",
    day: "numeric",
  });
  if (ev.all_day) return `${datePart} · ${S.calendarAllDay}`;
  const fmtTime = (ms: number) =>
    new Date(ms).toLocaleTimeString(undefined, {
      hour: "numeric",
      minute: "2-digit",
    });
  if (ev.end_ms && ev.end_ms > ev.start_ms) {
    return `${datePart}, ${fmtTime(ev.start_ms)} – ${fmtTime(ev.end_ms)}`;
  }
  return `${datePart}, ${fmtTime(ev.start_ms)}`;
}

export function InviteCard({ messageId }: { messageId: number }) {
  const [events, setEvents] = useState<CalendarEvent[]>([]);
  const [busyId, setBusyId] = useState<number | null>(null);
  const [feedback, setFeedback] = useState<Record<number, string>>({});

  useEffect(() => {
    let live = true;
    ipc
      .messageInvites(messageId)
      .then((rows) => {
        if (live && Array.isArray(rows)) setEvents(rows);
      })
      .catch(() => {
        if (live) setEvents([]);
      });
    return () => {
      live = false;
    };
  }, [messageId]);

  if (events.length === 0) return null;

  const rsvp = (
    ev: CalendarEvent,
    choice: "yes" | "maybe" | "no",
    label: string,
    partstat: string,
  ) => {
    setBusyId(ev.id);
    ipc
      .calendarRsvp(ev.id, choice)
      .then((sentPartstat) => {
        const finalStat = sentPartstat || partstat;
        setEvents((prev) =>
          prev.map((x) =>
            x.id === ev.id ? { ...x, my_partstat: finalStat } : x,
          ),
        );
        setFeedback((prev) => ({
          ...prev,
          [ev.id]: S.rsvpSent(label, ev.summary ?? "Invitation"),
        }));
      })
      .catch((e) =>
        setFeedback((prev) => ({ ...prev, [ev.id]: String(e) })),
      )
      .finally(() => setBusyId(null));
  };

  return (
    <div className="invite-card-stack" data-testid="invite-cards">
      {events.map((ev) => {
        const org = ev.organizer_cn ?? ev.organizer;
        const subtitle = [ev.location, org].filter(Boolean).join(" · ");
        const cancelled = ev.status.toUpperCase() === "CANCELLED";
        return (
          <div
            key={ev.id}
            className={`invite-card${cancelled ? " is-cancelled" : ""}`}
            data-testid={`invite-card-${ev.id}`}
          >
            <div className="invite-card__head">
              <div className="invite-card__title-row">
                <IconCalendar size={15} />
                <strong className="invite-card__title">
                  {ev.summary || "Invitation"}
                </strong>
                {cancelled && (
                  <span className="invite-card__tag">{S.calendarCancelled}</span>
                )}
                {!cancelled && ev.recurring && (
                  <span className="invite-card__tag">{S.calendarRepeats}</span>
                )}
              </div>
              {ev.join_url && (
                <button
                  type="button"
                  className="ui-btn ui-btn--primary ui-btn--sm"
                  data-testid={`invite-join-${ev.id}`}
                  onClick={() =>
                    void ipc.openExternalUrl(ev.join_url!).catch(() => {})
                  }
                >
                  <IconExternal size={13} />
                  <span>{S.calendarJoin}</span>
                </button>
              )}
            </div>

            <div className="invite-card__when">{formatInviteTime(ev)}</div>
            {subtitle && <div className="invite-card__sub">{subtitle}</div>}

            {ev.can_rsvp && !cancelled && (
              <div className="invite-card__rsvp">
                <span className="invite-card__rsvp-label">{S.calendarGoing}</span>
                {CHOICES.map(([choice, label, partstat]) => {
                  const active = ev.my_partstat === partstat;
                  return (
                    <button
                      key={choice}
                      type="button"
                      className={`rsvp-chip${active ? " is-active" : ""}`}
                      aria-pressed={active}
                      disabled={busyId === ev.id}
                      data-testid={`invite-rsvp-${ev.id}-${choice}`}
                      onClick={() => rsvp(ev, choice, label, partstat)}
                    >
                      {label}
                    </button>
                  );
                })}
              </div>
            )}

            {feedback[ev.id] && (
              <div className="invite-card__feedback" data-testid={`invite-feedback-${ev.id}`}>
                {feedback[ev.id]}
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}
