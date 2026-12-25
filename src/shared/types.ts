/** Shared shapes mirroring the Rust `Serialize` structs (src-tauri/src). */

export interface Addr {
  name?: string | null;
  email: string;
}

export interface AccountSummary {
  id: number;
  provider: string;
  email: string;
  display_name: string | null;
  sync_state: string;
  enabled: boolean;
  unread: number;
  color?: string | null;
  initials?: string | null;
  notify_mode?: string;
  auth_type?: string;
  last_ok_at?: number | null;
  imap_host?: string | null;
  imap_port?: number | null;
  smtp_host?: string | null;
  smtp_port?: number | null;
  signature?: string | null;
}

export interface AccountStatus {
  account_id: number;
  /** connecting | syncing | ok | offline | auth_failed */
  state: string;
  error: string | null;
  kind?: "network" | "auth" | "config" | "protocol" | string | null;
  last_ok_at?: number | null;
}

export interface ModelInfo {
  id: string;
  context_length: number | null;
  max_output_tokens: number | null;
  capabilities: string[];
}

export interface AccountUnreadDiag {
  account_id: number;
  email: string;
  local_unread: number;
  server_unseen: number | null;
  server_messages: number | null;
  idle_active: boolean;
}

export interface ThreadRow {
  thrid: string;
  account_id: number;
  account_email: string;
  subject: string;
  snippet: string;
  from: Addr | null;
  last_date: number;
  msg_count: number;
  unread_count: number;
  starred: boolean;
  importance: string | null;
  muted: boolean;
  snoozed_until?: number | null;
  returned_from_snooze?: boolean;
}

export interface MessageRow {
  id: number;
  account_id: number;
  folder_id: number;
  uid: number;
  subject: string | null;
  from: Addr[];
  to: Addr[];
  date: number;
  unread: boolean;
  starred: boolean;
  snippet: string;
  has_body: boolean;
  importance: string | null;
  message_id: string | null;
  cc: Addr[];
}

export interface OpenedBody {
  text: string | null;
  html: string | null;
  blocked_images: number;
  tracking_count: number;
  snippet: string;
}

/** Structured AI failure (A-3): every AI surface shows message + action. */
export interface AiFailure {
  kind: string;
  message: string;
  action: "open_settings_ai" | "sign_in_chatgpt" | "download_model" | "retry" | null;
}

export interface CachedSummary {
  summary: string;
  engine: string;
  model: string | null;
  created_at: number;
}

/** One invite occurrence (FR-38; events come only from .ics in mail). */
export interface CalendarEvent {
  id: number;
  account_id: number;
  message_id: number | null;
  uid: string;
  status: string;
  summary: string | null;
  location: string | null;
  organizer: string | null;
  organizer_cn: string | null;
  start_ms: number;
  end_ms: number | null;
  all_day: boolean;
  recurring: boolean;
  join_url: string | null;
  my_partstat: string | null;
  can_rsvp: boolean;
}

export type FolderRole = "inbox" | "sent" | "drafts" | "archive" | "junk" | "trash" | "snoozed";

export interface FolderCount {
  role: string;
  unread: number;
  total: number;
}

export interface CustomFolderNode {
  id: number;
  account_id: number;
  name: string;
  path: string[];
  unread: number;
  total: number;
  is_gmail: boolean;
}

export interface QueuedSendInfo {
  draft_id: number;
  queued: boolean;
  send_after: number;
  delay_secs: number;
}

export interface SearchRow {
  message_id: number;
  thrid: string | null;
  account_id: number;
  subject: string;
  snippet: string;
  from: Addr | null;
  date: number;
  unread: boolean;
  /** False for server-search-expanded rows (headers only, FR-9). */
  has_body: boolean;
  /** Winning folder role of this search match (inbox, sent, drafts, archive, junk, trash, all). */
  folder_role?: FolderRole | "all" | null;
}

export type ImportanceFilter = "all" | "important";

export interface ConnectionTestResult {
  imap_ok: boolean;
  smtp_ok: boolean;
  imap_error: string | null;
  smtp_error: string | null;
  capabilities: string[];
}

export interface McpClientInfo {
  id: string;
  label: string;
  path: string;
}

export interface McpInfo {
  exe_path: string;
  clients: McpClientInfo[];
}

/** The selected view: unified or account-scoped folder, follow-ups, or subscriptions. */
export type ViewScope =
  | { kind: "unified"; folder?: FolderRole }
  | { kind: "account"; id: number; folder?: FolderRole }
  | { kind: "custom_folder"; accountId: number; folderId: number; name: string; isGmail?: boolean }
  | { kind: "followups"; accountId?: number }
  | { kind: "cleanup" }
  | { kind: "calendar" };

// ------------------------------------------------------------------ Phase 4

/** One "Waiting for Reply" row (FR-13). */
export interface FollowupRow {
  thrid: string;
  account_id: number;
  account_email: string;
  subject: string;
  snippet: string;
  to: Addr | null;
  sent_date: number;
  days_waiting: number;
}

/** One sender row of the subscription-cleanup view (FR-14). */
export interface SubscriptionRow {
  sender_email: string;
  sender_name: string | null;
  account_id: number;
  received: number;
  opened: number;
  last_date: number;
  list_unsubscribe: string | null;
  list_unsub_post: string | null;
}

/** Where an archived message went. the FR-14 Undo input. */
export interface ArchivedRef {
  account_id: number;
  from_folder: string;
  to_folder: string;
  new_uid: number;
}

export interface DraftRow {
  id: number;
  account_id: number;
  thread_id: number | null;
  to: Addr[];
  cc: Addr[];
  subject: string | null;
  body_text: string | null;
  in_reply_to: string | null;
  status: string;
  error: string | null;
  send_after?: number | null;
  updated_at: number;
}

export interface AiStatus {
  enabled: boolean;
  engine: string;
  tier: string;
  tier_reason: string;
  tier_is_override: boolean;
  model_downloaded: boolean;
  engine_present?: boolean;
  sidecar_running: boolean;
  byo_configured: Record<string, boolean> & {
    openai: boolean;
    anthropic: boolean;
    xai: boolean;
  };
  chatgpt_email?: string | null;
  chatgpt_model?: string | null;
  model_disk_bytes: number;
}

/** Audit tail row: id, at, actor, action, detail json. */
export type AuditRow = [number, number, string, string, string];

/** Diagnostics log-buffer row (Phase 5): in-memory only, oldest first. */
export interface LogLine {
  ts: number;
  level: "info" | "error";
  msg: string;
}

export interface TemplateRow {
  id: number;
  account_id: number | null;
  name: string;
  subject: string;
  body_text: string;
  created_at: number;
  updated_at: number;
}

export interface RuleCondition {
  field: "from" | "to" | "subject" | "header" | string;
  op: "contains" | "equals" | string;
  value: string;
}

export interface RuleMatch {
  all: boolean;
  conditions: RuleCondition[];
}

export interface RuleAction {
  mark_read?: boolean;
  star?: boolean;
  important?: boolean | null;
  archive?: boolean;
  trash?: boolean;
  move_to?: string | null;
}

export interface RuleRow {
  id: number;
  account_id: number | null;
  name: string;
  enabled: boolean;
  match_json: string;
  action_json: string;
  position: number;
  created_at: number;
  updated_at: number;
}

export interface RulePreviewHit {
  message_id: number;
  account_id: number;
  subject: string;
  from: Addr[];
}

export interface SenderPolicyRow {
  account_id: number;
  sender_email: string;
  received: number;
  blocked: boolean;
  screened: number;
  updated_at: number;
}
