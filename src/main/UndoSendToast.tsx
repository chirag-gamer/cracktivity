import { useEffect, useState } from "react";
import { Button } from "@fluentui/react-components";
import { S } from "../shared/strings";

export interface UndoSendToastProps {
  sendAfter: number;
  target: string;
  onCancel: () => void;
  onExpire: () => void;
}

/**
 * Floating Undo Send countdown toast (Phase B3): owns its own 1-second timer
 * so MainApp does not re-render on every tick.
 */
export function UndoSendToast({
  sendAfter,
  target,
  onCancel,
  onExpire,
}: UndoSendToastProps) {
  const [remainingSecs, setRemainingSecs] = useState<number>(() =>
    Math.max(0, Math.ceil((sendAfter - Date.now()) / 1000)),
  );

  useEffect(() => {
    const update = () => {
      const rem = Math.max(0, Math.ceil((sendAfter - Date.now()) / 1000));
      setRemainingSecs(rem);
      if (rem <= 0) {
        onExpire();
      }
    };
    update();
    const id = window.setInterval(update, 1000);
    return () => window.clearInterval(id);
  }, [sendAfter, onExpire]);

  return (
    <div className="undo-toast-dock" role="status" data-testid="undo-send-toast">
      <div className="ui-toast">
        <span className="ui-toast__text">
          {S.undoSendToast(target, remainingSecs)}
        </span>
        <div className="ui-toast__actions">
          <Button
            size="small"
            appearance="primary"
            data-testid="undo-send-btn"
            onClick={onCancel}
          >
            {S.undoSendCancel}
          </Button>
        </div>
      </div>
    </div>
  );
}
