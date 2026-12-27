import type { Enrollment, RecoveryKey } from "./api";

export type Screen = "vault" | "generator" | "health" | "settings" | "deleted";
export type Step = "welcome" | "password" | "authenticator" | "recovery" | "browser" | "import";
export type Section = "security" | "browser" | "backup" | "updates";

/** Where the UI starts. Only the browser preview sets it. */
export interface Preview {
  screen?: Screen;
  section?: Section;
  item?: string;
  edit?: boolean;
  create?: boolean;
  query?: string;
  step?: Step;
  enrollment?: Enrollment;
  recovery?: RecoveryKey;
}
