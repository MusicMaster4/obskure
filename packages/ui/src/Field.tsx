import { useId, type InputHTMLAttributes, type ReactNode, type Ref, type TextareaHTMLAttributes } from "react";

interface FieldFrame {
  label?: string;
  /** One line under the field. Replaced by `error` when set. */
  hint?: ReactNode;
  error?: ReactNode | null;
  /** Commit Mono, for passwords, keys and codes. */
  mono?: boolean;
  /** Controls inside the field, at the right. */
  end?: ReactNode;
  className?: string;
}

export interface FieldProps extends FieldFrame, Omit<InputHTMLAttributes<HTMLInputElement>, "className"> {
  ref?: Ref<HTMLInputElement>;
}

export interface TextAreaProps extends FieldFrame, Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "className"> {
  ref?: Ref<HTMLTextAreaElement>;
}

function Frame({ id, label, hint, error, mono, end, className, children }: FieldFrame & { id: string; children: ReactNode }) {
  const note = error || hint;
  return (
    <div className={["ob-field", mono && "ob-mono", error && "ob-invalid", className].filter(Boolean).join(" ")}>
      {label && (
        <label className="ob-field-label" htmlFor={id}>
          {label}
        </label>
      )}
      <div className="ob-field-box">
        {children}
        {end && <div className="ob-field-end">{end}</div>}
      </div>
      {note && (
        <div className={error ? "ob-field-note ob-field-error" : "ob-field-note"} id={`${id}-note`} role={error ? "alert" : undefined}>
          {note}
        </div>
      )}
    </div>
  );
}

export function Field({ label, hint, error, mono, end, className, id, ...input }: FieldProps) {
  const auto = useId();
  const fieldId = id ?? auto;
  return (
    <Frame id={fieldId} label={label} hint={hint} error={error} mono={mono} end={end} className={className}>
      <input
        id={fieldId}
        spellCheck={false}
        autoComplete="off"
        autoCorrect="off"
        autoCapitalize="off"
        aria-invalid={error ? true : undefined}
        aria-describedby={error || hint ? `${fieldId}-note` : undefined}
        {...input}
        className="ob-field-input"
      />
    </Frame>
  );
}

export function TextArea({ label, hint, error, mono, end, className, id, ...input }: TextAreaProps) {
  const auto = useId();
  const fieldId = id ?? auto;
  return (
    <Frame id={fieldId} label={label} hint={hint} error={error} mono={mono} end={end} className={className}>
      <textarea
        id={fieldId}
        spellCheck={false}
        aria-invalid={error ? true : undefined}
        aria-describedby={error || hint ? `${fieldId}-note` : undefined}
        {...input}
        className="ob-field-input ob-field-area"
      />
    </Frame>
  );
}
