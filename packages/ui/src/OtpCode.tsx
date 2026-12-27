import { useEffect, useState } from "react";
import { Moon } from "./MoonCanvas";

export interface OtpCodeProps {
  code: string;
  /** Seconds per code. */
  period: number;
  /** Epoch ms when the code stops working. */
  expiresAt: number;
  /** Called once when the code runs out, to fetch the next one. */
  onExpire?: () => void;
  className?: string;
}

/** "482 913" with a moon that wanes as the code runs out. */
export function OtpCode({ code, period, expiresAt, onExpire, className }: OtpCodeProps) {
  const [now, setNow] = useState(Date.now);
  const left = Math.max(0, expiresAt - now);

  useEffect(() => {
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(timer);
  }, [expiresAt]);

  useEffect(() => {
    if (!onExpire) return;
    const timer = window.setTimeout(onExpire, Math.max(0, expiresAt - Date.now()) + 50);
    return () => window.clearTimeout(timer);
  }, [expiresAt, onExpire]);

  const half = Math.ceil(code.length / 2);
  const seconds = Math.ceil(left / 1000);
  return (
    <span className={["ob-otp", seconds <= 5 && "ob-otp-ending", className].filter(Boolean).join(" ")}>
      <span className="ob-otp-code">
        {code.slice(0, half)}
        <span className="ob-otp-gap" />
        {code.slice(half)}
      </span>
      <Moon phase={left / (period * 1000)} cells={11} scale={2} shade="var(--lift)" duration={240} label={`${seconds} seconds left`} />
    </span>
  );
}
