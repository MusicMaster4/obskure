import { Glyph, IconButton } from "@obskure/ui";
import type { MouseEvent } from "react";

export interface RowItem {
  id: string;
  title: string;
  username: string;
  host: string;
  otp: boolean;
}

interface Props {
  id: string;
  item: RowItem;
  /** What a click on the row does, for its accessible name. */
  verb: string;
  /** Second line: the username, plus the host for search results. */
  detail: string;
  selected: boolean;
  onRun(): void;
  onCopy(field: "username" | "password" | "otp"): void;
  onSelect(): void;
}

export function ItemRow({ id, item, verb, detail, selected, onRun, onCopy, onSelect }: Props) {
  const copy = (field: "username" | "password" | "otp") => (e: MouseEvent) => {
    e.stopPropagation();
    onCopy(field);
  };
  return (
    <li id={id} className={selected ? "pp-row pp-on" : "pp-row"} onPointerMove={onSelect} role="option" aria-selected={selected}>
      <button type="button" className="pp-row-main" onClick={onRun} aria-label={`${verb} ${item.title} ${item.username}`} tabIndex={-1}>
        <Glyph host={item.host} title={item.title} size={32} />
        <span className="pp-row-text">
          <span className="pp-row-title">{item.title || item.host}</span>
          <span className="pp-row-sub">{detail}</span>
        </span>
      </button>
      <span className="pp-row-tools">
        {item.username && <IconButton icon="user" label="Copy username" keys="Ctrl B" size="sm" onClick={copy("username")} tabIndex={-1} side="left" />}
        <IconButton icon="key" label="Copy password" keys="Ctrl C" size="sm" onClick={copy("password")} tabIndex={-1} side="left" />
        {item.otp && <IconButton icon="clock" label="Copy code" size="sm" onClick={copy("otp")} tabIndex={-1} side="left" />}
      </span>
    </li>
  );
}
