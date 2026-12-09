// SPDX-License-Identifier: AGPL-3.0-only
// Native elements wherever one exists.

import { forwardRef, useId, type ChangeEvent, type InputHTMLAttributes, type ReactNode } from "react";
import type { Unavailable } from "./Button";

export interface Option<T extends string> {
  value: T;
  label: string;
  /** Kept in place but can't be picked (a select's option). */
  disabled?: boolean;
}

export function Segmented<T extends string>({
  label,
  options,
  value,
  onChange,
  tall,
  className,
}: {
  label: string;
  options: readonly Option<T>[];
  /** null: none of the options is chosen. */
  value: T | null;
  onChange: (value: T) => void;
  tall?: boolean;
  className?: string;
}) {
  return (
    <div className={["seg", tall ? "tall" : "", className ?? ""].filter(Boolean).join(" ")} role="group" aria-label={label}>
      {options.map((o) => (
        <button key={o.value} type="button" aria-pressed={o.value === value} onClick={() => onChange(o.value)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

/** A whole row that is one switch: its label says what happens when it's on. */
export function SwitchRow({
  label,
  sub,
  checked,
  onChange,
  disabled,
}: {
  label: string;
  sub?: ReactNode;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: Unavailable;
}) {
  const subId = useId();
  return (
    <button
      type="button"
      role="switch"
      className="sw-row"
      aria-checked={checked}
      aria-disabled={disabled ? true : undefined}
      aria-describedby={sub ? subId : undefined}
      data-tip={typeof disabled === "string" ? disabled : undefined}
      onClick={() => {
        if (!disabled) {
          onChange(!checked);
        }
      }}
    >
      <span className="sw-label">
        <span>{label}</span>
        {sub && (
          <span id={subId} className="sw-sub">
            {sub}
          </span>
        )}
      </span>
      <span className="switch" aria-hidden="true" />
    </button>
  );
}

/**
 * onChange fires while dragging, onCommit once the value settles, so
 * engine commands run once rather than on every step.
 */
export function Slider({
  label,
  value,
  min,
  max,
  step = 1,
  defaultValue,
  format = (v) => String(v),
  onChange,
  onCommit,
  trailing,
  className,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  defaultValue: number;
  format?: (value: number) => string;
  onChange: (value: number) => void;
  onCommit?: (value: number) => void;
  trailing?: ReactNode;
  className?: string;
}) {
  const id = useId();
  const pct = max > min ? ((value - min) / (max - min)) * 100 : 0;
  const reset = () => {
    onChange(defaultValue);
    onCommit?.(defaultValue);
  };
  return (
    <div className={["slider", trailing ? "has-trailing" : "", className ?? ""].filter(Boolean).join(" ")}>
      <label htmlFor={id} onDoubleClick={reset}>
        {label}
      </label>
      <span className="val" aria-hidden="true">
        {format(value)}
      </span>
      {trailing}
      <input
        id={id}
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        aria-valuetext={format(value)}
        style={{ ["--p" as string]: `${pct}%` }}
        onChange={(e) => onChange(Number(e.target.value))}
        onPointerUp={(e) => onCommit?.(Number(e.currentTarget.value))}
        onKeyUp={(e) => onCommit?.(Number(e.currentTarget.value))}
        onDoubleClick={reset}
      />
    </div>
  );
}

export const Field = forwardRef<
  HTMLInputElement,
  InputHTMLAttributes<HTMLInputElement> & { label: string; hint?: ReactNode; error?: string | null; trailing?: ReactNode }
>(function Field({ label, hint, error, trailing, className, ...input }, ref) {
  const id = useId();
  const hintId = `${id}-hint`;
  const errorId = `${id}-error`;
  const described = [hint ? hintId : "", error ? errorId : ""].filter(Boolean).join(" ") || undefined;
  const control = <input ref={ref} id={id} className="field-input" aria-invalid={error ? true : undefined} aria-describedby={described} {...input} />;
  return (
    <div className={["field", className ?? ""].filter(Boolean).join(" ")}>
      <label className="field-label" htmlFor={id}>
        {label}
      </label>
      {trailing ? (
        <div className="field-row">
          {control}
          {trailing}
        </div>
      ) : (
        control
      )}
      {error && (
        <span id={errorId} className="field-error">
          {error}
        </span>
      )}
      {hint && (
        <span id={hintId} className="field-hint">
          {hint}
        </span>
      )}
    </div>
  );
});

export function SelectField<T extends string>({
  label,
  options,
  value,
  onChange,
  small,
  hideLabel,
}: {
  label: string;
  options: readonly Option<T>[];
  value: T;
  onChange: (value: T) => void;
  small?: boolean;
  hideLabel?: boolean;
}) {
  const id = useId();
  return (
    <div className="field">
      <label className={hideLabel ? "sr-only" : "field-label"} htmlFor={id}>
        {label}
      </label>
      <select
        id={id}
        className={small ? "field-select small" : "field-select"}
        value={value}
        onChange={(e: ChangeEvent<HTMLSelectElement>) => onChange(e.target.value as T)}
      >
        {options.map((o) => (
          <option key={o.value} value={o.value} disabled={o.disabled}>
            {o.label}
          </option>
        ))}
      </select>
    </div>
  );
}

export function ChoiceChips<T extends string>({
  label,
  options,
  value,
  onChange,
  hint,
}: {
  label: string;
  options: readonly Option<T>[];
  value: T;
  onChange: (value: T) => void;
  hint?: ReactNode;
}) {
  const name = useId();
  return (
    <fieldset className="chips">
      <legend>{label}</legend>
      <div className="chips-list">
        {options.map((o) => (
          <label key={o.value} className={o.value === value ? "chip on" : "chip"}>
            <input type="radio" name={name} value={o.value} checked={o.value === value} onChange={() => onChange(o.value)} />
            {o.label}
          </label>
        ))}
      </div>
      {hint && <p className="field-hint">{hint}</p>}
    </fieldset>
  );
}
