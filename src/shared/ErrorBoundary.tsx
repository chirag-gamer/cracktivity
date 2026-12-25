import { Component, type ReactNode } from "react";

interface ErrorBoundaryProps {
  children: ReactNode;
  fallbackTitle?: string;
  onReset?: () => void;
}

interface ErrorBoundaryState {
  error: Error | null;
}

/** Prevents transient child/panel errors from blank-crashing the entire shell. */
export class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  render() {
    if (this.state.error) {
      return (
        <div
          className="pane-list empty"
          role="alert"
          data-testid="error-boundary-fallback"
          style={{ padding: 20 }}
        >
          <div className="empty-state-inner">
            <div className="empty-title">
              {this.props.fallbackTitle ?? "Something went wrong in this view"}
            </div>
            <div className="empty-subtitle">{this.state.error.message}</div>
            <div className="empty-actions">
              <button
                type="button"
                className="primary-button"
                onClick={() => {
                  this.setState({ error: null });
                  this.props.onReset?.();
                }}
              >
                Recover view
              </button>
            </div>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}
