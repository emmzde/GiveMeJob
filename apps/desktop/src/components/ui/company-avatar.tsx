import type { CSSProperties } from "react";

import { cn } from "@/lib/utils";

// Muted, evenly spaced hues so a long list reads calm rather than rainbow.
const HUES = [252, 200, 160, 32, 330, 220, 120, 290] as const;

function hashCompany(name: string): number {
  let hash = 0;
  for (const char of name) hash = (hash * 31 + (char.codePointAt(0) ?? 0)) >>> 0;
  return hash;
}

function companyInitial(name: string): string {
  const letter = name.trim().match(/\p{L}|\p{N}/u)?.[0];
  return letter ? letter.toLocaleUpperCase() : "·";
}

export function CompanyAvatar({ className, name, size = "md" }: { className?: string; name: string; size?: "md" | "lg" }) {
  const hue = HUES[hashCompany(name) % HUES.length];
  return (
    <span
      aria-hidden="true"
      className={cn("avatar", size === "lg" && "avatar-lg", className)}
      style={{ "--avatar-hue": hue } as CSSProperties}
    >
      {companyInitial(name)}
    </span>
  );
}
