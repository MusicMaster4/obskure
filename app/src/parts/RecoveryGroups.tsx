import "./RecoveryGroups.css";

/** Eight groups of four, numbered so "type group 3" makes sense. */
export function RecoveryGroups({ groups }: { groups: string[] }) {
  return (
    <ol className="rk" aria-label="Recovery key">
      {groups.map((g, i) => (
        <li key={i} className="rk-group">
          <span className="rk-n" aria-hidden>
            {i + 1}
          </span>
          <span className="rk-chars">{g}</span>
        </li>
      ))}
    </ol>
  );
}
