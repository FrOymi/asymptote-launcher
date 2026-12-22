import { t } from "./i18n.svelte";
import type { AppError } from "./types";

export const toError = (e: unknown): AppError =>
  e && typeof e === "object" && "kind" in e ? (e as AppError) : { kind: "unknown", message: String(e) };

export const errorText = (e: AppError) => (t().errors as Record<string, string>)[e.kind] ?? t().unknownError(e.message);
