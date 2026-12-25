/**
 * Typed IPC client (L1-testable: every function goes through
 * `@tauri-apps/api/core`'s `invoke`, which vitest intercepts with mockIPC).
 * Argument names are camelCase on this side; Tauri maps them to the Rust
 * snake_case parameters.
 */
import { invoke, Channel } from "@tauri-apps/api/core";
import type {
  AccountStatus,
  AccountSummary,
  AccountUnreadDiag,
  AiStatus,
  ArchivedRef,
  AuditRow,
  ConnectionTestResult,
  CustomFolderNode,
  DraftRow,
  FolderCount,
  FolderRole,
  FollowupRow,
  ImportanceFilter,
  LogLine,
  McpInfo,
  MessageRow,
  ModelInfo,
  OpenedBody,
  QueuedSendInfo,
  AiFailure,
  CachedSummary,
  CalendarEvent,
  RulePreviewHit,
  RuleRow,
  SearchRow,
  SenderPolicyRow,
  SubscriptionRow,
  TemplateRow,
  ThreadRow,
} from "./types";

export const ipc = {
  listAccounts: () => invoke<AccountSummary[]>("list_accounts"),
  accountStatuses: () => invoke<AccountStatus[]>("account_statuses"),
  threadList: (
    accountId: number | null,
    filter: ImportanceFilter,
    limit = 200,
    offset = 0,
    folder: FolderRole = "inbox",
  ) =>
    invoke<ThreadRow[]>("thread_list", {
      accountId,
      filter,
      limit,
      offset,
      ...(folder !== "inbox" ? { folder } : {}),
    }),
  folderCounts: (accountId?: number | null) =>
    invoke<FolderCount[]>("folder_counts", { accountId: accountId ?? null }),
  customFolders: (accountId: number) =>
    invoke<CustomFolderNode[]>("custom_folders", { accountId }),
  threadListCustomFolder: (
    accountId: number,
    folderId: number,
    limit = 200,
    offset = 0,
  ) =>
    invoke<ThreadRow[]>("thread_list_custom_folder", {
      accountId,
      folderId,
      limit,
      offset,
    }),
  threadMessages: (thrid: string, folder?: FolderRole) =>
    invoke<MessageRow[]>(
      "thread_messages",
      folder && folder !== "inbox" ? { thrid, folder } : { thrid },
    ),
  messageBody: (messageId: number, showImages?: boolean) =>
    invoke<OpenedBody>("message_body", {
      messageId,
      showImages: showImages ?? null,
    }),
  fetchMessageBody: (messageId: number) =>
    invoke<boolean>("fetch_message_body", { messageId }),
  messageOpened: (messageId: number) =>
    invoke<void>("message_opened", { messageId }),
  setSenderImages: (messageId: number, allow: boolean) =>
    invoke<void>("set_sender_images", { messageId, allow }),
  searchMessages: (
    query: string,
    alsoServer?: boolean,
    filters?: {
      from?: string;
      unreadOnly?: boolean;
      importantOnly?: boolean;
      accountId?: number | null;
      folderRole?: string | null;
    },
  ) =>
    invoke<SearchRow[]>(
      "search_messages",
      filters
        ? {
            query,
            alsoServer: alsoServer ?? null,
            from: filters.from ?? null,
            unreadOnly: filters.unreadOnly ?? null,
            importantOnly: filters.importantOnly ?? null,
            accountId: filters.accountId ?? null,
            ...(filters.folderRole ? { folderRole: filters.folderRole } : {}),
          }
        : {
            query,
            alsoServer: alsoServer ?? null,
          },
    ),
  markRead: (messageId: number, read: boolean) =>
    invoke<void>("mark_read", { messageId, read }),
  setStarred: (messageId: number, starred: boolean) =>
    invoke<void>("set_starred", { messageId, starred }),
  archiveMessage: (messageId: number) =>
    invoke<void>("archive_message", { messageId }),
  trashThread: (threadId: string) =>
    invoke<void>("trash_thread", { threadId }),
  reportSpam: (threadId: string) =>
    invoke<void>("report_spam", { threadId }),
  moveThreadToFolder: (threadId: string, folderName: string) =>
    invoke<void>("move_thread_to_folder", { threadId, folderName }),
  setThreadMuted: (threadId: string, muted: boolean) =>
    invoke<void>("set_thread_muted", { threadId, muted }),
  setImportance: (messageId: number, important: boolean) =>
    invoke<void>("set_importance", { messageId, important }),
  testAccountConnection: (
    providerId: string,
    email: string,
    password: string,
    opts?: {
      imapHost?: string;
      imapPort?: number;
      imapTls?: string;
      smtpHost?: string;
      smtpPort?: number;
      smtpUsername?: string;
    },
  ) =>
    invoke<ConnectionTestResult>("test_account_connection", {
      providerId,
      email,
      password,
      imapHost: opts?.imapHost ?? null,
      imapPort: opts?.imapPort ?? null,
      imapTls: opts?.imapTls ?? null,
      smtpHost: opts?.smtpHost ?? null,
      smtpPort: opts?.smtpPort ?? null,
      smtpUsername: opts?.smtpUsername ?? null,
    }),
  setAccountAppearance: (args: {
    accountId: number;
    displayName?: string | null;
    color?: string | null;
    initials?: string | null;
  }) =>
    invoke<AccountSummary>("set_account_appearance", {
      accountId: args.accountId,
      displayName: args.displayName ?? null,
      color: args.color ?? null,
      initials: args.initials ?? null,
    }),
  setAccountNotifyMode: (accountId: number, mode: "all" | "important" | "muted") =>
    invoke<void>("set_account_notify_mode", { accountId, mode }),
  testNotification: () => invoke<void>("test_notification"),
  oauthConnectAccount: (
    providerId: string,
    emailHint?: string,
    clientId?: string | null,
    clientSecret?: string | null,
  ) =>
    invoke<AccountSummary>("oauth_connect_account", {
      providerId,
      emailHint: emailHint ?? null,
      clientId: clientId ?? null,
      clientSecret: clientSecret ?? null,
    }),
  oauthReauthAccount: (accountId: number) =>
    invoke<void>("oauth_reauth_account", { accountId }),
  setAccountEnabled: (accountId: number, enabled: boolean) =>
    invoke<void>("set_account_enabled", { accountId, enabled }),
  removeAccount: (accountId: number, deleteLocalData?: boolean) =>
    invoke<void>("remove_account", {
      accountId,
      deleteLocalData: deleteLocalData ?? true,
    }),
  updateAccountEndpoints: (args: {
    accountId: number;
    imapHost?: string | null;
    imapPort?: number | null;
    imapTls?: string | null;
    smtpHost?: string | null;
    smtpPort?: number | null;
    smtpUsername?: string | null;
    password?: string | null;
    verifyConnection?: boolean;
  }) =>
    invoke<AccountSummary>("update_account_endpoints", {
      accountId: args.accountId,
      imapHost: args.imapHost ?? null,
      imapPort: args.imapPort ?? null,
      imapTls: args.imapTls ?? null,
      smtpHost: args.smtpHost ?? null,
      smtpPort: args.smtpPort ?? null,
      smtpUsername: args.smtpUsername ?? null,
      password: args.password ?? null,
      verifyConnection: args.verifyConnection ?? true,
    }),
  addAccount: (
    providerId: string,
    email: string,
    password: string,
    imapHost?: string,
    imapPort?: number,
    smtpHost?: string,
    smtpPort?: number,
    opts?: {
      imapTls?: string;
      smtpUsername?: string;
      verifyConnection?: boolean;
    },
  ) =>
    invoke<AccountSummary>(
      "add_account",
      opts
        ? {
            providerId,
            email,
            password,
            imapHost: imapHost ?? null,
            imapPort: imapPort ?? null,
            smtpHost: smtpHost ?? null,
            smtpPort: smtpPort ?? null,
            imapTls: opts.imapTls ?? null,
            smtpUsername: opts.smtpUsername ?? null,
            verifyConnection: opts.verifyConnection ?? null,
          }
        : {
            providerId,
            email,
            password,
            imapHost: imapHost ?? null,
            imapPort: imapPort ?? null,
            smtpHost: smtpHost ?? null,
            smtpPort: smtpPort ?? null,
          },
    ),
  syncNow: () => invoke<void>("sync_now"),
  hidePanel: () => invoke<void>("hide_panel"),

  // -- Phase 4: follow-ups (FR-13)
  followupsList: (accountId: number | null) =>
    invoke<FollowupRow[]>("followups_list", { accountId: accountId ?? null }),
  setFollowupDays: (days: number) =>
    invoke<void>("set_followup_days", { days }),

  // -- Phase 4: subscription cleanup (FR-14)
  cleanupList: () => invoke<SubscriptionRow[]>("cleanup_list"),
  unsubscribeSender: (
    sender: string,
    listUnsubscribe: string,
    listUnsubPost: string | null,
  ) =>
    invoke<number>("unsubscribe_sender", {
      sender,
      listUnsubscribe,
      listUnsubPost: listUnsubPost ?? null,
    }),
  bulkArchiveSender: (sender: string) =>
    invoke<{ archived: number; undo: ArchivedRef[] }>("bulk_archive_sender", {
      sender,
    }),
  undoBulkArchive: (undo: ArchivedRef[]) =>
    invoke<void>("undo_bulk_archive", { undo }),
  openMailto: (mailto: string) => invoke<void>("open_mailto", { mailto }),
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),
  openComposerWindow: (stateJson: string) =>
    invoke<void>("open_composer_window", { stateJson }),

  // -- Phase 4: compose/drafts (FR-17/18)
  saveDraft: (d: {
    accountId: number;
    to: { email: string; name?: string | null }[];
    cc: { email: string; name?: string | null }[];
    subject: string;
    bodyText: string;
    inReplyTo?: string | null;
    threadId?: number | null;
    draftId?: number | null;
  }) =>
    invoke<number>("save_draft", {
      accountId: d.accountId,
      to: d.to,
      cc: d.cc,
      subject: d.subject,
      bodyText: d.bodyText,
      inReplyTo: d.inReplyTo ?? null,
      threadId: d.threadId ?? null,
      draftId: d.draftId ?? null,
    }),
  listDrafts: (onlyPending?: boolean) =>
    invoke<DraftRow[]>("list_drafts", { onlyPending: onlyPending ?? null }),
  deleteDraft: (draftId: number) => invoke<void>("delete_draft", { draftId }),
  sendDraft: (draftId: number) => invoke<void>("send_draft", { draftId }),
  queueSend: (draftId: number, delaySecs?: number | null) =>
    invoke<QueuedSendInfo>("queue_send", {
      draftId,
      delaySecs: delaySecs ?? null,
    }),
  cancelSend: (draftId: number) => invoke<boolean>("cancel_send", { draftId }),
  setDraftAccount: (draftId: number, accountId: number) =>
    invoke<void>("set_draft_account", { draftId, accountId }),
  defaultFromAccount: (
    replyAccountId?: number | null,
    scopedAccountId?: number | null,
  ) =>
    invoke<number | null>("default_from_account", {
      replyAccountId: replyAccountId ?? null,
      scopedAccountId: scopedAccountId ?? null,
    }),
  pendingSendsCount: () => invoke<number>("pending_sends_count"),
  flushPendingSends: (discard?: boolean) =>
    invoke<number>("flush_pending_sends", { discard: discard ?? false }),
  forceQuitApp: () => invoke<void>("force_quit_app"),

  // -- Phase 4: AI (FR-20..25)
  aiStatus: () => invoke<AiStatus>("ai_status"),
  aiSetEnabled: (enabled: boolean) =>
    invoke<void>("ai_set_enabled", { enabled }),
  aiDownloadModel: (onNotice: (text: string) => void, onDone: () => void) => {
    const channel = new Channel<{ type: string; text?: string }>();
    channel.onmessage = (msg) => {
      if (msg.type === "Notice" && msg.text) onNotice(msg.text);
      if (msg.type === "Done") onDone();
    };
    return invoke<void>("ai_download_model", { onEvent: channel });
  },
  aiDeleteModel: () => invoke<void>("ai_delete_model"),
  aiSetKey: (kind: string, key: string | null) =>
    invoke<void>("ai_set_key", { kind, key: key ?? null }),
  aiFetchModels: async (
    kind: string,
    baseUrl: string,
    apiKey?: string | null,
    apiFormat?: "openai" | "anthropic" | null,
    allowInsecureHttp?: boolean,
  ): Promise<ModelInfo[]> => {
    const raw = await invoke<Array<ModelInfo | string>>("ai_fetch_models", {
      kind,
      baseUrl,
      apiKey: apiKey ?? null,
      apiFormat: apiFormat ?? null,
      allowInsecureHttp: allowInsecureHttp ?? false,
    });
    if (!Array.isArray(raw)) return [];
    return raw.map((item) =>
      typeof item === "string"
        ? { id: item, context_length: null, max_output_tokens: null, capabilities: [] }
        : {
            id: item.id,
            context_length: item.context_length ?? null,
            max_output_tokens: item.max_output_tokens ?? null,
            capabilities: Array.isArray(item.capabilities) ? item.capabilities : [],
          },
    );
  },
  aiChatgptConnect: () => invoke<string>("ai_chatgpt_connect"),
  aiChatgptCancel: () => invoke<void>("ai_chatgpt_cancel"),
  aiChatgptDisconnect: () => invoke<void>("ai_chatgpt_disconnect"),
  aiStream: (
    command:
      | "ai_summarize"
      | "ai_draft_reply"
      | "ai_compose_draft"
      | "ai_rewrite_text",
    args: Record<string, unknown>,
    onDelta: (text: string) => void,
    onNotice: (text: string) => void,
    onDone: () => void,
    onError?: (failure: AiFailure) => void,
  ) => {
    const channel = new Channel<{
      type: string;
      text?: string;
      kind?: string;
      message?: string;
      action?: AiFailure["action"];
    }>();
    channel.onmessage = (msg) => {
      if (msg.type === "Delta" && msg.text) onDelta(msg.text);
      else if (msg.type === "Notice" && msg.text) onNotice(msg.text);
      else if (msg.type === "Error")
        onError?.({
          kind: msg.kind ?? "provider",
          message: msg.message ?? "AI request failed",
          action: msg.action ?? null,
        });
      else if (msg.type === "Done") onDone();
    };
    return invoke<void>(command, { ...args, onEvent: channel });
  },
  calendarEvents: (fromMs: number, toMs: number) =>
    invoke<CalendarEvent[]>("calendar_events", { fromMs, toMs }),
  calendarRefresh: () => invoke<number>("calendar_refresh"),
  messageInvites: (messageId: number) =>
    invoke<CalendarEvent[]>("message_invites", { messageId }),
  calendarRsvp: (eventId: number, choice: "yes" | "maybe" | "no") =>
    invoke<string>("calendar_rsvp", { eventId, choice }),
  aiSummaryCached: (threadId: string) =>
    invoke<CachedSummary | null>("ai_summary_cached", { threadId }),

  // -- Phase 4/5: settings + MCP (FR-26/27)
  getSettings: () => invoke<Record<string, unknown>>("get_settings"),
  setSetting: (key: string, value: unknown) =>
    invoke<void>("set_setting", { key, value }),
  mcpRegister: (client: string) => invoke<string>("mcp_register", { client }),
  mcpInfo: () => invoke<McpInfo>("mcp_info"),
  mcpAuditTail: (limit?: number) =>
    invoke<AuditRow[]>("mcp_audit_tail", { limit: limit ?? null }),
  diagnosticsHosts: () => invoke<string[]>("diagnostics_hosts"),
  diagnosticsUnread: () => invoke<AccountUnreadDiag[]>("diagnostics_unread"),
  storageUsage: () =>
    invoke<{ db_bytes: number; models_bytes: number }>("storage_usage"),

  // -- Phase 5: appearance + diagnostics
  setPanelHotkey: (hotkey: string) =>
    invoke<void>("set_panel_hotkey", { hotkey }),
  diagnosticsLogs: () => invoke<LogLine[]>("diagnostics_logs"),
  clearDiagnosticsLogs: () => invoke<void>("diagnostics_clear_logs"),
  pruneCache: () => invoke<number>("prune_cache"),
  setAccountSignature: (accountId: number, signature: string | null) =>
    invoke<void>("set_account_signature", { accountId, signature }),
  scheduleSend: (draftId: number, sendAtMs: number) =>
    invoke<QueuedSendInfo>("schedule_send", { draftId, sendAtMs }),
  listTemplates: (accountId?: number | null) =>
    invoke<TemplateRow[]>("list_templates", { accountId: accountId ?? null }),
  upsertTemplate: (args: {
    id?: number | null;
    accountId?: number | null;
    name: string;
    subject: string;
    bodyText: string;
  }) =>
    invoke<number>("upsert_template", {
      id: args.id ?? null,
      accountId: args.accountId ?? null,
      name: args.name,
      subject: args.subject,
      bodyText: args.bodyText,
    }),
  deleteTemplate: (id: number) => invoke<void>("delete_template", { id }),
  listRules: (accountId?: number | null) =>
    invoke<RuleRow[]>("list_rules", { accountId: accountId ?? null }),
  upsertRule: (args: {
    id?: number | null;
    accountId?: number | null;
    name: string;
    enabled: boolean;
    matchJson: string;
    actionJson: string;
    position?: number;
  }) =>
    invoke<number>("upsert_rule", {
      id: args.id ?? null,
      accountId: args.accountId ?? null,
      name: args.name,
      enabled: args.enabled,
      matchJson: args.matchJson,
      actionJson: args.actionJson,
      position: args.position ?? 0,
    }),
  deleteRule: (id: number) => invoke<void>("delete_rule", { id }),
  testRuleAgainstInbox: (matchJson: string, accountId?: number | null) =>
    invoke<RulePreviewHit[]>("test_rule_against_inbox", {
      accountId: accountId ?? null,
      matchJson,
    }),
  blockSender: (accountId: number, email: string) =>
    invoke<void>("block_sender", { accountId, email }),
  unblockSender: (accountId: number, email: string) =>
    invoke<void>("unblock_sender", { accountId, email }),
  screenSender: (accountId: number, email: string, decision: number) =>
    invoke<void>("screen_sender", { accountId, email, decision }),
  listBlockedSenders: (accountId?: number | null) =>
    invoke<SenderPolicyRow[]>("list_blocked_senders", { accountId: accountId ?? null }),
  listScreenerSenders: (accountId?: number | null) =>
    invoke<SenderPolicyRow[]>("list_screener_senders", { accountId: accountId ?? null }),
  snoozeThread: (thrid: string, snoozedUntilMs: number, returnOnReply = true) =>
    invoke<void>("snooze_thread", { thrid, snoozedUntilMs, returnOnReply }),
  unsnoozeThread: (thrid: string) =>
    invoke<void>("unsnooze_thread", { thrid }),
  dismissSnoozeChip: (thrid: string) =>
    invoke<void>("dismiss_snooze_chip", { thrid }),
  exportMbox: (destPath: string, accountId?: number | null) =>
    invoke<number>("export_mbox", { accountId: accountId ?? null, destPath }),
  backupEncryptedDb: (destPath: string) =>
    invoke<number>("backup_encrypted_db", { destPath }),
  openWindowsDefaultApps: () => invoke<void>("open_windows_default_apps"),
  seedTempPreview: () => invoke<void>("seed_temp_preview_cmd"),
  clearTempPreview: () => invoke<number>("clear_temp_preview_cmd"),
  appVersion: () => invoke<string>("app_version"),
};
