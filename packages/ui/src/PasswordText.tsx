export interface PasswordTextProps {
  value: string;
  className?: string;
}

type Kind = "letter" | "digit" | "symbol" | "space";

const kindOf = (c: string): Kind => (/\s/.test(c) ? "space" : /\p{Nd}/u.test(c) ? "digit" : /[\p{L}\p{M}]/u.test(c) ? "letter" : "symbol");

/** Splits into runs of the same kind so `0 O l 1` never look alike. */
export function passwordRuns(value: string): Array<{ kind: Kind; text: string }> {
  const runs: Array<{ kind: Kind; text: string }> = [];
  for (const c of value) {
    const kind = kindOf(c);
    const last = runs[runs.length - 1];
    if (last && last.kind === kind) last.text += c;
    else runs.push({ kind, text: c });
  }
  return runs;
}

export function PasswordText({ value, className }: PasswordTextProps) {
  return (
    <span className={className ? `ob-pw ${className}` : "ob-pw"}>
      {passwordRuns(value).map((run, i) => (
        <span key={i} className={`ob-pw-${run.kind}`}>
          {run.text}
        </span>
      ))}
    </span>
  );
}
