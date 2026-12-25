import { useCallback, useReducer } from "react";
import type { ImportanceFilter, ViewScope } from "../../shared/types";

export const MAX_WORKSPACE_PANES = 5;

export interface WorkspacePane {
  id: string;
  scope: ViewScope;
  filter: ImportanceFilter;
  selectedThrid: string | null;
}

export interface WorkspaceState {
  panes: WorkspacePane[];
  order: string[];
  activePaneId: string;
}

export type WorkspaceAction =
  | {
      type: "open";
      pane?: Partial<Omit<WorkspacePane, "id">> & { id?: string };
    }
  | {
      type: "replace";
      paneId: string;
      next: { scope: ViewScope; filter?: ImportanceFilter; selectedThrid?: string | null };
    }
  | { type: "close"; paneId: string }
  | { type: "focus"; paneId: string }
  | { type: "focusNext"; delta: 1 | -1 }
  | { type: "focusSlot"; index: number }
  | { type: "setScope"; paneId: string; scope: ViewScope }
  | { type: "setFilter"; paneId: string; filter: ImportanceFilter }
  | { type: "select"; paneId: string; thrid: string | null }
  | { type: "exitSplit"; keepPaneId?: string }
  | { type: "reorder"; order: string[] }
  | { type: "hydrate"; panes: WorkspacePane[]; activePaneId?: string };

let nextPaneSeq = 1;
export function newPaneId(): string {
  nextPaneSeq += 1;
  return `pane-${nextPaneSeq}`;
}

export function isMailScope(scope: ViewScope): boolean {
  return (
    scope.kind === "unified" ||
    scope.kind === "account" ||
    scope.kind === "custom_folder"
  );
}

export const DEFAULT_PANE: WorkspacePane = {
  id: "pane-1",
  scope: { kind: "unified", folder: "inbox" },
  filter: "all",
  selectedThrid: null,
};

export function initialWorkspaceState(): WorkspaceState {
  return {
    panes: [{ ...DEFAULT_PANE }],
    order: [DEFAULT_PANE.id],
    activePaneId: DEFAULT_PANE.id,
  };
}

export function workspaceReducer(
  state: WorkspaceState,
  action: WorkspaceAction,
): WorkspaceState {
  switch (action.type) {
    case "open": {
      if (state.panes.length >= MAX_WORKSPACE_PANES) return state;
      let id = action.pane?.id ?? newPaneId();
      while (state.panes.some((p) => p.id === id)) {
        id = newPaneId();
      }
      const nextScope = action.pane?.scope ?? { kind: "unified", folder: "inbox" };
      const pane: WorkspacePane = {
        id,
        scope: isMailScope(nextScope) ? nextScope : { kind: "unified", folder: "inbox" },
        filter: action.pane?.filter ?? "all",
        selectedThrid: action.pane?.selectedThrid ?? null,
      };
      return {
        panes: [...state.panes, pane],
        order: [...state.order, id],
        activePaneId: id,
      };
    }
    case "replace": {
      const idx = state.panes.findIndex((p) => p.id === action.paneId);
      if (idx === -1) return state;
      const panes = state.panes.map((p) =>
        p.id === action.paneId
          ? {
              ...p,
              scope: isMailScope(action.next.scope) ? action.next.scope : p.scope,
              filter: action.next.filter ?? p.filter,
              selectedThrid:
                action.next.selectedThrid !== undefined
                  ? action.next.selectedThrid
                  : null,
            }
          : p,
      );
      return { ...state, panes, activePaneId: action.paneId };
    }
    case "close": {
      if (state.panes.length <= 1) return state;
      const panes = state.panes.filter((p) => p.id !== action.paneId);
      const order = state.order.filter((id) => id !== action.paneId);
      const activePaneId =
        state.activePaneId === action.paneId
          ? (order[0] ?? panes[0]!.id)
          : state.activePaneId;
      return { panes, order, activePaneId };
    }
    case "focus": {
      if (!state.panes.some((p) => p.id === action.paneId)) return state;
      if (state.activePaneId === action.paneId) return state;
      return { ...state, activePaneId: action.paneId };
    }
    case "focusNext": {
      if (state.order.length <= 1) return state;
      const cur = Math.max(0, state.order.indexOf(state.activePaneId));
      const next = (cur + action.delta + state.order.length) % state.order.length;
      return { ...state, activePaneId: state.order[next]! };
    }
    case "focusSlot": {
      const id = state.order[action.index];
      if (!id) return state;
      return { ...state, activePaneId: id };
    }
    case "setScope": {
      const panes = state.panes.map((p) =>
        p.id === action.paneId
          ? { ...p, scope: action.scope, selectedThrid: null }
          : p,
      );
      return { ...state, panes };
    }
    case "setFilter": {
      const panes = state.panes.map((p) =>
        p.id === action.paneId ? { ...p, filter: action.filter } : p,
      );
      return { ...state, panes };
    }
    case "select": {
      const panes = state.panes.map((p) =>
        p.id === action.paneId ? { ...p, selectedThrid: action.thrid } : p,
      );
      return { ...state, panes };
    }
    case "exitSplit": {
      const keepId = action.keepPaneId ?? state.activePaneId;
      const kept =
        state.panes.find((p) => p.id === keepId) ?? state.panes[0] ?? DEFAULT_PANE;
      return {
        panes: [kept],
        order: [kept.id],
        activePaneId: kept.id,
      };
    }
    case "reorder": {
      const valid = action.order.filter((id) => state.panes.some((p) => p.id === id));
      for (const p of state.panes) {
        if (!valid.includes(p.id)) valid.push(p.id);
      }
      return { ...state, order: valid };
    }
    case "hydrate": {
      const clean = action.panes
        .filter((p) => p && typeof p.id === "string" && p.scope && isMailScope(p.scope))
        .slice(0, MAX_WORKSPACE_PANES);
      if (clean.length === 0) return initialWorkspaceState();
      const order = clean.map((p) => p.id);
      const activePaneId =
        action.activePaneId && order.includes(action.activePaneId)
          ? action.activePaneId
          : order[0]!;
      return { panes: clean, order, activePaneId };
    }
  }
}

export function useWorkspace(initial?: WorkspaceState) {
  const [state, dispatch] = useReducer(
    workspaceReducer,
    initial ?? initialWorkspaceState(),
  );

  const activePane =
    state.panes.find((p) => p.id === state.activePaneId) ?? state.panes[0]!;

  const openPane = useCallback(
    (pane?: Partial<Omit<WorkspacePane, "id">> & { id?: string }) =>
      dispatch({ type: "open", pane }),
    [],
  );
  const replacePane = useCallback(
    (
      paneId: string,
      next: { scope: ViewScope; filter?: ImportanceFilter; selectedThrid?: string | null },
    ) => dispatch({ type: "replace", paneId, next }),
    [],
  );
  const closePane = useCallback(
    (paneId: string) => dispatch({ type: "close", paneId }),
    [],
  );
  const focusPane = useCallback(
    (paneId: string) => dispatch({ type: "focus", paneId }),
    [],
  );
  const focusNext = useCallback(
    (delta: 1 | -1) => dispatch({ type: "focusNext", delta }),
    [],
  );
  const focusSlot = useCallback(
    (index: number) => dispatch({ type: "focusSlot", index }),
    [],
  );
  const setPaneScope = useCallback(
    (paneId: string, scope: ViewScope) =>
      dispatch({ type: "setScope", paneId, scope }),
    [],
  );
  const setPaneFilter = useCallback(
    (paneId: string, filter: ImportanceFilter) =>
      dispatch({ type: "setFilter", paneId, filter }),
    [],
  );
  const selectInPane = useCallback(
    (paneId: string, thrid: string | null) =>
      dispatch({ type: "select", paneId, thrid }),
    [],
  );
  const exitSplit = useCallback(
    (keepPaneId?: string) => dispatch({ type: "exitSplit", keepPaneId }),
    [],
  );

  return {
    state,
    mode: (state.panes.length > 1 ? "split" : "normal") as "normal" | "split",
    activePane,
    dispatch,
    openPane,
    replacePane,
    closePane,
    focusPane,
    focusNext,
    focusSlot,
    setPaneScope,
    setPaneFilter,
    selectInPane,
    exitSplit,
  };
}
