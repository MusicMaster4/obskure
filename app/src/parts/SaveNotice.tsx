import { Icon } from "@obskure/ui";
import "./SaveNotice.css";

/** In the title bar while changes are not reaching the disk. Goes once a save works. */
export function SaveNotice() {
  return (
    <span className="save-notice" role="status" data-tauri-drag-region>
      <Icon name="warning" size={15} />
      Changes can't be saved: disk full or file locked
    </span>
  );
}
