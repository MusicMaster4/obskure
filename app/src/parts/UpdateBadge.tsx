import { useUpdateStatus } from "../lib/update";
import "./UpdateBadge.css";

/** Sits in the title bar when there is something to install. */
export function UpdateBadge({ onOpen }: { onOpen: () => void }) {
  const [status] = useUpdateStatus();
  if (!status || (status.state !== "available" && status.state !== "downloading" && status.state !== "installing")) return null;
  const label = status.state === "available" ? `Update to ${status.version}` : status.state === "downloading" ? "Downloading update" : "Installing update";
  return (
    <button type="button" className="update-badge" data-state={status.state} onClick={onOpen}>
      <span className="update-dot" aria-hidden />
      {label}
    </button>
  );
}
