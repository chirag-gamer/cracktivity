/**
 * Right pane: thread reader (FR-16) with the Phase-4 AI affordances
 * (FR-21/22: summarize + draft reply) and tracking badges (FR-15).
 * HTML bodies render inside a sandboxed iframe (`sandbox=""`. no scripts,
 * unique origin, no IPC access, spec §10.2) whose srcDoc was already
 * sanitized in Rust and carries its own CSP meta (spec §8.4).
 */
import { memo, useEffect, useRef, useState } from "react";
import {
  IconArchive,
  IconClock,
  IconCommand,
  IconCompose,
  IconDismiss,
  IconImage,
  IconKeyboard,
  IconMail,
  IconReply,
  IconSearch,
  IconShield,
  IconSparkle,
  IconStar,
} from "../shared/icons";
import { ipc } from "../shared/ipc";
import { S } from "../shared/strings";
import { formatParsedTime } from "../shared/timeParse";
import { Avatar, BadgePill, Kbd, UiButton } from "../shared/ui";
import { senderName, relativeTime } from "../shared/format";
import type { AiFailure, MessageRow, OpenedBody } from "../shared/types";
import { hostOf, linkTextMismatch } from "./mailLinks";
import { AiFailureBanner } from "./AiFailureBanner";
import { InviteCard } from "./InviteCard";

/**
 * The mail iframe's sandbox. `allow-same-origin` WITHOUT `allow-scripts`:
 * nothing inside the frame can execute, while the parent can measure the
 * content (single scroll for the whole thread) and intercept link clicks
 * (MDN <iframe>: only the combination with allow-scripts is dangerous).
 * Pinned by a test — never add scripts/forms/popups/top-navigation/modals.
 */
export const MAIL_FRAME_SANDBOX = "allow-same-origin";

function openLink(href: string) {
  ipc.openExternalUrl(href).catch(() => {});
}

function MailFrame({
  body,
  onShowImages,
  onAlwaysShowImages,
}: {
  body: OpenedBody;
  onShowImages: () => void;
  onAlwaysShowImages: () => void;
}) {
  const frameRef = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(120);
  const [hoverUrl, setHoverUrl] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<{ href: string; text: string } | null>(null);

  useEffect(() => {
    const frame = frameRef.current;
    if (!frame) return;
    let ro: ResizeObserver | undefined;
    let roFrame: ResizeObserver | undefined;
    const anchorOf = (t: EventTarget | null) =>
      (t as Element | null)?.closest?.("a[href]") as HTMLAnchorElement | null;
    const fit = () => {
      const doc = frame.contentDocument;
      if (doc?.documentElement) {
        setHeight(Math.max(40, doc.documentElement.scrollHeight));
      }
    };
    const onClick = (e: MouseEvent) => {
      const a = anchorOf(e.target);
      if (!a) return;
      e.preventDefault();
      const href = a.getAttribute("href") ?? "";
      const text = a.textContent ?? "";
      if (linkTextMismatch(text, href)) setConfirm({ href, text: text.trim() });
      else openLink(href);
    };
    const onOver = (e: MouseEvent) => setHoverUrl(anchorOf(e.target)?.getAttribute("href") ?? null);
    const onLoad = () => {
      fit();
      const doc = frame.contentDocument;
      if (!doc) return;
      doc.addEventListener("click", onClick);
      doc.addEventListener("mouseover", onOver);
      doc.addEventListener("mouseleave", () => setHoverUrl(null));
      // Capture-phase load/error ensures iframe height grows as proxied images finish loading.
      doc.addEventListener("load", fit, true);
      doc.addEventListener("error", fit, true);
      if (typeof ResizeObserver !== "undefined" && doc.documentElement) {
        ro = new ResizeObserver(fit);
        ro.observe(doc.documentElement);
      }
    };
    frame.addEventListener("load", onLoad);
    if (typeof ResizeObserver !== "undefined") {
      roFrame = new ResizeObserver(fit);
      roFrame.observe(frame);
    }
    return () => {
      frame.removeEventListener("load", onLoad);
      ro?.disconnect();
      roFrame?.disconnect();
    };
  }, [body.html]);

  if (!body.html) {
    return <pre className="mail-text">{body.text || body.snippet || ""}</pre>;
  }
  return (
    <div className="mail-frame-wrap">
      {(body.blocked_images > 0 || body.tracking_count > 0) && (
        <div className="badge-row" data-testid="tracking-badge">
          <span className="badge badge--shield">
            <IconShield size={14} />
            <span>
              {body.tracking_count > 0
                ? S.blockedTrackers(body.tracking_count)
                : S.remoteImagesBlocked(body.blocked_images)}
            </span>
          </span>
          {body.blocked_images > (body.tracking_count ?? 0) && (
            <div className="badge-row__actions">
              <button
                type="button"
                className="link-button"
                data-testid="show-images"
                title={S.imagesAllowedNote}
                onClick={onShowImages}
              >
                <IconImage size={13} />
                <span>{S.loadImages}</span>
              </button>
              <button
                type="button"
                className="link-button"
                data-testid="show-images-always"
                title={S.imagesAllowedNote}
                onClick={onAlwaysShowImages}
              >
                <span>{S.alwaysFromSender}</span>
              </button>
            </div>
          )}
        </div>
      )}
      <div className="mail-paper">
        <iframe
          ref={frameRef}
          title={S.mailFrameTitle}
          sandbox={MAIL_FRAME_SANDBOX}
          srcDoc={body.html}
          className="mail-frame"
          data-testid="mail-frame"

          style={{ height }}
        />
        {hoverUrl && (
          <div className="mail-link-preview" data-testid="link-preview" role="status">
            {hoverUrl}
          </div>
        )}
      </div>
      {confirm && (
        <div className="link-confirm" role="alertdialog" aria-label={S.linkMismatchTitle} data-testid="link-confirm">
          <strong>{S.linkMismatchTitle}</strong>
          <p>{S.linkMismatchBody(confirm.text, hostOf(confirm.href) ?? confirm.href)}</p>
          <div className="link-confirm__actions">
            <UiButton variant="secondary" onClick={() => setConfirm(null)}>
              {S.cancel}
            </UiButton>
            <UiButton
              variant="primary"
              onClick={() => {
                openLink(confirm.href);
                setConfirm(null);
              }}
            >
              {S.openLink}
            </UiButton>
          </div>
        </div>
      )}
    </div>
  );
}

function MessageCard({
  m,
  threadSubject,
}: {
  m: MessageRow;
  threadSubject?: string | null;
}) {
  const [body, setBody] = useState<OpenedBody | null>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const [showImages, setShowImages] = useState(false);
  const [fetchState, setFetchState] = useState<"idle" | "fetching" | "failed">("idle");

  useEffect(() => {
    let live = true;
    const load = () =>
      ipc
        .messageBody(m.id, showImages || undefined)
        .then((b) => live && setBody(b))
        .catch(() => live && setBody(null));
    if (m.has_body) {
      void load();
    } else {
      // Fetch-on-open (spec §4.5): download the body, then render it.
      setFetchState("fetching");
      ipc
        .fetchMessageBody(m.id)
        .then((ok) => {
          if (!live) return;
          if (ok) {
            setFetchState("idle");
            void load();
          } else {
            setFetchState("failed");
            ipc.messageOpened(m.id).catch(() => {});
          }
        })
        .catch(() => {
          if (!live) return;
          setFetchState("failed");
          ipc.messageOpened(m.id).catch(() => {});
        });
    }
    return () => {
      live = false;
    };
  }, [m.id, m.has_body, reloadKey, showImages]);

  const fromSender = m.from[0] ?? null;
  const name = senderName(fromSender);
  const showCardSubject =
    Boolean(m.subject) &&
    threadSubject !== undefined &&
    threadSubject !== null &&
    (m.subject ?? "").trim() !== threadSubject.trim();

  return (
    <article className="msg-card" data-testid="msg-card" data-message-id={m.id}>
      <header className="msg-head">
        <div className="msg-author-info">
          <Avatar name={name} seed={fromSender?.email ?? name} size="md" />
          <div className="msg-author-details">
            <div className="msg-author-top">
              <span className="msg-author-name">{name}</span>
              {fromSender?.email && (
                <span className="msg-email-pill">{fromSender.email}</span>
              )}
            </div>
            <span className="msg-to">
              to {m.to.map((a) => a.name || a.email).join(", ") || "me"}
            </span>
          </div>
        </div>

        <div className="msg-meta-right">
          <span className="msg-date-time">{relativeTime(m.date)}</span>
        </div>
      </header>

      {showCardSubject && <div className="msg-subject">{m.subject}</div>}

      <InviteCard messageId={m.id} />

      {body ? (
        <MailFrame
          body={body}
          onShowImages={() => setShowImages(true)}
          onAlwaysShowImages={() =>
            ipc
              .setSenderImages(m.id, true)
              .then(() => setReloadKey((k) => k + 1))
              .catch(() => {})
          }
        />
      ) : fetchState === "fetching" ? (
        <p className="mail-status" data-testid="body-downloading">
          {S.readerDownloading}
        </p>
      ) : (
        <>
          {fetchState === "failed" && (
            <p className="mail-status mail-status--warn" data-testid="body-download-failed">
              {S.readerDownloadFailed}{" "}
              <button
                type="button"
                className="link-button"
                onClick={() => {
                  setFetchState("idle");
                  setReloadKey((k) => k + 1);
                }}
              >
                {S.retry}
              </button>
            </p>
          )}
          <pre className="mail-text">{m.snippet}</pre>
        </>
      )}
    </article>
  );
}

export interface ReaderProps {
  messages: MessageRow[];
  onMarkRead: (m: MessageRow) => void;
  /** AI master switch state (FR-25: affordances hidden when off). */
  aiEnabled: boolean;
  /** Selected thread id, for the AI actions. */
  threadId: string | null;
  /** Opens the composer with an AI-drafted reply (FR-22). */
  onDraftReply: (threadId: string, instruction: string) => void;
  onReply?: () => void;
  onArchiveThread?: () => void;
  onToggleStarThread?: () => void;
  onSnoozeThread?: () => void;
  onUnsnoozeThread?: () => void;
  onDismissSnoozeChip?: () => void;
  snoozedUntil?: number | null;
  returnedFromSnooze?: boolean;
  onBlockSender?: (accountId: number, email: string) => void;
  onRefresh?: () => void;
  onCompose?: () => void;
  onFocusSearch?: () => void;
  onOpenPalette?: () => void;
  onOpenShortcuts?: () => void;
  /** Opens Settings → AI (the fix for most AI failures, A-3). */
  onOpenAiSettings?: () => void;
  onContextMenuThread?: (thrid: string, x: number, y: number) => void;
}

export const Reader = memo(function Reader({
  messages,
  onMarkRead,
  aiEnabled,
  threadId,
  onDraftReply,
  onReply,
  onArchiveThread,
  onToggleStarThread,
  onSnoozeThread,
  onUnsnoozeThread,
  onDismissSnoozeChip,
  snoozedUntil,
  returnedFromSnooze,
  onBlockSender,
  onRefresh,
  onCompose,
  onFocusSearch,
  onOpenPalette,
  onOpenShortcuts,
  onOpenAiSettings,
  onContextMenuThread,
}: ReaderProps) {
  const [summary, setSummary] = useState<string | null>(null);
  const [summaryBusy, setSummaryBusy] = useState(false);
  const [summaryFailure, setSummaryFailure] = useState<AiFailure | null>(null);
  const [summaryCached, setSummaryCached] = useState(false);
  const summarizeReqRef = useRef(0);

  // Reset thread summary, invalidate any in-flight stream when switching
  // threads, and show a cached summary of an unchanged thread instantly.
  useEffect(() => {
    const reqId = ++summarizeReqRef.current;
    setSummary(null);
    setSummaryBusy(false);
    setSummaryFailure(null);
    setSummaryCached(false);
    if (returnedFromSnooze && threadId && onDismissSnoozeChip) {
      onDismissSnoozeChip();
    }
    if (!threadId || !aiEnabled) return;
    ipc
      .aiSummaryCached(threadId)
      .then((c) => {
        if (c && reqId === summarizeReqRef.current) {
          setSummary(c.summary);
          setSummaryCached(true);
        }
      })
      .catch(() => {});
  }, [threadId, aiEnabled]);

  if (messages.length === 0) {
    return (
      <div className="pane-reader empty" role="status">
        <div className="reader-empty-card">
          <div className="reader-empty-icon" aria-hidden="true">
            <IconMail size={28} />
          </div>
          <h2 className="reader-empty-title">{S.noSelection}</h2>
          <p className="reader-empty-desc">
            Select a thread from the list or use the unified command bar above.
          </p>

          {(onCompose || onFocusSearch || onOpenPalette || onOpenShortcuts) && (
            <div className="reader-empty-actions-grid">
              {onCompose && (
                <UiButton
                  variant="primary"
                  size="sm"
                  icon={<IconCompose size={14} />}
                  kbd="C"
                  onClick={onCompose}
                >
                  Compose
                </UiButton>
              )}
              {onFocusSearch && (
                <UiButton
                  variant="secondary"
                  size="sm"
                  icon={<IconSearch size={14} />}
                  kbd="/"
                  onClick={onFocusSearch}
                >
                  Search mail
                </UiButton>
              )}
              {onOpenPalette && (
                <UiButton
                  variant="secondary"
                  size="sm"
                  icon={<IconCommand size={14} />}
                  kbd="Ctrl+K"
                  onClick={onOpenPalette}
                >
                  Commands
                </UiButton>
              )}
              {onOpenShortcuts && (
                <UiButton
                  variant="subtle"
                  size="sm"
                  icon={<IconKeyboard size={14} />}
                  kbd="?"
                  onClick={onOpenShortcuts}
                >
                  Shortcuts
                </UiButton>
              )}
            </div>
          )}

          <div className="reader-shortcut-grid" aria-label="Quick keyboard shortcuts">
            <div className="reader-shortcut-item">
              <span>Navigate threads</span>
              <span className="reader-shortcut-keys">
                <Kbd size="xs">J</Kbd>
                <Kbd size="xs">K</Kbd>
              </span>
            </div>
            <div className="reader-shortcut-item">
              <span>Archive selected</span>
              <Kbd size="xs">E</Kbd>
            </div>
            <div className="reader-shortcut-item">
              <span>Reply to thread</span>
              <Kbd size="xs">R</Kbd>
            </div>
            <div className="reader-shortcut-item">
              <span>Toggle star</span>
              <Kbd size="xs">S</Kbd>
            </div>
          </div>
        </div>
      </div>
    );
  }

  const latest = messages[messages.length - 1];
  const quickChips = [
    "Sounds good, thanks!",
    "Let me check and get back to you",
    "Can we talk this week?",
  ];

  const triggerReply = () => {
    onReply?.();
  };

  const triggerArchive = () => {
    if (onArchiveThread) {
      onArchiveThread();
    } else if (latest) {
      ipc
        .archiveMessage(latest.id)
        .then(() => onRefresh?.())
        .catch(() => {});
    }
  };

  const triggerStar = () => {
    if (onToggleStarThread) {
      onToggleStarThread();
    } else if (latest) {
      ipc
        .setStarred(latest.id, !latest.starred)
        .then(() => onRefresh?.())
        .catch(() => {});
    }
  };

  const runSummarize = () => {
    if (!threadId) return;
    const reqId = ++summarizeReqRef.current;
    const live = () => reqId === summarizeReqRef.current;
    setSummaryBusy(true);
    setSummaryFailure(null);
    setSummaryCached(false);
    setSummary("");
    ipc
      .aiStream(
        "ai_summarize",
        { threadId },
        (t) => {
          if (live()) setSummary((s) => (s ?? "") + t);
        },
        (n) => {
          if (live()) setSummary((s) => `${s ?? ""}\n[${n}]`);
        },
        () => {
          if (live()) setSummaryBusy(false);
        },
        (f) => {
          if (!live()) return;
          setSummaryFailure(f);
          setSummaryBusy(false);
        },
      )
      .catch((e) => {
        if (!live()) return;
        setSummaryBusy(false);
        // The Error event normally arrived first; keep it, else show the raw error.
        setSummaryFailure(
          (prev) => prev ?? { kind: "provider", message: String(e), action: "retry" },
        );
      });
  };

  const cancelSummarize = () => {
    summarizeReqRef.current += 1;
    setSummaryBusy(false);
    setSummary(null);
  };

  return (
    <div
      className="pane-reader"
      data-testid="reader"
      onContextMenu={(e) => {
        if (!threadId || !onContextMenuThread) return;
        const t = e.target as HTMLElement | null;
        if (t?.closest("input, textarea, [contenteditable='true']")) return;
        e.preventDefault();
        e.stopPropagation();
        onContextMenuThread(threadId, e.clientX, e.clientY);
      }}
    >
      <header className="reader-toolbar">
        <div className="reader-action-group">
          <button
            type="button"
            className="reader-btn"
            title="Archive thread (e)"
            onClick={triggerArchive}
          >
            <IconArchive size={14} />
            <span>{S.archive}</span>
            <Kbd size="xs">e</Kbd>
          </button>
          <button
            type="button"
            className="reader-btn"
            title="Toggle read (u)"
            onClick={() => {
              if (latest) onMarkRead(latest);
            }}
          >
            <IconMail size={14} />
            <span>{latest?.unread ? S.markRead : S.markUnread}</span>
            <Kbd size="xs">u</Kbd>
          </button>
          <button
            type="button"
            className={`reader-btn${latest?.starred ? " is-starred" : ""}`}
            title="Star thread (s)"
            onClick={triggerStar}
          >
            <IconStar
              size={14}
              filled={latest?.starred}
              style={latest?.starred ? { color: "var(--star-color)" } : undefined}
            />
            <span>{latest?.starred ? "Starred" : "Star"}</span>
            <Kbd size="xs">s</Kbd>
          </button>
          <button
            type="button"
            className="reader-btn"
            title="Reply (r)"
            onClick={triggerReply}
          >
            <IconReply size={14} />
            <span>Reply</span>
            <Kbd size="xs">r</Kbd>
          </button>
          {onSnoozeThread && (
            <button
              type="button"
              className="reader-btn"
              title="Snooze (h)"
              data-testid="reader-snooze"
              onClick={onSnoozeThread}
            >
              <IconClock size={14} />
              <span>{S.snoozeAction}</span>
              <Kbd size="xs">h</Kbd>
            </button>
          )}
          {onBlockSender && latest?.from?.[0]?.email && (
            <button
              type="button"
              className="reader-btn"
              title={S.blockSender}
              data-testid="reader-block-sender"
              onClick={() => onBlockSender(latest.account_id, latest.from![0]!.email)}
            >
              <IconShield size={14} />
              <span>{S.blockSender}</span>
            </button>
          )}
        </div>

        {aiEnabled && threadId && (
          <div className="reader-action-group" data-testid="ai-bar">
            <button
              type="button"
              className="reader-btn ai-btn"
              data-testid="ai-summarize"
              disabled={summaryBusy}
              onClick={runSummarize}
            >
              <IconSparkle size={14} />
              <span>{summaryBusy ? S.aiSummarizing : S.aiSummarize}</span>
            </button>
            <button
              type="button"
              className="reader-btn ai-btn"
              data-testid="ai-draft-reply"
              onClick={() => onDraftReply(threadId, "Reply to this thread")}
            >
              <IconSparkle size={14} />
              <span>{S.aiDraftReply}</span>
            </button>
          </div>
        )}
      </header>

      <div className="reader-content">
        <div className="reader-subject-bar">
          <h1 className="reader-subject-title">
            {latest?.subject || "(no subject)"}
          </h1>
          <BadgePill variant="neutral" size="xs">
            {messages.length} {messages.length === 1 ? "message" : "messages"}
          </BadgePill>
        </div>
        {snoozedUntil && onUnsnoozeThread && (
          <div className="reader-snooze-banner" data-testid="reader-snooze-banner">
            <IconClock size={13} />
            <span>{S.snoozeUntilLabel(formatParsedTime(snoozedUntil))}</span>
            <button
              type="button"
              className="link-button"
              data-testid="reader-unsnooze"
              onClick={onUnsnoozeThread}
            >
              {S.unsnoozeAction}
            </button>
          </div>
        )}

        {(summary !== null || summaryFailure) && (
          <div className="ai-summary-card">
            <div className="ai-summary-head">
              <IconSparkle size={14} />
              <span>AI Thread Summary</span>
              {summaryCached && <span className="ai-summary-tag">{S.aiSummaryCached}</span>}
              {summaryBusy ? (
                <button
                  type="button"
                  className="link-button"
                  data-testid="ai-summary-cancel"
                  onClick={cancelSummarize}
                >
                  {S.aiCancel}
                </button>
              ) : (
                summary && (
                  <button
                    type="button"
                    className="link-button"
                    data-testid="ai-summary-regenerate"
                    onClick={runSummarize}
                  >
                    {S.aiRegenerate}
                  </button>
                )
              )}
              <button
                type="button"
                className="ai-summary-close"
                aria-label="Close summary"
                onClick={() => {
                  cancelSummarize();
                  setSummaryFailure(null);
                }}
              >
                <IconDismiss size={13} />
              </button>
            </div>
            {summaryFailure ? (
              <AiFailureBanner
                failure={summaryFailure}
                testId="ai-summary-error"
                onOpenAiSettings={onOpenAiSettings}
                onEnableAi={() => {
                  void ipc
                    .aiSetEnabled(true)
                    .then(() => {
                      setSummaryFailure(null);
                      runSummarize();
                    })
                    .catch(() => {});
                }}
                onRetry={runSummarize}
              />
            ) : (
              <pre className="ai-summary ai-summary-body" data-testid="ai-summary">
                {summary || (summaryBusy ? S.aiSummaryWaiting : "")}
              </pre>
            )}
          </div>
        )}

        {messages.map((m) => (
          <MessageCard
            key={m.id}
            m={m}
            threadSubject={latest?.subject ?? ""}
          />
        ))}

        <div className="quick-reply-box">
          {aiEnabled && threadId && (
            <div className="quick-reply-chips">
              <span className="quick-reply-chips__label">
                <IconSparkle size={12} />
                <span>AI quick replies</span>
              </span>
              {quickChips.map((chip) => (
                <button
                  type="button"
                  key={chip}
                  className="quick-chip"
                  onClick={() => onDraftReply(threadId, chip)}
                >
                  <IconSparkle size={11} />
                  <span>{chip}</span>
                </button>
              ))}
            </div>
          )}
          <button
            type="button"
            className="quick-reply-trigger"
            onClick={triggerReply}
          >
            <IconReply size={14} />
            <span>Reply to {senderName(latest?.from[0] ?? null)}…</span>
            <Kbd size="xs" className="quick-reply-kbd">
              R
            </Kbd>
          </button>
        </div>
      </div>
    </div>
  );
});
