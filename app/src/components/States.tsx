import { Component, type ErrorInfo, type ReactNode } from 'react';
import { Icon } from './BotFace';

/** Quiet loading placeholder: a few calm lines, never a blank flash. */
export function LoadingLines({ label = 'Loading…' }: { label?: string }) {
  return (
    <div className="screen-loading" role="status" aria-live="polite">
      <span className="screen-loading__label">{label}</span>
      <i className="skeleton-line" aria-hidden="true" />
      <i className="skeleton-line skeleton-line--short" aria-hidden="true" />
      <i className="skeleton-line skeleton-line--mid" aria-hidden="true" />
    </div>
  );
}

/** Plain error state: what went wrong and one Retry button. */
export function ErrorState({ what, message, onRetry }: { what: string; message: string; onRetry: () => void }) {
  return (
    <div className="screen-error" role="alert">
      <span className="screen-error__icon" aria-hidden="true">
        <Icon name="alert" size={20} />
      </span>
      <strong>{what}</strong>
      <p>{message}</p>
      <button type="button" className="btn btn--dark" onClick={onRetry}>
        Retry
      </button>
    </div>
  );
}

/** Keeps one broken screen from taking down the window. Retry resets it. */
export class ViewBoundary extends Component<
  { name: string; resetKey: string; children: ReactNode },
  { error: Error | null }
> {
  state: { error: Error | null } = { error: null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error(`The ${this.props.name} screen failed:`, error, info.componentStack);
  }

  componentDidUpdate(prev: { resetKey: string }) {
    if (prev.resetKey !== this.props.resetKey && this.state.error) {
      this.setState({ error: null });
    }
  }

  render() {
    if (this.state.error) {
      return (
        <div className="main-pane">
          <ErrorState
            what={`The ${this.props.name} screen could not be shown.`}
            message={this.state.error.message || String(this.state.error)}
            onRetry={() => this.setState({ error: null })}
          />
        </div>
      );
    }
    return this.props.children;
  }
}
