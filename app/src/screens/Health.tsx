import { Glyph, Icon, Moon, Resolve } from "@obskure/ui";
import { useEffect, useMemo, useState } from "react";
import { api, type Health, type ItemSummary } from "../lib/api";
import { errorText } from "../lib/errors";
import { ago, plural } from "../lib/format";
import { useWindowSize } from "../lib/hooks";
import "./Health.css";

interface HealthProps {
  items: ItemSummary[] | null;
  onOpen: (id: string) => void;
}

export function HealthScreen({ items, onOpen }: HealthProps) {
  const [health, setHealth] = useState<Health | null>(null);
  const [error, setError] = useState<unknown>(null);
  const { width } = useWindowSize();

  useEffect(() => {
    let live = true;
    api.health().then(
      (h) => live && setHealth(h),
      (e) => live && setError(e),
    );
    return () => {
      live = false;
    };
  }, [items]);

  const byId = useMemo(() => new Map((items ?? []).map((i) => [i.id, i])), [items]);
  const pick = (ids: string[]) => ids.map((id) => byId.get(id)).filter((x): x is ItemSummary => !!x);

  const issues = health ? health.weak.length + health.reused.length + health.old.length + health.insecure.length : 0;
  const score = health?.score ?? 0;
  const verdict = !health ? " " : issues === 0 ? "Nothing to fix." : score >= 85 ? "In good shape." : score >= 60 ? "A few things to fix." : "Needs attention.";

  return (
    <div className="pane">
      <div className="pane-scroll">
        <div className="page health">
          <h1 className="page-title">Health</h1>
          <section className="health-top">
            <Moon phase={health ? score / 100 : 0} cells={84} scale={width >= 1000 ? 3 : 2} shade="var(--shelf)" duration={1400} label={`Health ${score} of 100`} />
            <div className="health-score">
              <span className="health-number tabular">{health ? <Resolve text={String(score)} /> : " "}</span>
              <span className="health-verdict">{error ? errorText(error) : verdict}</span>
              {health && issues > 0 && <span className="note">{plural(issues, "thing")} to look at.</span>}
            </div>
          </section>
          {health && (
            <div className="health-groups">
              <Group title="Weak" hint="Easy to guess." tone="bad" items={pick(health.weak)} onOpen={onOpen} />
              {health.reused.length > 0 && (
                <section className="hgroup">
                  <h2 className="hgroup-title">
                    <span className="hgroup-dot" data-tone="warn" />
                    Reused
                    <span className="hgroup-count">{health.reused.length}</span>
                  </h2>
                  <p className="hgroup-hint">One leak opens all of them. Give each its own.</p>
                  {health.reused.map((group, i) => (
                    <ul key={i} className="hlist hlist-group">
                      {pick(group).map((it) => (
                        <HealthRow key={it.id} item={it} onOpen={onOpen} />
                      ))}
                    </ul>
                  ))}
                </section>
              )}
              <Group title="Not https" hint="Sent without encryption on this address." tone="bad" items={pick(health.insecure)} onOpen={onOpen} />
              <Group title="Old" hint="Unchanged for over a year." tone="warn" items={pick(health.old)} onOpen={onOpen} detail={(it) => (it.passwordUpdatedAt ? `changed ${ago(it.passwordUpdatedAt)}` : "")} />
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

interface GroupProps {
  title: string;
  hint: string;
  tone: "bad" | "warn";
  items: ItemSummary[];
  onOpen: (id: string) => void;
  detail?: (it: ItemSummary) => string;
}

function Group({ title, hint, tone, items, onOpen, detail }: GroupProps) {
  if (!items.length) return null;
  return (
    <section className="hgroup">
      <h2 className="hgroup-title">
        <span className="hgroup-dot" data-tone={tone} />
        {title}
        <span className="hgroup-count">{items.length}</span>
      </h2>
      <p className="hgroup-hint">{hint}</p>
      <ul className="hlist">
        {items.map((it) => (
          <HealthRow key={it.id} item={it} onOpen={onOpen} detail={detail?.(it)} />
        ))}
      </ul>
    </section>
  );
}

function HealthRow({ item, onOpen, detail }: { item: ItemSummary; onOpen: (id: string) => void; detail?: string }) {
  return (
    <li>
      <button type="button" className="hrow" onClick={() => onOpen(item.id)}>
        <Glyph host={item.host} title={item.title} size={30} />
        <span className="row-text">
          <span className="row-title">{item.title}</span>
          <span className="row-sub">{detail || item.username || item.host}</span>
        </span>
        <Icon name="chevron-right" size={16} className="hrow-go" />
      </button>
    </li>
  );
}
