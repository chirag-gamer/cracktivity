import type {
  AccountSummary,
  AccountUnreadDiag,
  AuditRow,
  LogLine,
  McpInfo,
} from "../../shared/types";

export const ACCOUNT_COLOR_PALETTE = [
  "#3a6b94",
  "#6b5b95",
  "#2f7d6d",
  "#9a5b3f",
  "#7a6a2f",
  "#8a3f5f",
] as const;

export interface AccountDraft {
  display_name: string;
  color: string;
  initials: string;
  signature: string;
}

export interface SettingsSectionProps {
  title: string;
  subtitle: string;
  settings: Record<string, unknown>;
  set: (key: string, value: unknown) => Promise<void>;
  bool: (key: string) => boolean;
  str: (key: string) => string;
  accounts: AccountSummary[];
  accountDrafts: Record<number, AccountDraft>;
  setAccountDrafts: React.Dispatch<
    React.SetStateAction<Record<number, AccountDraft>>
  >;
  reload: () => void;
  hosts: string[] | null;
  unreadDiag: AccountUnreadDiag[] | null;
  storage: { db_bytes: number; models_bytes: number } | null;
  audit: AuditRow[];
  logs: LogLine[];
  mcpInfo: McpInfo | null;
  mcpAuditOpen: boolean;
  setMcpAuditOpen: React.Dispatch<React.SetStateAction<boolean>>;
  diagLogsOpen: boolean;
  setDiagLogsOpen: React.Dispatch<React.SetStateAction<boolean>>;
  reloadLogs: () => void;
}
