/** Strings added in v2. Russian is the source of truth for keys. */
export const v2Ru = {
  justNow: "только что",
} as const;

export const v2En: Record<keyof typeof v2Ru, string> = {
  justNow: "just now",
};
