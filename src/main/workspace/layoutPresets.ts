import type { DockviewApi } from "dockview-react";
import type { WorkspacePane } from "./useWorkspace";

export interface PresetStep {
  paneIndex: number;
  referenceIndex?: number;
  direction?: "right" | "below";
}

/**
 * Pure placement descriptors for 1..5 panes:
 * - 2: side-by-side
 * - 3: 2 on top + 1 full-width below
 * - 4: 2x2 grid
 * - 5: 2 on top + 3 below
 */
export function presetStepsForCount(count: number): PresetStep[] {
  const n = Math.max(1, Math.min(5, count));
  if (n === 1) return [{ paneIndex: 0 }];
  if (n === 2) {
    return [
      { paneIndex: 0 },
      { paneIndex: 1, referenceIndex: 0, direction: "right" },
    ];
  }
  if (n === 3) {
    return [
      { paneIndex: 0 },
      { paneIndex: 2, referenceIndex: 0, direction: "below" },
      { paneIndex: 1, referenceIndex: 0, direction: "right" },
    ];
  }
  if (n === 4) {
    return [
      { paneIndex: 0 },
      { paneIndex: 2, referenceIndex: 0, direction: "below" },
      { paneIndex: 1, referenceIndex: 0, direction: "right" },
      { paneIndex: 3, referenceIndex: 2, direction: "right" },
    ];
  }
  return [
    { paneIndex: 0 },
    { paneIndex: 2, referenceIndex: 0, direction: "below" },
    { paneIndex: 1, referenceIndex: 0, direction: "right" },
    { paneIndex: 3, referenceIndex: 2, direction: "right" },
    { paneIndex: 4, referenceIndex: 3, direction: "right" },
  ];
}

export function applyPresetLayout(
  api: DockviewApi,
  panes: WorkspacePane[],
  activePaneId: string,
): void {
  if (panes.length === 0) return;
  const steps = presetStepsForCount(panes.length);
  api.clear();
  for (const step of steps) {
    const pane = panes[step.paneIndex];
    if (!pane) continue;
    const refPane =
      step.referenceIndex !== undefined ? panes[step.referenceIndex] : undefined;
    const panel = api.addPanel({
      id: pane.id,
      component: "mailbox",
      params: { paneId: pane.id },
      position:
        refPane && step.direction
          ? { referencePanel: refPane.id, direction: step.direction }
          : undefined,
    });
    panel.group.header.hidden = true;
  }
  const activePanel = api.getPanel(activePaneId) ?? api.getPanel(panes[0]!.id);
  activePanel?.api.setActive();
}
