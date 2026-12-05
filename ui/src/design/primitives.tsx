// The UI's building blocks. Screens compose these; they hold no API knowledge.

import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";
import s from "./primitives.module.css";

export type Tone = "neutral" | "ok" | "warn" | "danger";

const tone = (t: Tone | undefined) => (t && t !== "neutral" ? s[`tone-${t}`] : undefined);
const cx = (...names: Array<string | false | undefined>) => names.filter(Boolean).join(" ");

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "primary" | "secondary" | "danger";
  size?: "normal" | "large";
  /** Waiting for the engine: shows a spinner, announces busy and ignores presses. */
  pending?: boolean;
  /** The button element, to give it the focus (a menu's first item, a sheet's Close). */
  ref?: Ref<HTMLButtonElement>;
}

export function Button({
  variant = "secondary",
  size = "normal",
  pending = false,
  children,
  className,
  disabled,
  ...rest
}: ButtonProps) {
  return (
    <button
      type="button"
      {...rest}
      className={cx(
        s.button,
        variant === "primary" && s.primary,
        variant === "danger" && s.danger,
        size === "large" && s.large,
        className,
      )}
      disabled={disabled || pending}
      aria-busy={pending || undefined}
    >
      {pending && <span className={s.spinner} aria-hidden="true" />}
      {children}
    </button>
  );
}

export function Panel({
  title,
  children,
  className,
  flat = false,
}: {
  title?: string;
  children: ReactNode;
  className?: string | undefined;
  /** No card of its own: a group inside a sheet over the show (no card inside a card). */
  flat?: boolean;
}) {
  return (
    <section className={cx(s.panel, flat && s.flat, className)} aria-label={title}>
      {title && <h2 className={s.panelTitle}>{title}</h2>}
      {children}
    </section>
  );
}

export function Stat({
  label,
  value,
  tone: t,
  hint,
}: {
  label: string;
  value: ReactNode;
  tone?: Tone;
  hint?: string;
}) {
  return (
    <div className={s.stat} title={hint}>
      <span className={s.statLabel}>{label}</span>
      <span className={cx(s.statValue, tone(t))}>{value}</span>
    </div>
  );
}

const clamp01 = (x: number) => (Number.isFinite(x) ? Math.min(1, Math.max(0, x)) : 0);

/** A level within a known range (ring headroom, render time against budget). */
export function Meter({
  label,
  value,
  max,
  tone: t,
}: {
  label: string;
  value: number;
  max: number;
  tone?: Tone;
}) {
  const share = clamp01(value / max);
  return (
    // biome-ignore lint/a11y/useSemanticElements: a native <meter> cannot be styled consistently across browsers; the ARIA role carries the same meaning
    <div
      className={s.meter}
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={max}
      aria-valuenow={value}
    >
      <div className={cx(s.fill, tone(t))} style={{ width: `${share * 100}%` }} />
    </div>
  );
}

/** Progress through something (a track). `value` null shows an empty, indeterminate bar. */
export function ProgressBar({
  label,
  value,
  max,
  valueText,
}: {
  label: string;
  value: number | null;
  max: number;
  valueText?: string;
}) {
  const share = value === null ? 0 : clamp01(value / max);
  return (
    <div
      className={s.progress}
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={max}
      aria-valuenow={value ?? undefined}
      aria-valuetext={valueText}
    >
      <div className={s.fill} style={{ width: `${share * 100}%` }} />
    </div>
  );
}

export function Badge({ children, tone: t }: { children: ReactNode; tone?: Tone }) {
  return <span className={cx(s.badge, tone(t))}>{children}</span>;
}

/** A page-wide notice, such as a lost connection. Danger and warn interrupt screen readers. */
export function Banner({ children, tone: t = "neutral" }: { children: ReactNode; tone?: Tone }) {
  const urgent = t === "danger" || t === "warn";
  return (
    <div className={cx(s.banner, tone(t))} role={urgent ? "alert" : "status"}>
      {children}
    </div>
  );
}

export interface ToastData {
  id: string;
  title: string;
  detail?: string;
  tone?: Tone;
}

function Toast({ toast, onDismiss }: { toast: ToastData; onDismiss: (id: string) => void }) {
  return (
    <div className={cx(s.toast, tone(toast.tone))}>
      <div className={s.toastBody}>
        <div className={s.toastTitle}>{toast.title}</div>
        {toast.detail && <div>{toast.detail}</div>}
      </div>
      <button
        type="button"
        className={s.toastClose}
        onClick={() => onDismiss(toast.id)}
        aria-label="Dismiss"
      >
        ×
      </button>
    </div>
  );
}

/**
 * Where toasts appear; announced politely to screen readers. `above`: stacked just above the
 * box it is placed in (which must be positioned), taking no room in it, instead of fixed at
 * the bottom left.
 */
export function ToastRegion({
  toasts,
  onDismiss,
  above = false,
}: {
  toasts: ToastData[];
  onDismiss: (id: string) => void;
  above?: boolean;
}) {
  return (
    <div
      className={cx(s.toastRegion, above && s.toastAbove)}
      role="log"
      aria-live="polite"
      aria-label="Notifications"
    >
      {toasts.map((t) => (
        <Toast key={t.id} toast={t} onDismiss={onDismiss} />
      ))}
    </div>
  );
}
