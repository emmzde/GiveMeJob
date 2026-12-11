import type { ZodIssue } from "zod";

import type { ProfileInput } from "@/lib/profile";
import { t, type MessageKey } from "@/lib/i18n";

export type ProfileField = keyof ProfileInput;
export type ProfileFieldErrors = Partial<Record<ProfileField, string>>;

export const profileFieldOrder: readonly ProfileField[] = [
  "headline",
  "yearsExperience",
  "preferredRoles",
  "skills",
  "seniority",
  "country",
  "city",
  "remoteModes",
  "salaryMinUsdYear",
];

const fieldMessages: Readonly<Record<ProfileField, MessageKey>> = {
  headline: "headlineError",
  yearsExperience: "yearsError",
  preferredRoles: "profileRolesError",
  skills: "profileSkillsError",
  seniority: "profileSeniorityError",
  country: "profileCountryError",
  city: "profileCityError",
  remoteModes: "profileWorkModesError",
  salaryMinUsdYear: "profileSalaryError",
};

export function profileFieldErrors(issues: readonly ZodIssue[]): ProfileFieldErrors {
  const errors: ProfileFieldErrors = {};
  for (const issue of issues) {
    const field = issue.path[0];
    if (typeof field === "string" && profileFieldOrder.includes(field as ProfileField)) {
      const profileField = field as ProfileField;
      errors[profileField] ??= t(fieldMessages[profileField]);
    }
  }
  return errors;
}
