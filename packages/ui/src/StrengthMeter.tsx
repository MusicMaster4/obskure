export interface StrengthMeterProps {
  /** 0 to 4, or null for nothing typed yet. */
  score: 0 | 1 | 2 | 3 | 4 | null;
  /** Shown after the bars, like "centuries". */
  text?: string;
  className?: string;
}

const NAMES = ["Very weak", "Weak", "Fair", "Strong", "Very strong"] as const;

export function StrengthMeter({ score, text, className }: StrengthMeterProps) {
  const tone = score === null ? "none" : score <= 1 ? "bad" : score === 2 ? "warn" : "good";
  return (
    <div className={["ob-strength", className].filter(Boolean).join(" ")} data-tone={tone}>
      <div
        className="ob-strength-bars"
        role="meter"
        aria-label="Strength"
        aria-valuemin={0}
        aria-valuemax={4}
        aria-valuenow={score ?? 0}
        aria-valuetext={score === null ? "Empty" : NAMES[score]}
      >
        {[0, 1, 2, 3].map((i) => (
          <span key={i} className={score !== null && i < Math.max(1, score) ? "ob-on" : undefined} />
        ))}
      </div>
      {score !== null && (
        <span className="ob-strength-text">
          {NAMES[score]}
          {text && <span className="ob-strength-time">{text}</span>}
        </span>
      )}
    </div>
  );
}
