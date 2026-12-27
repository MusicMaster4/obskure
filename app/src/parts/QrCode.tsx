interface QrCodeProps {
  /** One string of 0 and 1 per row, no quiet zone. */
  matrix: string[];
  /** CSS px per module. */
  module?: number;
  label?: string;
}

const QUIET = 4;

/** Dark modules on a moonlit plate with a quiet zone, so any camera reads it. */
export function QrCode({ matrix, module = 5, label = "QR code for your authenticator app" }: QrCodeProps) {
  const n = matrix.length;
  const size = n + QUIET * 2;
  let d = "";
  matrix.forEach((row, y) => {
    for (let x = 0; x < row.length; x += 1) {
      if (row[x] !== "1") continue;
      let run = 1;
      while (row[x + run] === "1") run += 1;
      d += `M${x + QUIET} ${y + QUIET}h${run}v1h-${run}z`;
      x += run - 1;
    }
  });
  return (
    <svg className="qr" role="img" aria-label={label} viewBox={`0 0 ${size} ${size}`} width={size * module} height={size * module} shapeRendering="crispEdges">
      <rect width={size} height={size} rx={2} fill="var(--light)" />
      <path d={d} fill="var(--on-light)" />
    </svg>
  );
}
