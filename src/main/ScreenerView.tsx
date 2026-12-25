import { useCallback, useEffect, useState } from "react";
import { Text } from "@fluentui/react-components";
import { ipc } from "../shared/ipc";
import { S } from "../shared/strings";
import type { SenderPolicyRow } from "../shared/types";

export interface ScreenerViewProps {
  accountId?: number | null;
}

/**
 * First-time sender Screener & Blocked senders list (Phase D5, FR-44).
 */
export function ScreenerView({ accountId = null }: ScreenerViewProps) {
  const [screener, setScreener] = useState<SenderPolicyRow[]>([]);
  const [blocked, setBlocked] = useState<SenderPolicyRow[]>([]);
  const [manualEmail, setManualEmail] = useState("");

  const load = useCallback(() => {
    void Promise.all([
      ipc.listScreenerSenders(accountId).catch(() => []),
      ipc.listBlockedSenders(accountId).catch(() => []),
    ]).then(([s, b]) => {
      setScreener(Array.isArray(s) ? s : []);
      setBlocked(Array.isArray(b) ? b : []);
    });
  }, [accountId]);

  useEffect(() => {
    load();
  }, [load]);

  const blockAddr = async (e: React.FormEvent) => {
    e.preventDefault();
    const addr = manualEmail.trim();
    const acc = accountId ?? screener[0]?.account_id ?? blocked[0]?.account_id ?? 1;
    if (!addr) return;
    await ipc.blockSender(acc, addr);
    setManualEmail("");
    load();
  };

  return (
    <div className="screener-view" data-testid="screener-view">
      <div className="screener-section">
        <h4 className="screener-heading">{S.screenerTitle}</h4>
        {screener.length === 0 ? (
          <Text size={200} className="muted-text">
            No unscreened first-time senders.
          </Text>
        ) : (
          screener.map((row) => (
            <div
              key={`${row.account_id}-${row.sender_email}`}
              className="screener-row"
              data-testid={`screener-row-${row.sender_email}`}
            >
              <span>{row.sender_email}</span>
              <div className="screener-row-actions">
                <button
                  type="button"
                  className="link-button"
                  onClick={() =>
                    void ipc.screenSender(row.account_id, row.sender_email, 1).then(load)
                  }
                >
                  {S.approveSender}
                </button>
                <button
                  type="button"
                  className="link-button danger-link"
                  onClick={() =>
                    void ipc.screenSender(row.account_id, row.sender_email, -1).then(load)
                  }
                >
                  {S.screenOutSender}
                </button>
              </div>
            </div>
          ))
        )}
      </div>

      <div className="screener-section">
        <h4 className="screener-heading">{S.blockedSendersTitle}</h4>
        <form className="rules-form-row" onSubmit={(e) => void blockAddr(e)}>
          <input
            type="email"
            placeholder="sender@example.com"
            value={manualEmail}
            data-testid="block-sender-input"
            onChange={(e) => setManualEmail(e.target.value)}
          />
          <button
            type="submit"
            className="primary-button"
            data-testid="block-sender-submit"
            disabled={!manualEmail.trim()}
          >
            {S.blockSender}
          </button>
        </form>
        {blocked.length === 0 ? (
          <Text size={200} className="muted-text">
            No blocked senders.
          </Text>
        ) : (
          blocked.map((row) => (
            <div
              key={`${row.account_id}-${row.sender_email}`}
              className="screener-row"
              data-testid={`blocked-row-${row.sender_email}`}
            >
              <span>{row.sender_email}</span>
              <button
                type="button"
                className="link-button"
                data-testid={`unblock-${row.sender_email}`}
                onClick={() =>
                  void ipc.unblockSender(row.account_id, row.sender_email).then(load)
                }
              >
                {S.unblockSender}
              </button>
            </div>
          ))
        )}
      </div>
    </div>
  );
}
