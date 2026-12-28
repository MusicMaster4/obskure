import { Icon, Moon, Tooltip, type IconName } from "@obskure/ui";
import type { Screen } from "../lib/nav";
import { useNow } from "../lib/hooks";
import "./Rail.css";

const ITEMS: Array<{ screen: Screen; icon: IconName; label: string }> = [
  { screen: "vault", icon: "vault", label: "Vault" },
  { screen: "generator", icon: "generator", label: "Generator" },
  { screen: "health", icon: "health", label: "Health" },
  { screen: "settings", icon: "settings", label: "Settings" },
];

interface RailProps {
  screen: Screen;
  onScreen: (screen: Screen) => void;
  lockAt: number | null;
  lockSeconds: number;
  onLock: () => void;
}

function timeLeft(ms: number): string {
  const min = Math.ceil(ms / 60_000);
  if (min >= 1440) return `${Math.ceil(min / 1440)} d`;
  if (min >= 120) return `${Math.ceil(min / 60)} h`;
  return min <= 1 ? "under a minute" : `${min} min`;
}

export function Rail({ screen, onScreen, lockAt, lockSeconds, onLock }: RailProps) {
  const now = useNow(1000);
  const left = lockAt ? Math.max(0, lockAt - now) : lockSeconds * 1000;
  const phase = lockSeconds > 0 ? left / (lockSeconds * 1000) : 1;
  const current = screen === "deleted" ? "vault" : screen;

  return (
    <nav className="rail" aria-label="Main">
      <ul className="rail-items">
        {ITEMS.map((it) => (
          <li key={it.screen}>
            <Tooltip label={it.label} side="right">
              <button
                type="button"
                className={current === it.screen ? "rail-btn is-current" : "rail-btn"}
                aria-label={it.label}
                aria-current={current === it.screen ? "page" : undefined}
                onClick={() => onScreen(it.screen)}
              >
                <Icon name={it.icon} size={20} />
              </button>
            </Tooltip>
          </li>
        ))}
      </ul>
      <Tooltip
        side="right"
        keys="Ctrl L"
        label={
          <span className="rail-lock-tip">
            Lock now <span>Locks itself in {timeLeft(left)}</span>
          </span>
        }
      >
        <button type="button" className="rail-moon" aria-label={`Lock now. Locks itself in ${timeLeft(left)}.`} onClick={onLock}>
          <Moon phase={phase} cells={16} scale={2} shade="var(--lift)" duration={900} />
        </button>
      </Tooltip>
    </nav>
  );
}
