/**
 * Region 1 of the four-region layout (Phase 11, D-055 §7): a narrow
 * navigation rail — All Inboxes, Snoozed, Calendar, divider, one square
 * tile per account (initials + unread badge + provider badge; full address
 * in the tooltip), "+" add account, Settings gear pinned at the bottom.
 * Region order follows new Outlook / Thunderbird / Mailbird Next.
 */
import {
  IconAdd,
  IconCalendar,
  IconInbox,
  IconSettings,
} from "../shared/icons";
import { S } from "../shared/strings";
import { relativeTime } from "../shared/format";
import type { AccountStatus, AccountSummary, ViewScope } from "../shared/types";

export function initialsOf(a: AccountSummary): string {
  const custom = a.initials?.trim();
  if (custom) return custom.slice(0, 3).toUpperCase();
  const source = (a.display_name || a.email.split("@")[0] || "?").trim();
  const parts = source.split(/[\s._-]+/).filter(Boolean);
  const raw =
    parts.length >= 2 ? parts[0][0] + parts[1][0] : source.slice(0, 2);
  return raw.toUpperCase();
}

const PROVIDER_GLYPH: Record<string, string> = {
  gmail: "G",
  outlook: "O",
  icloud: "i",
  zoho: "Z",
  yahoo: "Y",
  imap: "@",
};

/** Stable account colour from the warm palette (no random hues). */
const TILE_COLORS = ["#3a6b94", "#6b5b95", "#2f7d6d", "#9a5b3f", "#7a6a2f", "#8a3f5f"];
export function tileColor(a: AccountSummary): string {
  if (a.color?.trim()) return a.color.trim();
  let h = 0;
  for (const ch of a.email) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return TILE_COLORS[h % TILE_COLORS.length];
}

export interface AccountRailProps {
  accounts: AccountSummary[];
  statuses: AccountStatus[];
  scope: ViewScope;
  settingsOpen?: boolean;
  onScope: (s: ViewScope) => void;
  onAddAccount?: () => void;
  onOpenSettings?: () => void;
  onContextMenuAccount?: (account: AccountSummary, x: number, y: number) => void;
}

export function AccountRail({
  accounts,
  statuses,
  scope,
  settingsOpen = false,
  onScope,
  onAddAccount,
  onOpenSettings,
  onContextMenuAccount,
}: AccountRailProps) {
  const totalUnread = accounts.reduce((n, a) => n + a.unread, 0);
  const isAll = scope.kind === "unified";
  const item = (
    active: boolean,
    label: string,
    testId: string,
    onClick: () => void,
    icon: React.ReactNode,
    badge?: number,
    dragPayload?: { mime: string; data: string },
  ) => (
    <button
      type="button"
      className={`rail-item${active ? " is-active" : ""}`}
      onClick={onClick}
      title={label}
      aria-label={badge ? `${label}, ${badge} unread` : label}
      aria-current={active ? "page" : undefined}
      data-testid={testId}
      draggable={Boolean(dragPayload)}
      onDragStart={
        dragPayload
          ? (e) => {
              e.dataTransfer.effectAllowed = "copy";
              e.dataTransfer.setData(dragPayload.mime, dragPayload.data);
              e.dataTransfer.setData("text/plain", label);
            }
          : undefined
      }
    >
      {icon}
      {badge ? <span className="rail-badge">{badge > 99 ? "99+" : badge}</span> : null}
    </button>
  );

  return (
    <nav className="account-rail" aria-label={S.railLabel} data-testid="account-rail">
      <div className="account-rail__top">
        {item(
          isAll,
          S.unifiedInbox,
          "nav-unified",
          () => onScope({ kind: "unified", folder: "inbox" }),
          <IconInbox size={20} filled={isAll} />,
          totalUnread,
          {
            mime: "application/x-cracktivity-folder",
            data: JSON.stringify({ accountId: null, folder: "inbox", label: S.unifiedInbox }),
          },
        )}
        {item(scope.kind === "calendar", S.calendar, "nav-calendar", () => onScope({ kind: "calendar" }),
          <IconCalendar size={20} filled={scope.kind === "calendar"} />)}
        <div className="rail-divider" role="separator" />
      </div>

      <div className="account-rail__accounts">
        {accounts.map((a, i) => {
          const active =
            (scope.kind === "account" && scope.id === a.id) ||
            (scope.kind === "followups" && scope.accountId === a.id);
          const statusObj = statuses.find((s) => s.account_id === a.id);
          const st = statusObj?.state;
          const lastOk = statusObj?.last_ok_at ?? a.last_ok_at ?? null;
          const label = a.display_name || a.email;
          const statePart = !a.enabled
            ? " · paused"
            : st === "offline" || st === "auth_failed"
              ? ` · ${st === "auth_failed" || statusObj?.kind === "auth" ? "sign-in problem" : "offline"}`
              : lastOk
                ? ` · Synced ${relativeTime(lastOk)}`
                : "";
          return (
            <button
              type="button"
              key={a.id}
              className={`rail-account${active ? " is-active" : ""}${!a.enabled ? " is-disabled" : ""}`}
              onClick={() => onScope({ kind: "account", id: a.id })}
              title={`${label}${label !== a.email ? ` <${a.email}>` : ""}${i < 9 ? ` · Ctrl+${i + 1}` : ""}${statePart}`}
              aria-label={`${label}${a.unread ? `, ${a.unread} unread` : ""}`}
              aria-current={active ? "page" : undefined}
              data-testid={`nav-account-${a.id}`}
              draggable
              onDragStart={(e) => {
                e.dataTransfer.effectAllowed = "copy";
                e.dataTransfer.setData(
                  "application/x-cracktivity-account",
                  JSON.stringify({ accountId: a.id, label }),
                );
                e.dataTransfer.setData("text/plain", label);
              }}
              onContextMenu={(e) => {
                if (!onContextMenuAccount) return;
                e.preventDefault();
                e.stopPropagation();
                onContextMenuAccount(a, e.clientX, e.clientY);
              }}
            >
              <span className="rail-account__tile" style={{ background: tileColor(a) }}>
                {initialsOf(a)}
              </span>
              {a.unread > 0 && (
                <span className="rail-badge">{a.unread > 99 ? "99+" : a.unread}</span>
              )}
              <span className="rail-provider" aria-hidden="true">
                {PROVIDER_GLYPH[a.provider] ?? "@"}
              </span>
              {(st === "offline" || st === "auth_failed") && (
                <span className="rail-state-dot" aria-hidden="true" />
              )}
            </button>
          );
        })}
        {onAddAccount &&
          item(false, S.addAccountRail, "sidebar-add-account", onAddAccount, <IconAdd size={18} />)}
      </div>

      <div className="account-rail__bottom">
        {item(settingsOpen, S.settings, "nav-settings", () => onOpenSettings?.(),
          <IconSettings size={20} filled={settingsOpen} />)}
      </div>
    </nav>
  );
}
