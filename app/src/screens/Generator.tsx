import { Button, IconButton, PasswordText, StrengthMeter, Toggle, useToast } from "@obskure/ui";
import { useCallback, useEffect, useId, useState } from "react";
import { api, type Generated, type GeneratorOptions } from "../lib/api";
import { errorText } from "../lib/errors";
import { RecentPasswords } from "./RecentPasswords";
import "./Generator.css";

export interface GeneratorState {
  options: GeneratorOptions;
}

const DEFAULTS: GeneratorOptions = { mode: "random", length: 20, upper: true, digits: true, symbols: true, readable: true, words: 5, separator: "-" };
const SEPARATORS = ["-", ".", "_", " "];

interface GeneratorProps {
  /** Options survive switching screens; the value does not. */
  state: GeneratorState | null;
  onState: (s: GeneratorState) => void;
}

export function Generator({ state, onState }: GeneratorProps) {
  const toast = useToast();
  const options = state?.options ?? DEFAULTS;
  const [result, setResult] = useState<Generated | null>(null);
  const [copied, setCopied] = useState(false);
  const [spin, setSpin] = useState(0);
  const [copies, setCopies] = useState(0);
  const lengthId = useId();

  const set = (patch: Partial<GeneratorOptions>) => onState({ options: { ...options, ...patch } });

  const roll = useCallback(async () => {
    try {
      setResult(await api.generate({ options }));
      setCopied(false);
    } catch (e) {
      toast.show({ text: errorText(e), tone: "bad" });
    }
  }, [options, toast]);

  useEffect(() => {
    void roll();
  }, [roll]);

  useEffect(() => {
    if (!copied) return;
    const t = window.setTimeout(() => setCopied(false), 1800);
    return () => window.clearTimeout(t);
  }, [copied]);

  const copy = async () => {
    if (!result) return;
    try {
      await api.copyText({ value: result.value });
      setCopied(true);
      setCopies((n) => n + 1);
    } catch (e) {
      toast.show({ text: errorText(e), tone: "bad" });
    }
  };

  const random = options.mode === "random";
  const range = random ? { min: 8, max: 64, value: options.length } : { min: 3, max: 10, value: options.words };

  return (
    <div className="pane">
      <div className="pane-scroll">
        <div className="page gen">
          <h1 className="page-title">Generator</h1>
          <div className="gen-out">
            <output className="gen-value" aria-live="polite" aria-label="Generated password">
              {result ? <PasswordText value={result.value} key={result.value} className="gen-pw" /> : " "}
            </output>
            <div className="gen-out-foot">
              <StrengthMeter score={result?.strength.score ?? null} text={result ? `${Math.round(result.bits)} bits · ${result.strength.crackTime}` : undefined} />
              <div className="gen-buttons">
                <IconButton
                  icon="refresh"
                  label="New one"
                  className="gen-roll"
                  style={{ ["--spin" as string]: `${spin * 180}deg` }}
                  onClick={() => {
                    setSpin((s) => s + 1);
                    void roll();
                  }}
                />
                <Button variant="primary" icon={copied ? "check" : "copy"} onClick={() => void copy()} disabled={!result}>
                  {copied ? "Copied" : "Copy"}
                </Button>
              </div>
            </div>
          </div>

          <div className="gen-options">
            <div className="segmented" role="radiogroup" aria-label="Kind">
              {(["random", "words"] as const).map((m) => (
                <button key={m} type="button" role="radio" aria-checked={options.mode === m} className={options.mode === m ? "is-on" : undefined} onClick={() => set({ mode: m })}>
                  {m === "random" ? "Characters" : "Words"}
                </button>
              ))}
            </div>

            <div className="gen-range">
              <label htmlFor={lengthId}>{random ? "Length" : "Words"}</label>
              <input
                id={lengthId}
                type="range"
                min={range.min}
                max={range.max}
                value={range.value}
                style={{ ["--fill" as string]: `${((range.value - range.min) / (range.max - range.min)) * 100}%` }}
                onChange={(e) => set(random ? { length: Number(e.target.value) } : { words: Number(e.target.value) })}
              />
              <output className="gen-range-value tabular">{range.value}</output>
            </div>

            <div className="gen-toggles">
              {random ? (
                <>
                  <Option label="Capitals" checked={options.upper} onChange={(v) => set({ upper: v })} sample="A-Z" />
                  <Option label="Digits" checked={options.digits} onChange={(v) => set({ digits: v })} sample="0-9" />
                  <Option label="Symbols" checked={options.symbols} onChange={(v) => set({ symbols: v })} sample="!#$" />
                  <Option label="Avoid look-alikes" checked={options.readable} onChange={(v) => set({ readable: v })} sample="0 O l 1 I" />
                </>
              ) : (
                <>
                  <Option label="Capitals" checked={options.upper} onChange={(v) => set({ upper: v })} sample="Aa" />
                  <Option label="A digit" checked={options.digits} onChange={(v) => set({ digits: v })} sample="7" />
                  <Option label="A symbol" checked={options.symbols} onChange={(v) => set({ symbols: v })} sample="!" />
                  <div className="gen-option">
                    <span>Between words</span>
                    <div className="segmented gen-seps" role="radiogroup" aria-label="Between words">
                      {SEPARATORS.map((s) => (
                        <button key={s} type="button" role="radio" aria-checked={options.separator === s} aria-label={s === " " ? "Space" : s} className={options.separator === s ? "is-on mono" : "mono"} onClick={() => set({ separator: s })}>
                          {s === " " ? "␣" : s}
                        </button>
                      ))}
                    </div>
                  </div>
                </>
              )}
            </div>
          </div>

          <RecentPasswords version={copies} />
        </div>
      </div>
    </div>
  );
}

function Option({ label, sample, checked, onChange }: { label: string; sample: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <div className="gen-option">
      <span>
        {label}
        <span className="gen-sample mono">{sample}</span>
      </span>
      <Toggle checked={checked} onChange={onChange} label={label} />
    </div>
  );
}
