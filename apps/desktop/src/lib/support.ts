import { z } from "zod";

import { tauriAdapter } from "@/lib/tauri/adapter";
import type { TauriAdapter } from "@/lib/tauri/adapter";

export const supportLinkSchema = z.enum(["github", "feedback", "himalayas", "remoteok", "remotive", "jobicy", "jobtech", "trudvsem"]);
export type SupportLink = z.infer<typeof supportLinkSchema>;

const providerSites = ["himalayas", "remoteok", "remotive", "jobicy", "jobtech", "trudvsem"] as const;

export function providerSite(source?: string | null) {
  let key = source?.trim().toLowerCase().replaceAll(" ", "");
  if (key === "работароссии") key = "trudvsem";
  if (key === "platsbanken") key = "jobtech";
  return providerSites.find((item) => item === key);
}

interface SupportApi {
  open(link: SupportLink): Promise<void>;
}

export function createSupportApi(adapter: TauriAdapter): SupportApi {
  return {
    async open(input) {
      const link = supportLinkSchema.parse(input);
      if (!adapter.isAvailable()) return;
      z.null().parse(await adapter.invoke("open_support_link", { link }));
    },
  };
}

const supportApi = createSupportApi(tauriAdapter);

export const openSupportLink = (link: SupportLink) => supportApi.open(link);
