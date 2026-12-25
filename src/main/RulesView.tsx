import { useCallback, useEffect, useState } from "react";
import { Switch, Text } from "@fluentui/react-components";
import { ipc } from "../shared/ipc";
import { S } from "../shared/strings";
import type {
  RuleAction,
  RuleCondition,
  RuleMatch,
  RulePreviewHit,
  RuleRow,
} from "../shared/types";

export interface RulesViewProps {
  accountId?: number | null;
}

const DEFAULT_COND: RuleCondition = {
  field: "from",
  op: "contains",
  value: "",
};

/**
 * Local arrival rules manager (Phase D4, FR-43):
 * Create/toggle/delete rules and test conditions against cached inbox threads.
 */
export function RulesView({ accountId = null }: RulesViewProps) {
  const [rules, setRules] = useState<RuleRow[]>([]);
  const [name, setName] = useState("");
  const [all, setAll] = useState(true);
  const [cond, setCond] = useState<RuleCondition>(DEFAULT_COND);
  const [action, setAction] = useState<RuleAction>({ mark_read: true });
  const [previewHits, setPreviewHits] = useState<RulePreviewHit[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    void ipc
      .listRules(accountId)
      .then((rows) => setRules(Array.isArray(rows) ? rows : []))
      .catch((e) => setError(String(e)));
  }, [accountId]);

  useEffect(() => {
    load();
  }, [load]);

  const currentMatch: RuleMatch = {
    all,
    conditions: [{ ...cond }],
  };

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!cond.value.trim()) return;
    setError(null);
    try {
      await ipc.upsertRule({
        accountId,
        name: name.trim() || `${cond.field} ${cond.op} ${cond.value.trim()}`,
        enabled: true,
        matchJson: JSON.stringify(currentMatch),
        actionJson: JSON.stringify(action),
        position: rules.length,
      });
      setName("");
      setCond(DEFAULT_COND);
      setPreviewHits(null);
      load();
    } catch (err) {
      setError(String(err));
    }
  };

  const handleTest = async () => {
    if (!cond.value.trim()) return;
    setError(null);
    try {
      const hits = await ipc.testRuleAgainstInbox(
        JSON.stringify(currentMatch),
        accountId,
      );
      setPreviewHits(Array.isArray(hits) ? hits : []);
    } catch (err) {
      setError(String(err));
    }
  };

  const toggleRule = async (r: RuleRow, enabled: boolean) => {
    await ipc.upsertRule({
      id: r.id,
      accountId: r.account_id,
      name: r.name,
      enabled,
      matchJson: r.match_json,
      actionJson: r.action_json,
      position: r.position,
    });
    load();
  };

  return (
    <div className="rules-view" data-testid="rules-view">
      <form className="rules-form" onSubmit={(e) => void handleCreate(e)}>
        <div className="rules-form-row">
          <input
            type="text"
            placeholder="Rule name (optional)"
            value={name}
            data-testid="rule-name-input"
            onChange={(e) => setName(e.target.value)}
          />
          <select
            value={all ? "all" : "any"}
            aria-label="Match logic"
            onChange={(e) => setAll(e.target.value === "all")}
          >
            <option value="all">Match all</option>
            <option value="any">Match any</option>
          </select>
        </div>

        <div className="rules-form-row">
          <select
            value={cond.field}
            aria-label="Condition field"
            data-testid="rule-field-select"
            onChange={(e) => setCond({ ...cond, field: e.target.value })}
          >
            <option value="from">From</option>
            <option value="to">To</option>
            <option value="subject">Subject</option>
            <option value="header">Header</option>
          </select>
          <select
            value={cond.op}
            aria-label="Condition operator"
            data-testid="rule-op-select"
            onChange={(e) => setCond({ ...cond, op: e.target.value })}
          >
            <option value="contains">contains</option>
            <option value="equals">equals</option>
          </select>
          <input
            type="text"
            placeholder="Match text…"
            value={cond.value}
            data-testid="rule-value-input"
            onChange={(e) => setCond({ ...cond, value: e.target.value })}
          />
        </div>

        <div className="rules-actions-checks">
          <label>
            <input
              type="checkbox"
              checked={Boolean(action.mark_read)}
              onChange={(e) =>
                setAction({ ...action, mark_read: e.target.checked })
              }
            />
            <span>Mark read</span>
          </label>
          <label>
            <input
              type="checkbox"
              checked={Boolean(action.star)}
              onChange={(e) => setAction({ ...action, star: e.target.checked })}
            />
            <span>Star</span>
          </label>
          <label>
            <input
              type="checkbox"
              checked={Boolean(action.archive)}
              onChange={(e) =>
                setAction({
                  ...action,
                  archive: e.target.checked,
                  trash: e.target.checked ? false : action.trash,
                })
              }
            />
            <span>Archive</span>
          </label>
          <label>
            <input
              type="checkbox"
              checked={Boolean(action.trash)}
              onChange={(e) =>
                setAction({
                  ...action,
                  trash: e.target.checked,
                  archive: e.target.checked ? false : action.archive,
                })
              }
            />
            <span>Move to Trash</span>
          </label>
        </div>

        <div className="rules-form-buttons">
          <button
            type="button"
            className="link-button"
            data-testid="rule-test-btn"
            disabled={!cond.value.trim()}
            onClick={() => void handleTest()}
          >
            Test against inbox
          </button>
          <button
            type="submit"
            className="primary-button"
            data-testid="rule-create-btn"
            disabled={!cond.value.trim()}
          >
            Add rule
          </button>
        </div>
      </form>

      {error && (
        <Text size={200} className="error-text">
          {error}
        </Text>
      )}

      {previewHits !== null && (
        <div className="rules-preview" data-testid="rule-preview-results">
          <Text size={200}>
            Matched {previewHits.length} inbox message
            {previewHits.length === 1 ? "" : "s"}
          </Text>
          {previewHits.slice(0, 5).map((h) => (
            <div key={h.message_id} className="rules-preview-hit">
              {h.subject || "(no subject)"}
            </div>
          ))}
        </div>
      )}

      <div className="rules-list">
        {rules.length === 0 ? (
          <Text size={200} className="muted-text">
            No {S.rulesTitle.toLowerCase()} yet.
          </Text>
        ) : (
          rules.map((r) => (
            <div key={r.id} className="rules-list-row" data-testid={`rule-row-${r.id}`}>
              <div className="rules-list-info">
                <strong>{r.name}</strong>
              </div>
              <div className="rules-list-controls">
                <Switch
                  checked={r.enabled}
                  aria-label={`Toggle rule ${r.name}`}
                  onChange={(_, d) => void toggleRule(r, d.checked)}
                />
                <button
                  type="button"
                  className="link-button"
                  data-testid={`rule-delete-${r.id}`}
                  onClick={() => void ipc.deleteRule(r.id).then(load)}
                >
                  Delete
                </button>
              </div>
            </div>
          ))
        )}
      </div>
    </div>
  );
}
