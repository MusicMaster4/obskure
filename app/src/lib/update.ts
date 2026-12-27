import { useEffect, useState } from "react";
import { api, type UpdateStatus } from "./api";
import { useEvent } from "./hooks";

export function useUpdateStatus(): [UpdateStatus | null, (s: UpdateStatus) => void] {
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  useEvent("update", setStatus);
  useEffect(() => {
    let live = true;
    api.updateStatus().then(
      (s) => live && setStatus((prev) => prev ?? s),
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);
  return [status, setStatus];
}
