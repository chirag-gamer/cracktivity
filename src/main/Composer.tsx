/**
 * Composer (FR-17/18 + Phase 9 Compose AI): new message or in-thread reply.
 * Draft autosaves locally, includes an always-visible AI compose/rewrite strip,
 * and sends via the Rust SMTP driver (or XOAUTH2 when connected via OAuth).
 */
import { useEffect, useRef, useState } from "react";
import { Input, Text, Textarea } from "@fluentui/react-components";
import {
  IconChevronDown,
  IconClock,
  IconCompose,
  IconDismiss,
  IconMaximize,
  IconReset,
  IconSend,
  IconSparkle,
} from "../shared/icons";
import { ipc } from "../shared/ipc";
import { S } from "../shared/strings";
import { fillTemplate } from "../shared/templateFill";
import { formatParsedTime, parsePlainTime, snoozePresets } from "../shared/timeParse";
import { IconButton, Kbd } from "../shared/ui";
import type {
  AccountSummary,
  Addr,
  AiFailure,
  AiStatus,
  QueuedSendInfo,
  TemplateRow,
} from "../shared/types";
import { AiFailureBanner } from "./AiFailureBanner";

export interface ComposerTarget {
  draftId?: number | null;
  accountId: number;
  scopedAccountId?: number | null;
  /** Prefilled reply context (FR-13 follow-up / FR-22 AI draft). */
  to: Addr[];
  cc?: Addr[];
  subject: string;
  inReplyTo?: string | null;
  threadId?: string | null;
  /** Scheduled send timestamp if editing an already-scheduled draft (D3). */
  sendAfter?: number | null;
  /** AI-generated starting text streams into the body (FR-22). */
  initialBody?: string;
  /** FR-22: steering instruction for the AI draft. */
  instruction?: string;
  /** True when popped out after initial AI draft completed or manual edits exist. */
  skipAutoStream?: boolean;
}

export interface ComposerProps {
  target: ComposerTarget;
  onClose: () => void;
  onSent: (queued?: QueuedSendInfo, draftSnapshot?: ComposerTarget) => void;
  standaloneWindow?: boolean;
  onManageAiUsage?: () => void;
}

const REWRITE_MODE_BY_CHIP: Record<string, string> = {
  Professional: "formal",
  Shorter: "shorter",
  Friendly: "friendly",
  "Fix grammar": "grammar",
};

export function Composer({
  target,
  onClose,
  onSent,
  standaloneWindow = false,
  onManageAiUsage,
}: ComposerProps) {
  const [to, setTo] = useState(target.to.map((a) => a.email).join(", "));
  const [cc, setCc] = useState(
    target.cc ? target.cc.map((a) => a.email).join(", ") : "",
  );
  const [subject, setSubject] = useState(target.subject);
  const [body, setBody] = useState(target.initialBody ?? "");
  const [status, setStatus] = useState<"editing" | "sending" | "failed">("editing");
  const [aiStreaming, setAiStreaming] = useState(false);
  const [aiPrompt, setAiPrompt] = useState(target.instruction ?? "");
  const [aiStatus, setAiStatus] = useState<AiStatus | null>(null);
  const [canUndoAi, setCanUndoAi] = useState(false);
  const [activeInstruction, setActiveInstruction] = useState<string | undefined>(
    target.instruction,
  );
  const [error, setError] = useState<string | null>(null);
  const [aiFailure, setAiFailure] = useState<AiFailure | null>(null);
  const mountedRef = useRef(true);
  const streamSeqRef = useRef(0);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      streamSeqRef.current += 1;
    };
  }, []);
  const onAiError = (f: AiFailure) => {
    if (!mountedRef.current) return;
    setAiFailure(f);
    setAiStreaming(false);
    // Generate/tone cleared the body before streaming; a failure must not
    // leave the user's draft empty.
    // Functional update: runs after the pending setBody("") of the request.
    const prior = undoBodyRef.current;
    if (prior) setBody((b) => (b === "" ? prior : b));
  };
  const draftId = useRef<number | null>(target.draftId ?? null);
  const undoBodyRef = useRef<string | null>(null);
  const bodyRef = useRef(body);
  bodyRef.current = body;
  const [accounts, setAccounts] = useState<AccountSummary[]>([]);
  const [fromAccountId, setFromAccountId] = useState<number>(target.accountId);
  const appliedSigRef = useRef<string | null>(null);
  const [templates, setTemplates] = useState<TemplateRow[]>([]);
  const [saveTplOpen, setSaveTplOpen] = useState(false);
  const [saveTplName, setSaveTplName] = useState("");
  const [sendLaterOpen, setSendLaterOpen] = useState(false);
  const [sendLaterInput, setSendLaterInput] = useState("");
  const [scheduledUntil, setScheduledUntil] = useState<number | null>(
    target.sendAfter && target.sendAfter > Date.now() ? target.sendAfter : null,
  );

  useEffect(() => {
    let live = true;
    ipc
      .listAccounts()
      .then((list) => {
        if (live && Array.isArray(list)) setAccounts(list);
      })
      .catch(() => {});
    const isReply = Boolean(target.inReplyTo || target.threadId);
    ipc
      .defaultFromAccount(
        isReply ? target.accountId : null,
        target.scopedAccountId ?? null,
      )
      .then((id) => {
        if (live && typeof id === "number" && !target.draftId) {
          setFromAccountId(id);
        }
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [
    target.accountId,
    target.draftId,
    target.inReplyTo,
    target.scopedAccountId,
    target.threadId,
  ]);

  // D1: apply or swap plain-text signature when From account loads or changes.
  useEffect(() => {
    const acc = accounts.find((a) => a.id === fromAccountId);
    const nextSig = (acc?.signature ?? "").trim();
    const prevSig = appliedSigRef.current;
    if (prevSig === nextSig) return;
    setBody((cur) => {
      let base = cur;
      if (prevSig) {
        const oldBlock = `\n\n-- \n${prevSig}`;
        if (base.endsWith(oldBlock)) {
          base = base.slice(0, -oldBlock.length);
        }
      }
      if (!nextSig) return base;
      if (target.draftId != null && prevSig === null) return base;
      const nextBlock = `\n\n-- \n${nextSig}`;
      return base.endsWith(nextBlock) ? base : `${base}${nextBlock}`;
    });
    appliedSigRef.current = nextSig;
  }, [accounts, fromAccountId, target.draftId]);

  // D2: load account templates for quick insertion.
  useEffect(() => {
    let live = true;
    ipc
      .listTemplates(fromAccountId)
      .then((rows) => {
        if (live && Array.isArray(rows)) setTemplates(rows);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [fromAccountId]);

  useEffect(() => {
    ipc
      .aiStatus()
      .then((s) => {
        if (s) setAiStatus(s);
      })
      .catch(() => {});
  }, []);

  const saveChainRef = useRef<Promise<void>>(Promise.resolve());
  const autosaveTimerRef = useRef<number | null>(null);
  const closingRef = useRef(false);
  const sendingRef = useRef(false);
  const sentRef = useRef(false);
  const saveSerial = (force = false): Promise<void> => {
    const next = saveChainRef.current.then(
      () => saveNow(force),
      () => saveNow(force),
    );
    saveChainRef.current = next;
    return next;
  };

  useEffect(() => {
    if (sendingRef.current || sentRef.current) return;
    if (!to.trim() && !subject.trim() && !body.trim()) return;
    const t = window.setTimeout(() => {
      autosaveTimerRef.current = null;
      if (sendingRef.current || sentRef.current) return;
      void saveSerial().catch(() => {});
    }, 800);
    autosaveTimerRef.current = t;
    return () => {
      window.clearTimeout(t);
      if (autosaveTimerRef.current === t) autosaveTimerRef.current = null;
    };
  }, [to, cc, subject, body, fromAccountId]);

  useEffect(() => {
    if (!target.threadId) return;
    if (target.skipAutoStream) return;
    if (target.initialBody && !target.instruction) return;
    let live = true;
    const seq = ++streamSeqRef.current;
    const alive = () => live && mountedRef.current && streamSeqRef.current === seq;
    setAiStreaming(true);
    ipc
      .aiStream(
        "ai_draft_reply",
        {
          threadId: target.threadId,
          instruction: target.instruction || target.subject || S.aiInstruction,
        },
        (t) => {
          if (alive()) setBody((b) => b + t);
        },
        (n) => {
          if (alive()) setError(n);
        },
        () => {
          if (alive()) setAiStreaming(false);
        },
        (f) => {
          if (alive()) onAiError(f);
        },
      )
      .catch((e) => {
        if (!alive()) return;
        setAiStreaming(false);
        setAiFailure((prev) => prev ?? { kind: "provider", message: String(e), action: "retry" });
      });
    return () => {
      live = false;
      if (mountedRef.current) setAiStreaming(false);
    };
  }, [
    target.threadId,
    target.initialBody,
    target.instruction,
    target.subject,
    target.skipAutoStream,
  ]);

  const parseAddrs = (raw: string): Addr[] =>
    raw
      .split(/[,;]/)
      .map((s) => s.trim())
      .filter(Boolean)
      .map((email) => ({ email }));

  const saveNow = async (force = false) => {
    if (!force && (sendingRef.current || sentRef.current)) return;
    const payload = {
      accountId: fromAccountId,
      to: parseAddrs(to),
      cc: parseAddrs(cc),
      subject,
      bodyText: bodyRef.current,
      inReplyTo: target.inReplyTo ?? null,
    };
    try {
      const id = await ipc.saveDraft({
        ...payload,
        draftId: draftId.current,
      });
      draftId.current = id;
    } catch (e) {
      if (draftId.current != null && /row not found/i.test(String(e))) {
        draftId.current = null;
        const freshId = await ipc.saveDraft({ ...payload, draftId: null });
        draftId.current = freshId;
        return;
      }
      throw e;
    }
  };

  const closeAndFlush = () => {
    if (closingRef.current) return;
    closingRef.current = true;
    streamSeqRef.current += 1;
    setAiStreaming(false);
    if (autosaveTimerRef.current != null) {
      window.clearTimeout(autosaveTimerRef.current);
      autosaveTimerRef.current = null;
    }
    if (sendingRef.current || sentRef.current) {
      onClose();
      return;
    }
    const hasContent =
      Boolean(to.trim() || cc.trim() || subject.trim() || bodyRef.current.trim()) ||
      draftId.current != null;
    if (!hasContent) {
      onClose();
      return;
    }
    const savePromise = saveSerial().catch(() => {});
    const fallbackTimeout = new Promise<void>((resolve) => {
      window.setTimeout(resolve, 250);
    });
    void Promise.race([savePromise, fallbackTimeout]).finally(() => {
      onClose();
    });
  };

  const closeRef = useRef(closeAndFlush);
  closeRef.current = closeAndFlush;

  useEffect(() => {
    const onWinKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      if (saveTplOpen) {
        setSaveTplOpen(false);
        return;
      }
      if (sendLaterOpen) {
        setSendLaterOpen(false);
        return;
      }
      closeRef.current();
    };
    window.addEventListener("keydown", onWinKey, true);
    return () => window.removeEventListener("keydown", onWinKey, true);
  }, [saveTplOpen, sendLaterOpen]);

  const send = async () => {
    if (sendingRef.current || sentRef.current || !to.trim()) return;
    sendingRef.current = true;
    setStatus("sending");
    setError(null);
    if (autosaveTimerRef.current != null) {
      window.clearTimeout(autosaveTimerRef.current);
      autosaveTimerRef.current = null;
    }
    try {
      await saveSerial(true);
      if (draftId.current == null) throw new Error("draft vanished");
      const queued = await ipc.queueSend(draftId.current);
      if (queued) {
        sentRef.current = true;
        sendingRef.current = false;
        onSent(queued, {
          draftId: draftId.current,
          accountId: fromAccountId,
          to: parseAddrs(to),
          cc: parseAddrs(cc),
          subject,
          inReplyTo: target.inReplyTo ?? null,
          threadId: target.threadId ?? null,
          initialBody: bodyRef.current,
          skipAutoStream: true,
        });
      } else {
        await ipc.sendDraft(draftId.current);
        sentRef.current = true;
        sendingRef.current = false;
        onSent();
      }
      onClose();
    } catch (e) {
      sendingRef.current = false;
      setStatus("failed");
      setError(String(e));
    }
  };

  const scheduleSendAt = async (sendAtMs: number) => {
    if (sendingRef.current || sentRef.current || !to.trim()) return;
    sendingRef.current = true;
    setStatus("sending");
    setError(null);
    if (autosaveTimerRef.current != null) {
      window.clearTimeout(autosaveTimerRef.current);
      autosaveTimerRef.current = null;
    }
    try {
      await saveSerial(true);
      if (draftId.current == null) throw new Error("draft vanished");
      const queued = await ipc.scheduleSend(draftId.current, sendAtMs);
      setScheduledUntil(sendAtMs);
      setSendLaterOpen(false);
      sentRef.current = true;
      sendingRef.current = false;
      onSent(queued, {
        draftId: draftId.current,
        accountId: fromAccountId,
        to: parseAddrs(to),
        cc: parseAddrs(cc),
        subject,
        inReplyTo: target.inReplyTo ?? null,
        threadId: target.threadId ?? null,
        sendAfter: sendAtMs,
        initialBody: bodyRef.current,
        skipAutoStream: true,
      });
      onClose();
    } catch (e) {
      sendingRef.current = false;
      setStatus("failed");
      setError(String(e));
    }
  };

  const applySelectedTemplate = (tpl: TemplateRow) => {
    const activeAcc = accounts.find((a) => a.id === fromAccountId);
    const firstTo = parseAddrs(to)[0];
    const targetMatch = firstTo
      ? target.to.find((a) => a.email.toLowerCase() === firstTo.email.toLowerCase())
      : target.to[0];
    const filled = fillTemplate(tpl, {
      recipientName: targetMatch?.name ?? firstTo?.name ?? firstTo?.email?.split("@")[0] ?? "",
      myName: activeAcc?.display_name ?? activeAcc?.email ?? "",
      subject,
    });
    if (filled.subject.trim() && !subject.trim()) {
      setSubject(filled.subject);
    }
    const sig = appliedSigRef.current ? `\n\n-- \n${appliedSigRef.current}` : "";
    setBody(sig ? `${filled.body}${sig}` : filled.body);
  };

  const handleSaveTemplate = async () => {
    const cleanName = saveTplName.trim();
    if (!cleanName) return;
    await ipc.upsertTemplate({
      accountId: fromAccountId,
      name: cleanName,
      subject,
      bodyText: body,
    });
    const list = await ipc.listTemplates(fromAccountId).catch(() => []);
    setTemplates(Array.isArray(list) ? list : []);
    setSaveTplName("");
    setSaveTplOpen(false);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") closeAndFlush();
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      if (!sendingRef.current && !sentRef.current && to.trim()) {
        void send();
      }
    }
  };

  const generateWithAi = () => {
    if (aiStreaming) return;
    const prevBody = bodyRef.current;
    undoBodyRef.current = prevBody;
    setCanUndoAi(true);
    const instruction =
      aiPrompt.trim() ||
      (target.threadId
        ? target.subject || S.aiInstruction
        : "Write a clear, helpful email matching this subject and recipient.");
    setActiveInstruction(instruction);
    setError(null);
    setAiFailure(null);
    setBody("");
    setAiStreaming(true);
    const seq = ++streamSeqRef.current;
    const alive = () => mountedRef.current && streamSeqRef.current === seq;

    const req = target.threadId
      ? ipc.aiStream(
          "ai_draft_reply",
          {
            threadId: target.threadId,
            instruction,
          },
          (t) => {
            if (alive()) setBody((b) => b + t);
          },
          (n) => {
            if (alive()) setError(n);
          },
          () => {
            if (alive()) setAiStreaming(false);
          },
          (f) => {
            if (alive()) onAiError(f);
          },
        )
      : ipc.aiStream(
          "ai_compose_draft",
          {
            accountId: fromAccountId,
            instruction,
            subject,
            recipient: to,
            currentBody: prevBody,
          },
          (t) => {
            if (alive()) setBody((b) => b + t);
          },
          (n) => {
            if (alive()) setError(n);
          },
          () => {
            if (alive()) setAiStreaming(false);
          },
          (f) => {
            if (alive()) onAiError(f);
          },
        );

    req.catch((e) => {
      if (!alive()) return;
      setAiStreaming(false);
      setAiFailure((prev) => prev ?? { kind: "provider", message: String(e), action: "retry" });
    });
  };

  const applyTone = (tone: string) => {
    // A rewrite/tone action re-streams the draft; block concurrent streams so
    // deltas never interleave into the textarea.
    if (aiStreaming) return;
    const prevBody = bodyRef.current;
    undoBodyRef.current = prevBody;
    setCanUndoAi(true);
    setError(null);
    setAiFailure(null);
    setBody("");
    setAiStreaming(true);
    const seq = ++streamSeqRef.current;
    const alive = () => mountedRef.current && streamSeqRef.current === seq;

    const mode = REWRITE_MODE_BY_CHIP[tone] ?? tone.toLowerCase();
    const nextInstruction = target.threadId
      ? `Make the reply ${tone.toLowerCase()}`
      : `Write in a ${tone.toLowerCase()} tone`;
    setActiveInstruction(nextInstruction);

    const req =
      prevBody.trim().length > 0
        ? ipc.aiStream(
            "ai_rewrite_text",
            {
              accountId: fromAccountId,
              text: prevBody,
              mode,
            },
            (t) => {
              if (alive()) setBody((b) => b + t);
            },
            (n) => {
              if (alive()) setError(n);
            },
            () => {
              if (alive()) setAiStreaming(false);
            },
            (f) => {
              if (alive()) onAiError(f);
            },
          )
        : target.threadId
          ? ipc.aiStream(
              "ai_draft_reply",
              {
                threadId: target.threadId,
                instruction: nextInstruction,
              },
              (t) => {
                if (alive()) setBody((b) => b + t);
              },
              (n) => {
                if (alive()) setError(n);
              },
              () => {
                if (alive()) setAiStreaming(false);
              },
              (f) => {
                if (alive()) onAiError(f);
              },
            )
          : ipc.aiStream(
              "ai_compose_draft",
              {
                accountId: fromAccountId,
                instruction: aiPrompt.trim()
                  ? `${aiPrompt.trim()} (${nextInstruction})`
                  : nextInstruction,
                subject,
                recipient: to,
                currentBody: "",
              },
              (t) => {
                if (alive()) setBody((b) => b + t);
              },
              (n) => {
                if (alive()) setError(n);
              },
              () => {
                if (alive()) setAiStreaming(false);
              },
              (f) => {
                if (alive()) onAiError(f);
              },
            );

    req.catch((e) => {
      if (!alive()) return;
      setAiStreaming(false);
      setAiFailure((prev) => prev ?? { kind: "provider", message: String(e), action: "retry" });
    });
  };

  const undoAi = () => {
    if (aiStreaming || undoBodyRef.current === null) return;
    setBody(undoBodyRef.current);
    undoBodyRef.current = null;
    setCanUndoAi(false);
  };

  const handlePopOut = async () => {
    if (aiStreaming) return;
    const hasBody = bodyRef.current.length > 0;
    const payload: ComposerTarget = {
      accountId: fromAccountId,
      to: parseAddrs(to),
      cc: parseAddrs(cc),
      subject,
      inReplyTo: target.inReplyTo ?? null,
      threadId: target.threadId ?? null,
      initialBody: bodyRef.current,
      instruction: activeInstruction,
      skipAutoStream: hasBody,
    };
    try {
      await ipc.openComposerWindow(JSON.stringify(payload));
      onClose();
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <div
      className={`composer${standaloneWindow ? " composer--standalone" : ""}`}
      data-testid="composer"
      onKeyDown={onKeyDown}
    >
      <div className="composer-head">
        <div className="composer-head__title">
          <span className="composer-head__icon">
            <IconCompose size={14} />
          </span>
          <span>
            {target.inReplyTo || target.threadId ? S.replyTitle : S.composeTitle}
          </span>
          <span className="composer-autosave-pill">Autosaved locally</span>
        </div>
        <div className="composer-head__actions">
          {!standaloneWindow && (
            <IconButton
              label="Pop out into separate window"
              size="xs"
              disabled={aiStreaming || status === "sending"}
              data-testid="composer-popout"
              onClick={() => void handlePopOut()}
            >
              <IconMaximize size={13} />
            </IconButton>
          )}
          <IconButton
            label="Close composer"
            size="xs"
            data-testid="composer-close"
            onClick={closeAndFlush}
          >
            <IconDismiss size={14} />
          </IconButton>
        </div>
      </div>

      <div className="composer-fields">
        {accounts.length > 0 && (
          <label className="field">
            <span>{S.fromLabel}</span>
            <select
              className="composer-from-select"
              data-testid="composer-from"
              value={fromAccountId}
              disabled={status === "sending"}
              onChange={(e) => {
                const next = Number(e.target.value);
                setFromAccountId(next);
                if (draftId.current != null) {
                  void ipc.setDraftAccount(draftId.current, next).catch(() => {});
                }
              }}
            >
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.display_name ? `${a.display_name} <${a.email}>` : a.email}
                </option>
              ))}
            </select>
          </label>
        )}
        <label className="field">
          <span>{S.to}</span>
          <Input
            value={to}
            placeholder="recipient@example.com"
            onChange={(_, d) => setTo(d.value)}
            data-testid="composer-to"
            autoFocus
          />
        </label>

        <label className="field">
          <span>{S.cc}</span>
          <Input
            value={cc}
            placeholder="cc@example.com (optional)"
            onChange={(_, d) => setCc(d.value)}
            data-testid="composer-cc"
          />
        </label>

        <label className="field">
          <span>{S.subject}</span>
          <Input
            value={subject}
            placeholder="Subject"
            onChange={(_, d) => setSubject(d.value)}
            data-testid="composer-subject"
          />
        </label>
      </div>

      <div className="composer-ai-strip" data-testid="composer-ai-strip">
        <div className="composer-ai-head">
          <span className="composer-ai-title">
            <IconSparkle size={12} />
            <span>{S.aiComposeTitle}</span>
          </span>
          <div style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
            {aiStatus?.engine === "chatgpt" && (
              <button
                type="button"
                className="composer-ai-plan-link"
                onClick={() => onManageAiUsage?.()}
              >
                {S.aiChatgptPlanActive} · {S.aiManageUsage}
              </button>
            )}
            {canUndoAi && (
              <button
                type="button"
                className="quick-chip"
                disabled={aiStreaming}
                data-testid="composer-ai-undo"
                onClick={undoAi}
              >
                <IconReset size={11} />
                <span>{S.aiUndo}</span>
              </button>
            )}
          </div>
        </div>

        <div className="composer-ai-row">
          <input
            type="text"
            data-testid="composer-ai-prompt"
            aria-label={S.aiComposeTitle}
            placeholder={S.aiComposePlaceholder}
            value={aiPrompt}
            disabled={aiStreaming}
            onChange={(e) => setAiPrompt(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                generateWithAi();
              }
            }}
          />
          <button
            type="button"
            className="primary-button"
            data-testid="composer-ai-generate"
            disabled={aiStreaming}
            onClick={generateWithAi}
          >
            <IconSparkle size={12} />
            <span>{aiStreaming ? S.aiGenerating : S.aiComposeGenerate}</span>
          </button>
        </div>

        {aiFailure && (
          <AiFailureBanner
            failure={aiFailure}
            testId="composer-ai-error"
            onOpenAiSettings={onManageAiUsage}
            onEnableAi={() => {
              void ipc
                .aiSetEnabled(true)
                .then(() =>
                  ipc
                    .aiStatus()
                    .then((s) => {
                      if (s) setAiStatus(s);
                    })
                    .catch(() => {}),
                )
                .then(() => {
                  setAiFailure(null);
                  generateWithAi();
                })
                .catch((e) => setError(String(e)));
            }}
            onRetry={() => {
              setAiFailure(null);
              generateWithAi();
            }}
          />
        )}

        <div className="composer-ai-chips">
          {(["Professional", "Shorter", "Friendly", "Fix grammar"] as const).map(
            (tone) => (
              <button
                key={tone}
                type="button"
                className="quick-chip"
                disabled={aiStreaming}
                onClick={() => applyTone(tone)}
              >
                <span>{tone}</span>
              </button>
            ),
          )}
        </div>
      </div>

      <Textarea
        value={body}
        onChange={(_, d) => setBody(d.value)}
        rows={10}
        placeholder="Write your message… (Ctrl+Enter to send)"
        data-testid="composer-body"
        aria-label={S.composeTitle}
        className="composer-textarea"
      />

      <div className="composer-actions">
        <div className="composer-actions__left">
          <div className="composer-send-group">
            <button
              type="button"
              className="primary-button composer-send-btn"
              data-testid="composer-send"
              disabled={status === "sending" || !to.trim()}
              onClick={() => void send()}
            >
              <IconSend size={14} />
              <span>{status === "sending" ? S.sending : S.send}</span>
              <Kbd size="xs">Ctrl+Enter</Kbd>
            </button>
            <button
              type="button"
              className="primary-button composer-send-later-btn"
              data-testid="composer-send-later-toggle"
              aria-label={S.sendLater}
              title={S.sendLater}
              disabled={status === "sending" || !to.trim()}
              onClick={() => setSendLaterOpen((v) => !v)}
            >
              <IconChevronDown size={13} />
            </button>
          </div>
          {scheduledUntil && (
            <span className="composer-scheduled-pill" data-testid="composer-scheduled-pill">
              <IconClock size={12} />
              <span>{S.scheduledBadge} · {formatParsedTime(scheduledUntil)}</span>
              <button
                type="button"
                className="link-button"
                data-testid="composer-unschedule"
                onClick={() => {
                  if (draftId.current != null) {
                    void ipc.cancelSend(draftId.current).then(() => setScheduledUntil(null));
                  }
                }}
              >
                {S.unscheduleSend}
              </button>
            </span>
          )}
          {templates.length > 0 && (
            <select
              className="composer-template-select"
              data-testid="composer-template-select"
              aria-label={S.insertTemplate}
              value=""
              onChange={(e) => {
                const tid = Number(e.target.value);
                const tpl = templates.find((x) => x.id === tid);
                if (tpl) applySelectedTemplate(tpl);
              }}
            >
              <option value="">{S.insertTemplate}…</option>
              {templates.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name}
                </option>
              ))}
            </select>
          )}
          <button
            type="button"
            className="link-button"
            data-testid="composer-save-template-btn"
            onClick={() => setSaveTplOpen((v) => !v)}
          >
            {S.saveTemplate}
          </button>
          <button
            type="button"
            className="link-button"
            data-testid="composer-cancel"
            onClick={closeAndFlush}
          >
            {S.cancel}
          </button>
        </div>

        {saveTplOpen && (
          <div className="composer-popover-row" data-testid="composer-save-template-row">
            <input
              type="text"
              placeholder="Template name"
              value={saveTplName}
              data-testid="composer-template-name-input"
              onChange={(e) => setSaveTplName(e.target.value)}
            />
            <button
              type="button"
              className="primary-button"
              data-testid="composer-template-save-confirm"
              disabled={!saveTplName.trim()}
              onClick={() => void handleSaveTemplate()}
            >
              Save
            </button>
          </div>
        )}

        {sendLaterOpen && (
          <div className="send-later-popover" data-testid="send-later-popover">
            <div className="send-later-presets">
              {snoozePresets(Date.now())
                .filter((p) => p.parsed.epochMs != null)
                .map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    className="snooze-preset-btn"
                    data-testid={`send-later-${p.id}`}
                    onClick={() => void scheduleSendAt(p.parsed.epochMs!)}
                  >
                    <span>{p.label}</span>
                    <span className="snooze-preset-time">{formatParsedTime(p.parsed.epochMs!)}</span>
                  </button>
                ))}
            </div>
            <form
              className="snooze-custom-form"
              onSubmit={(e) => {
                e.preventDefault();
                const parsed = parsePlainTime(sendLaterInput, Date.now());
                if (parsed?.epochMs != null) void scheduleSendAt(parsed.epochMs);
              }}
            >
              <input
                type="text"
                className="snooze-custom-input"
                placeholder='Type time: "tomorrow 9am", "in 2h"'
                data-testid="send-later-input"
                value={sendLaterInput}
                onChange={(e) => setSendLaterInput(e.target.value)}
              />
              {(() => {
                const parsed = parsePlainTime(sendLaterInput, Date.now());
                return parsed?.epochMs != null ? (
                  <button
                    type="submit"
                    className="primary-button snooze-custom-apply"
                    data-testid="send-later-submit"
                  >
                    {S.sendLater} · {parsed.label}
                  </button>
                ) : null;
              })()}
            </form>
          </div>
        )}

        {error && (
          <Text size={200} className="error-hint" data-testid="composer-error">
            {S.sendFailed}: {error}
          </Text>
        )}
      </div>
    </div>
  );
}
