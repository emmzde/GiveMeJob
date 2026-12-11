import { z } from "zod";

import { ipcErrorSchema } from "@/lib/catalog";
import type { IpcError } from "@/lib/catalog";
import { llmErrorSchema } from "@/lib/emmy";
import type { LlmError } from "@/lib/emmy";
import { tauriAdapter } from "@/lib/tauri/adapter";
import type { TauriAdapter, Unlisten } from "@/lib/tauri/adapter";

const activeAdapter: TauriAdapter = tauriAdapter;

export function isDesktop(): boolean {
  return activeAdapter.isAvailable();
}

const unavailable: IpcError = { code: "user_data_unavailable" };

/**
 * Invokes a desktop command and validates the response. Outside the desktop
 * shell the `fallback` is returned when given; otherwise the call fails with
 * `user_data_unavailable` so screens can show their offline state.
 */
export async function call<T>(
  command: string,
  schema: z.ZodType<T>,
  args?: Record<string, unknown>,
  fallback?: () => T,
): Promise<T> {
  if (!activeAdapter.isAvailable()) {
    if (fallback) return fallback();
    throw unavailable;
  }
  try {
    return schema.parse(await activeAdapter.invoke(command, args));
  } catch (error) {
    if (error instanceof z.ZodError) throw error;
    const parsed = ipcErrorSchema.safeParse(error);
    throw parsed.success ? parsed.data : ({ code: "internal" } satisfies IpcError);
  }
}

/** Like `call`, for Emmy commands that fail with model-provider errors. */
export async function callEmmy<T>(command: string, schema: z.ZodType<T>, args?: Record<string, unknown>): Promise<T> {
  if (!activeAdapter.isAvailable()) throw { code: "unavailable" } satisfies LlmError;
  try {
    return schema.parse(await activeAdapter.invoke(command, args));
  } catch (error) {
    if (error instanceof z.ZodError) throw error;
    const parsed = llmErrorSchema.safeParse(error);
    throw parsed.success ? parsed.data : ({ code: "local" } satisfies LlmError);
  }
}

export async function listenTo<T>(event: string, schema: z.ZodType<T>, onPayload: (payload: T) => void): Promise<Unlisten> {
  if (!activeAdapter.isAvailable()) return () => undefined;
  return activeAdapter.listen(event, (payload) => {
    const parsed = schema.safeParse(payload);
    if (parsed.success) onPayload(parsed.data);
  });
}

export function errorCode(error: unknown): string {
  if (typeof error === "object" && error !== null && "code" in error && typeof error.code === "string") {
    return error.code;
  }
  return "internal";
}

export const nullSchema = z.null().or(z.undefined()).transform(() => null);
