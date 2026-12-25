/**
 * Shared plain-words time parser for Snooze (Phase G), Send Later (Phase D3),
 * and reminders. Pure function with injected `now` and `workdayStartHour`
 * (default 8 = 08:00).
 */

export interface ParsedTime {
  epochMs: number | null;
  someday?: boolean;
  label: string;
}

const WEEKDAYS: Record<string, number> = {
  sun: 0,
  sunday: 0,
  mon: 1,
  monday: 1,
  tue: 2,
  tues: 2,
  tuesday: 2,
  wed: 3,
  wednesday: 3,
  thu: 4,
  thur: 4,
  thurs: 4,
  thursday: 4,
  fri: 5,
  friday: 5,
  sat: 6,
  saturday: 6,
};

const MONTHS: Record<string, number> = {
  jan: 0,
  january: 0,
  feb: 1,
  february: 1,
  mar: 2,
  march: 2,
  apr: 3,
  april: 3,
  may: 4,
  jun: 5,
  june: 5,
  jul: 6,
  july: 6,
  aug: 7,
  august: 7,
  sep: 8,
  sept: 8,
  september: 8,
  oct: 9,
  october: 9,
  nov: 10,
  november: 10,
  dec: 11,
  december: 11,
};

function parseClockToken(raw: string): { hour: number; minute: number } | null {
  const m = raw.match(/^(\d{1,2})(?::(\d{2}))?\s*(am|pm)?$/i);
  if (!m) return null;
  let hour = Number(m[1]);
  const minute = m[2] ? Number(m[2]) : 0;
  const ap = m[3]?.toLowerCase();
  if (minute < 0 || minute > 59) return null;
  if (ap) {
    if (hour < 1 || hour > 12) return null;
    if (ap === "pm" && hour !== 12) hour += 12;
    if (ap === "am" && hour === 12) hour = 0;
  } else if (hour < 0 || hour > 23) {
    return null;
  }
  return { hour, minute };
}

function atLocalTime(base: Date, hour: number, minute: number): Date {
  const d = new Date(base.getTime());
  d.setHours(hour, minute, 0, 0);
  return d;
}

export function formatParsedTime(epochMs: number, now = Date.now()): string {
  const d = new Date(epochMs);
  const nowDate = new Date(now);
  const sameDay =
    d.getFullYear() === nowDate.getFullYear() &&
    d.getMonth() === nowDate.getMonth() &&
    d.getDate() === nowDate.getDate();
  const timeStr = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
  if (sameDay) return `Today ${timeStr}`;
  const dayStr = d.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" });
  return `${dayStr} ${timeStr}`;
}

export function parsePlainTime(
  input: string,
  now = Date.now(),
  workdayStartHour = 8,
): ParsedTime | null {
  const q = input.trim().toLowerCase().replace(/\s+/g, " ");
  if (!q) return null;

  const base = new Date(now);
  const startH = Math.max(0, Math.min(23, Math.floor(workdayStartHour)));

  if (q === "someday") {
    return { epochMs: null, someday: true, label: "Someday" };
  }

  // Relative durations: "30m", "2h", "in 2 hours", "3d", "1w"
  const rel = q.match(/^(?:in\s+)?(\d+)\s*(m|min|mins|minute|minutes|h|hr|hrs|hour|hours|d|day|days|w|wk|wks|week|weeks)$/);
  if (rel) {
    const n = Number(rel[1]);
    if (n <= 0) return null;
    const u = rel[2]!;
    const mult = u.startsWith("m")
      ? 60_000
      : u.startsWith("h")
        ? 3_600_000
        : u.startsWith("d")
          ? 86_400_000
          : 7 * 86_400_000;
    const ts = now + n * mult;
    return { epochMs: ts, label: formatParsedTime(ts, now) };
  }

  if (q === "later today" || q === "later" || q === "tonight") {
    const d = atLocalTime(base, 18, 0);
    if (d.getTime() <= now) d.setTime(now + 3 * 3_600_000);
    return { epochMs: d.getTime(), label: formatParsedTime(d.getTime(), now) };
  }

  if (q === "this weekend" || q === "weekend") {
    const day = base.getDay();
    const daysUntilSat = day === 6 ? 7 : (6 - day + 7) % 7;
    const d = atLocalTime(base, 9, 0);
    d.setDate(d.getDate() + daysUntilSat);
    return { epochMs: d.getTime(), label: formatParsedTime(d.getTime(), now) };
  }

  if (q === "next week") {
    const day = base.getDay();
    const daysUntilMon = day === 1 ? 7 : (8 - day) % 7 || 7;
    const d = atLocalTime(base, startH, 0);
    d.setDate(d.getDate() + daysUntilMon);
    return { epochMs: d.getTime(), label: formatParsedTime(d.getTime(), now) };
  }

  // "tomorrow [time]"
  if (q === "tomorrow" || q.startsWith("tomorrow ")) {
    const rest = q.slice("tomorrow".length).trim();
    const clk = rest ? parseClockToken(rest) : { hour: startH, minute: 0 };
    if (!clk) return null;
    const d = atLocalTime(base, clk.hour, clk.minute);
    d.setDate(d.getDate() + 1);
    return { epochMs: d.getTime(), label: formatParsedTime(d.getTime(), now) };
  }

  // "today [time]" or bare clock like "3pm", "14:30"
  if (q.startsWith("today ")) {
    const clk = parseClockToken(q.slice("today ".length).trim());
    if (!clk) return null;
    const d = atLocalTime(base, clk.hour, clk.minute);
    if (d.getTime() <= now) return null;
    return { epochMs: d.getTime(), label: formatParsedTime(d.getTime(), now) };
  }
  const bareClock = parseClockToken(q);
  if (bareClock) {
    const d = atLocalTime(base, bareClock.hour, bareClock.minute);
    if (d.getTime() <= now) d.setDate(d.getDate() + 1);
    return { epochMs: d.getTime(), label: formatParsedTime(d.getTime(), now) };
  }

  // Weekday + optional time: "fri", "fri 3pm", "next mon 10:00"
  const parts = q.replace(/^next\s+/, "").split(" ");
  if (parts[0] && WEEKDAYS[parts[0]] !== undefined) {
    const targetDay = WEEKDAYS[parts[0]]!;
    const timeStr = parts.slice(1).join(" ");
    const clk = timeStr ? parseClockToken(timeStr) : { hour: startH, minute: 0 };
    if (!clk) return null;
    const d = atLocalTime(base, clk.hour, clk.minute);
    let delta = (targetDay - d.getDay() + 7) % 7;
    if (delta === 0 && (d.getTime() <= now || q.startsWith("next "))) {
      delta = 7;
    }
    d.setDate(d.getDate() + delta);
    return { epochMs: d.getTime(), label: formatParsedTime(d.getTime(), now) };
  }

  // Month + day [+ time]: "dec 24", "dec 24 2pm"
  if (parts[0] && MONTHS[parts[0]] !== undefined && parts[1]) {
    const month = MONTHS[parts[0]]!;
    const dayNum = Number(parts[1].replace(/(st|nd|rd|th)$/, ""));
    if (!Number.isInteger(dayNum) || dayNum < 1 || dayNum > 31) return null;
    const timeStr = parts.slice(2).join(" ");
    const clk = timeStr ? parseClockToken(timeStr) : { hour: startH, minute: 0 };
    if (!clk) return null;
    const d = new Date(base.getFullYear(), month, dayNum, clk.hour, clk.minute, 0, 0);
    if (d.getTime() <= now) d.setFullYear(d.getFullYear() + 1);
    if (d.getMonth() !== month) return null;
    return { epochMs: d.getTime(), label: formatParsedTime(d.getTime(), now) };
  }

  return null;
}

export function snoozePresets(now = Date.now(), workdayStartHour = 8) {
  return [
    { id: "later_today", label: "Later today", parsed: parsePlainTime("later today", now, workdayStartHour)! },
    { id: "tomorrow", label: "Tomorrow", parsed: parsePlainTime("tomorrow", now, workdayStartHour)! },
    { id: "weekend", label: "This weekend", parsed: parsePlainTime("this weekend", now, workdayStartHour)! },
    { id: "next_week", label: "Next week", parsed: parsePlainTime("next week", now, workdayStartHour)! },
    { id: "someday", label: "Someday", parsed: parsePlainTime("someday", now, workdayStartHour)! },
  ];
}
