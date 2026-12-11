import { useQuery } from "@tanstack/react-query";
import { ChevronDown, X } from "lucide-react";
import { useId, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";

import { Popover } from "@/components/ui/popover";
import { getActiveFilterChips } from "@/features/feed/activeFilterChips";
import { FilterAutocomplete } from "@/features/feed/components/FilterAutocomplete";
import type { FilterSuggestion } from "@/features/feed/components/FilterAutocomplete";
import type { SearchDraft } from "@/features/feed/searchDraft";
import { resetSearchFilters } from "@/features/feed/searchDraft";
import {
  employmentTypeLabels,
  formatSourceLabel,
  locationKindLabels,
  remoteModeLabels,
  seniorityLabels,
} from "@/features/feed/searchLabels";
import {
  autocompleteLocations,
  autocompleteSkills,
  employmentTypeSchema,
  getFilterOptions,
  remoteModeSchema,
  senioritySchema,
} from "@/lib/catalog";
import { formatNumber } from "@/lib/format";
import { t, tf } from "@/lib/i18n";

const MAX_SALARY_USD_YEAR = 10_000_000;
const POSTED_WITHIN_OPTIONS = [1, 3, 7, 14, 30] as const;

function FilterPopover({
  label,
  activeCount,
  children,
  disabled,
  width = 260,
}: {
  label: string;
  activeCount: number;
  children: ReactNode;
  disabled: boolean;
  width?: number;
}) {
  const [open, setOpen] = useState(false);
  const anchorRef = useRef<HTMLButtonElement>(null);
  return (
    <>
      <button
        aria-expanded={open}
        aria-haspopup="dialog"
        className="filter-trigger"
        data-active={activeCount > 0}
        disabled={disabled}
        onClick={() => setOpen((value) => !value)}
        ref={anchorRef}
        type="button"
      >
        {label}
        {activeCount > 0 ? <span className="tabular">{activeCount}</span> : null}
        <ChevronDown aria-hidden="true" />
      </button>
      <Popover anchorRef={anchorRef} label={label} onClose={() => setOpen(false)} open={open} width={width}>
        <div className="grid gap-1 p-1">{children}</div>
      </Popover>
    </>
  );
}

function CheckList<T extends string>({
  options,
  values,
  onChange,
}: {
  options: readonly { value: T; label: string; meta?: string }[];
  values: readonly T[];
  onChange(values: T[]): void;
}) {
  return (
    <div className="grid max-h-72 overflow-y-auto">
      {options.map((option) => {
        const checked = values.includes(option.value);
        return (
          <label className="menu-item" key={option.value}>
            <input
              checked={checked}
              className="size-3.5 accent-[var(--accent)]"
              onChange={() =>
                onChange(checked ? values.filter((value) => value !== option.value) : [...values, option.value])
              }
              type="checkbox"
            />
            <span className="truncate">{option.label}</span>
            {option.meta ? <span className="meta">{option.meta}</span> : null}
          </label>
        );
      })}
    </div>
  );
}

function SalaryFilter({ draft, onChange }: { draft: SearchDraft; onChange(draft: SearchDraft): void }) {
  const errorId = useId();
  const [raw, setRaw] = useState(draft.salaryMinUsdYear?.toString() ?? "");
  const [error, setError] = useState<string | null>(null);

  function commit(): void {
    const normalized = raw.trim().replace(/\s/g, "").replace(",", ".");
    if (normalized === "") {
      setError(null);
      onChange({ ...draft, salaryMinUsdYear: undefined });
      return;
    }
    const parsed = Number(normalized);
    if (!/^\d+(?:\.\d+)?$/.test(normalized) || !Number.isFinite(parsed) || parsed > MAX_SALARY_USD_YEAR) {
      setError(t("salaryInvalid"));
      return;
    }
    setError(null);
    onChange({ ...draft, salaryMinUsdYear: parsed });
  }

  function onKeyDown(event: KeyboardEvent<HTMLInputElement>): void {
    if (event.key === "Enter") {
      event.preventDefault();
      commit();
    }
  }

  return (
    <div className="grid gap-2 p-2">
      <label className="field">
        <span className="field-label">{t("salaryMinimum")}</span>
        <input
          aria-describedby={error ? errorId : undefined}
          aria-invalid={error ? true : undefined}
          className="input"
          data-autofocus
          inputMode="decimal"
          maxLength={16}
          onBlur={commit}
          onChange={(event) => setRaw(event.target.value)}
          onKeyDown={onKeyDown}
          placeholder={t("salaryMinimumPlaceholder")}
          value={raw}
        />
        <span className="field-hint">{t("salaryNormalizedHint")}</span>
        {error ? (
          <span className="field-error" id={errorId} role="alert">
            {error}
          </span>
        ) : null}
      </label>
      <label className="check">
        <input
          checked={draft.salaryKnownOnly}
          onChange={(event) => onChange({ ...draft, salaryKnownOnly: event.target.checked })}
          type="checkbox"
        />
        {t("salaryKnownOnly")}
      </label>
    </div>
  );
}

export function FilterBar({
  draft,
  disabled,
  onChange,
}: {
  draft: SearchDraft;
  disabled: boolean;
  onChange(draft: SearchDraft): void;
}) {
  const [skillQuery, setSkillQuery] = useState("");
  const [locationQuery, setLocationQuery] = useState("");
  const filterOptions = useQuery({
    enabled: !disabled,
    queryFn: getFilterOptions,
    queryKey: ["catalog", "filter-options"],
  });
  const skillSuggestions = useQuery({
    enabled: !disabled,
    queryFn: () => autocompleteSkills(skillQuery, 20),
    queryKey: ["catalog", "autocomplete", "skills", skillQuery],
  });
  const locationSuggestions = useQuery({
    enabled: !disabled,
    queryFn: () => autocompleteLocations(locationQuery, 20),
    queryKey: ["catalog", "autocomplete", "locations", locationQuery],
  });
  const chips = getActiveFilterChips(draft);

  const skills: FilterSuggestion[] = (skillSuggestions.data ?? [])
    .filter((suggestion) => !draft.skills.includes(suggestion.canonicalName))
    .map((suggestion) => ({ count: suggestion.count, label: suggestion.label, value: suggestion.canonicalName }));
  const locations: FilterSuggestion[] = (locationSuggestions.data ?? [])
    .filter((suggestion) => !draft.locations.includes(suggestion.canonicalValue))
    .map((suggestion) => ({
      count: suggestion.count,
      label: suggestion.label,
      secondaryLabel: locationKindLabels[suggestion.kind],
      value: suggestion.canonicalValue,
    }));

  return (
    <div aria-label={t("filters")} className="filter-bar" role="group">
      <FilterPopover activeCount={draft.skills.length} disabled={disabled} label={t("skillsFilter")} width={300}>
        <div className="p-1">
          <FilterAutocomplete
            disabled={disabled}
            isLoading={skillSuggestions.isFetching}
            label={t("skillsFilter")}
            onQueryChange={setSkillQuery}
            onSelect={(suggestion) => {
              onChange({ ...draft, skills: [...draft.skills, suggestion.value] });
              setSkillQuery("");
            }}
            placeholder={t("skillsPlaceholder")}
            query={skillQuery}
            suggestions={skills}
          />
        </div>
      </FilterPopover>
      <FilterPopover activeCount={draft.locations.length} disabled={disabled} label={t("locationsFilter")} width={300}>
        <div className="p-1">
          <FilterAutocomplete
            disabled={disabled}
            isLoading={locationSuggestions.isFetching}
            label={t("locationsFilter")}
            onQueryChange={setLocationQuery}
            onSelect={(suggestion) => {
              onChange({ ...draft, locations: [...draft.locations, suggestion.value] });
              setLocationQuery("");
            }}
            placeholder={t("locationsPlaceholder")}
            query={locationQuery}
            suggestions={locations}
          />
        </div>
      </FilterPopover>
      <FilterPopover activeCount={draft.remoteModes.length} disabled={disabled} label={t("workMode")}>
        <CheckList
          onChange={(remoteModes) => onChange({ ...draft, remoteModes })}
          options={(filterOptions.data?.remoteModes ?? remoteModeSchema.options).map((value) => ({
            value,
            label: remoteModeLabels[value],
          }))}
          values={draft.remoteModes}
        />
      </FilterPopover>
      <FilterPopover activeCount={draft.seniorities.length} disabled={disabled} label={t("seniority")}>
        <CheckList
          onChange={(seniorities) => onChange({ ...draft, seniorities })}
          options={(filterOptions.data?.seniorities ?? senioritySchema.options).map((value) => ({
            value,
            label: seniorityLabels[value],
          }))}
          values={draft.seniorities}
        />
      </FilterPopover>
      <FilterPopover activeCount={draft.employmentTypes.length} disabled={disabled} label={t("employment")}>
        <CheckList
          onChange={(employmentTypes) => onChange({ ...draft, employmentTypes })}
          options={(filterOptions.data?.employmentTypes ?? employmentTypeSchema.options).map((value) => ({
            value,
            label: employmentTypeLabels[value],
          }))}
          values={draft.employmentTypes}
        />
      </FilterPopover>
      <FilterPopover
        activeCount={(draft.salaryMinUsdYear === undefined ? 0 : 1) + (draft.salaryKnownOnly ? 1 : 0)}
        disabled={disabled}
        label={t("salary")}
      >
        <SalaryFilter draft={draft} onChange={onChange} />
      </FilterPopover>
      <FilterPopover
        activeCount={(draft.postedWithinDays === undefined ? 0 : 1) + (draft.freshness === "open" ? 0 : 1)}
        disabled={disabled}
        label={t("freshness")}
      >
        <div className="menu-label">{t("postedWithin")}</div>
        {[undefined, ...POSTED_WITHIN_OPTIONS].map((days) => (
          <button
            aria-pressed={draft.postedWithinDays === days}
            className="menu-item"
            key={days ?? "any"}
            onClick={() => onChange({ ...draft, postedWithinDays: days })}
            type="button"
          >
            <span className={`dot ${draft.postedWithinDays === days ? "dot-accent" : ""}`} aria-hidden="true" />
            {days === undefined ? t("postedAnyTime") : tf("postedWithinChip", { days })}
          </button>
        ))}
        <div className="menu-sep" />
        <div className="menu-label">{t("vacancyStatus")}</div>
        {(["open", "active", "all"] as const).map((freshness) => (
          <button
            aria-pressed={draft.freshness === freshness}
            className="menu-item"
            key={freshness}
            onClick={() => onChange({ ...draft, freshness })}
            title={t(
              freshness === "open"
                ? "freshnessOpenHint"
                : freshness === "active"
                  ? "freshnessActiveHint"
                  : "freshnessAllHint",
            )}
            type="button"
          >
            <span className={`dot ${draft.freshness === freshness ? "dot-accent" : ""}`} aria-hidden="true" />
            {t(freshness === "open" ? "freshnessOpen" : freshness === "active" ? "freshnessActive" : "freshnessAll")}
          </button>
        ))}
      </FilterPopover>
      <FilterPopover activeCount={draft.companies.length} disabled={disabled} label={t("companies")}>
        <form
          className="flex gap-1"
          onSubmit={(event) => {
            event.preventDefault();
            const input = event.currentTarget.elements.namedItem("company") as HTMLInputElement;
            const company = input.value.trim();
            if (
              company &&
              !draft.companies.some((value) => value.toLowerCase() === company.toLowerCase()) &&
              draft.companies.length < 20
            ) {
              onChange({ ...draft, companies: [...draft.companies, company] });
              input.value = "";
            }
          }}
        >
          <input
            className="input min-w-0 flex-1"
            aria-label={t("company")}
            placeholder={t("company")}
            name="company"
            maxLength={100}
            required
          />
          <button className="btn" type="submit" disabled={draft.companies.length >= 20}>
            {t("add")}
          </button>
        </form>
        <CheckList
          onChange={(companies) => onChange({ ...draft, companies })}
          options={draft.companies.map((value) => ({ label: value, value }))}
          values={draft.companies}
        />
      </FilterPopover>
      <FilterPopover activeCount={draft.sources.length} disabled={disabled} label={t("sources")}>
        {(filterOptions.data?.sources ?? []).length === 0 ? (
          <p className="px-2 py-1.5 text-[12px] text-[var(--text-tertiary)]">{t("sourcesLoading")}</p>
        ) : (
          <CheckList
            onChange={(sources) => onChange({ ...draft, sources })}
            options={(filterOptions.data?.sources ?? []).map(({ source, count }) => ({
              value: source,
              label: formatSourceLabel(source),
              meta: formatNumber(count),
            }))}
            values={draft.sources}
          />
        )}
      </FilterPopover>
      {chips.length > 0 ? (
        <>
          <span aria-hidden="true" className="mx-1 h-4 w-px bg-[var(--line)]" />
          <div aria-label={t("selectedFilters")} className="contents" role="group">
            {chips.map((chip) => (
              <span className="chip chip-accent" key={chip.id}>
                <span>{chip.label}</span>
                <button
                  aria-label={`${t("removeFilter")}: ${chip.label}`}
                  onClick={() => onChange(chip.remove(draft))}
                  type="button"
                >
                  <X aria-hidden="true" />
                </button>
              </span>
            ))}
          </div>
          <button
            className="link-button text-[12px]"
            onClick={() => onChange(resetSearchFilters(draft))}
            title={t("clearAllFiltersHint")}
            type="button"
          >
            {t("clearAllFilters")}
          </button>
        </>
      ) : null}
    </div>
  );
}
