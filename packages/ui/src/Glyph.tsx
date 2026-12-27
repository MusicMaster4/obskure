import glyphs from "./glyphs.json";

interface GlyphData {
  icons: Record<string, string>;
  titles: Record<string, string>;
  domains: Record<string, string>;
}

const data = glyphs as GlyphData;

/** Finds the brand mark for a host, trying parent domains: mail.google.com, then google.com. */
export function glyphFor(host: string): { slug: string; path: string; title: string } | null {
  let h = host.trim().toLowerCase().replace(/^www\./, "").replace(/\.$/, "");
  while (h.includes(".")) {
    const slug = data.domains[h];
    if (slug) return { slug, path: data.icons[slug]!, title: data.titles[slug]! };
    h = h.slice(h.indexOf(".") + 1);
  }
  return null;
}

export interface GlyphProps {
  /** Site host, like "github.com". */
  host: string;
  /** Item title, for the letter when no mark is known. */
  title: string;
  /** CSS px. */
  size?: number;
  className?: string;
}

/** A brand mark in bone on a shelf square, or the first letter in Redaction. Never fetched. */
export function Glyph({ host, title, size = 32, className }: GlyphProps) {
  const mark = host ? glyphFor(host) : null;
  const letter = (title.trim() || host).match(/\p{L}|\p{N}/u)?.[0]?.toUpperCase() ?? "?";
  return (
    <span
      className={["ob-glyph", mark ? "ob-glyph-mark" : "ob-glyph-letter", className].filter(Boolean).join(" ")}
      style={{ width: size, height: size, fontSize: Math.round(size * 0.56), borderRadius: Math.round(size * 0.28) }}
      aria-hidden
    >
      {mark ? (
        <svg viewBox="0 0 24 24" width={Math.round(size * 0.5)} height={Math.round(size * 0.5)} fill="currentColor" focusable="false">
          <path d={mark.path} />
        </svg>
      ) : (
        letter
      )}
    </span>
  );
}
