import { Component, type ErrorInfo, type ReactNode } from "react";
import { Banner, Button } from "../design/primitives.tsx";

/** Keeps a broken view from blanking the console; the engine plays on regardless. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  override state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  override componentDidCatch(_error: Error, _info: ErrorInfo) {
    // Nothing to report to: the page has no logging endpoint. The banner says what happened.
  }

  override render() {
    if (!this.state.error) return this.props.children;
    return (
      <div style={{ display: "grid", gap: "var(--space-4)", padding: "var(--space-5)" }}>
        <Banner tone="danger">
          This view failed: {this.state.error.message}. The set keeps playing; the engine does not
          depend on this page.
        </Banner>
        <div>
          <Button onClick={() => this.setState({ error: null })}>Try again</Button>
        </div>
      </div>
    );
  }
}
