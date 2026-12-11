import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState, type CSSProperties } from "react";
import { CheckCircle2, CircleAlert, FileUp, Trash2 } from "lucide-react";
import { useAppUiStore } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { ResourceState } from "@/components/ui/resource";
import { Dialog } from "@/components/ui/dialog";
import { careerApi, careerKeys, type ParsedResume } from "@/lib/career";
import { remoteModeSchema, senioritySchema, autocompleteSkills } from "@/lib/catalog";
import { t, type MessageKey } from "@/lib/i18n";
import { formatDate } from "@/lib/format";
import { getProfile, saveProfile, profileQueryKey, profileInputSchema, type UserProfile } from "@/lib/profile";
import { remoteModeLabels, seniorityLabels } from "@/features/feed/searchLabels";
import { profileFieldErrors, type ProfileFieldErrors } from "./profileValidation";
import { useAction } from "@/lib/useAction";
import { tauriAdapter } from "@/lib/tauri/adapter";

function values(raw: string) {
  return raw
    .split(/[,;\n]/)
    .map((s) => s.trim())
    .filter(Boolean);
}
function merge(raw: string, items: string[], limit: number) {
  const all = [...values(raw), ...items];
  return all
    .filter((s, i) => all.findIndex((x) => x.toLowerCase() === s.toLowerCase()) === i)
    .slice(0, limit)
    .join(", ");
}

function ProfileForm({ initial, parsed }: { initial: UserProfile | null; parsed?: ParsedResume }) {
  const [roles, setRoles] = useState(initial?.preferredRoles.join(", ") ?? "");
  const [skills, setSkills] = useState(initial?.skills.join(", ") ?? "");
  const [headline, setHeadline] = useState(initial?.headline ?? "");
  const [years, setYears] = useState(initial?.yearsExperience?.toString() ?? "");
  const [level, setLevel] = useState<string>(initial?.seniority ?? "");
  const [errors, setErrors] = useState<ProfileFieldErrors>({});
  const [search, setSearch] = useState("");
  const suggestions = useQuery({
    queryKey: ["catalog", "profile-skills", search],
    queryFn: () => autocompleteSkills(search, 8),
    enabled: !!search,
  });
  const cache = useQueryClient();
  const save = useMutation({
    mutationFn: saveProfile,
    onSuccess: (profile) => {
      cache.setQueryData(profileQueryKey, profile);
      void cache.invalidateQueries({ queryKey: ["career"] });
      toast(t("profileSaved"), { tone: "good" });
    },
  });
  function apply(p: ParsedResume) {
    setSkills(
      merge(
        skills,
        p.skills.map((s) => s.name),
        80,
      ),
    );
    setRoles(merge(roles, p.roles, 5));
    setHeadline(p.headline?.slice(0, 160) ?? headline);
    setYears(p.totalExperienceYears?.toString() ?? years);
    setLevel(p.seniority ?? level);
    toast(t("reviewBeforeSave"));
  }
  return (
    <form
      className="panel p-5 grid gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        const data = new FormData(e.currentTarget);
        const salary = data.get("salary");
        const result = profileInputSchema.safeParse({
          preferredRoles: values(roles),
          skills: values(skills),
          seniority: level || null,
          headline: headline.trim() || null,
          yearsExperience: years ? Number(years) : null,
          country: data.get("country")?.toString().trim() || null,
          city: data.get("city")?.toString().trim() || null,
          salaryMinUsdYear: salary ? Number(salary) : null,
          remoteModes: data.getAll("modes"),
        });
        if (!result.success) {
          setErrors(profileFieldErrors(result.error.issues));
          return;
        }
        setErrors({});
        save.mutate(result.data);
      }}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="section-title">{t("profile")}</h2>
        {parsed && (
          <Button size="sm" onClick={() => apply(parsed)}>
            {t("applyResume")}
          </Button>
        )}
      </div>
      <label className="field">
        {t("headline")}
        <input className="input" value={headline} onChange={(e) => setHeadline(e.target.value)} maxLength={160} />
      </label>
      <label className="field">
        {t("preferredRoles")}
        <input
          className="input"
          placeholder="Backend Engineer, Developer"
          value={roles}
          onChange={(e) => setRoles(e.target.value)}
          aria-invalid={!!errors.preferredRoles}
        />
        <span className="field-hint">{t("commaRoles")}</span>
      </label>
      <label className="field">
        {t("skills")}
        <textarea
          className="textarea"
          rows={3}
          value={skills}
          placeholder="Python, SQL, Docker"
          onChange={(e) => {
            setSkills(e.target.value);
            setSearch(
              e.target.value
                .split(/[,;\n]/)
                .at(-1)
                ?.trim() ?? "",
            );
          }}
          aria-invalid={!!errors.skills}
        />
      </label>
      {suggestions.data?.length && search ? (
        <div className="chips">
          {suggestions.data.map((s) => (
            <Button
              size="sm"
              key={s.canonicalName}
              onClick={() => {
                setSkills(merge(skills.slice(0, skills.length - search.length), [s.canonicalName], 80) + ", ");
                setSearch("");
              }}
            >
              {s.label}
            </Button>
          ))}
        </div>
      ) : null}
      <div className="grid grid-cols-2 gap-3">
        <label className="field">
          {t("seniority")}
          <select className="select" value={level} onChange={(e) => setLevel(e.target.value)}>
            <option value="">{t("profileNoValue")}</option>
            {senioritySchema.options.map((v) => (
              <option key={v} value={v}>
                {seniorityLabels[v]}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          {t("years")}
          <input
            className="input"
            type="number"
            min={0}
            max={70}
            step="any"
            value={years}
            onChange={(e) => setYears(e.target.value)}
          />
        </label>
        <label className="field">
          {t("country")}
          <input className="input" name="country" maxLength={100} defaultValue={initial?.country ?? ""} />
        </label>
        <label className="field">
          {t("city")}
          <input className="input" name="city" maxLength={100} defaultValue={initial?.city ?? ""} />
        </label>
      </div>
      <fieldset>
        <legend>{t("preferredWorkModes")}</legend>
        <div className="flex flex-wrap gap-4">
          {remoteModeSchema.options.map((mode) => (
            <label className="check" key={mode}>
              <input name="modes" type="checkbox" value={mode} defaultChecked={initial?.remoteModes.includes(mode)} />
              {remoteModeLabels[mode]}
            </label>
          ))}
        </div>
      </fieldset>
      <label className="field">
        {t("minimumSalary")}
        <input
          className="input"
          name="salary"
          type="number"
          step="any"
          min={0}
          max={10000000}
          defaultValue={initial?.salaryMinUsdYear ?? ""}
        />
      </label>
      {Object.entries(errors).map(([id, msg]) => (
        <p key={id} className="field-error" role="alert">
          {msg}
        </p>
      ))}
      {save.isError && (
        <p role="alert" className="field-error">
          {t("profileSaveError")}
        </p>
      )}
      <Button variant="primary" className="justify-self-start" disabled={save.isPending} type="submit">
        {t(save.isPending ? "savingProfile" : "saveProfile")}
      </Button>
    </form>
  );
}

export function ProfileScreen() {
  const profile = useQuery({ queryKey: profileQueryKey, queryFn: getProfile });
  const list = useQuery({ queryKey: careerKeys.resumes, queryFn: careerApi.listResumes });
  const resume = useQuery({ queryKey: careerKeys.resume, queryFn: careerApi.getResume });
  const checks = useQuery({ queryKey: careerKeys.analysis, queryFn: careerApi.resumeAnalysis });
  const [remove, setRemove] = useState<string | null>(null);
  const action = useAction("career");
  const open = useAppUiStore((s) => s.openStudio);
  const cache = useQueryClient();
  const {
    mutate: load,
    isPending,
    isError,
  } = useMutation({
    mutationFn: (path?: string) => (path ? careerApi.importResumeFile(path) : careerApi.pickResume()),
    onSuccess: (item) => {
      if (item) {
        cache.setQueryData(careerKeys.resume, item);
        void cache.invalidateQueries({ queryKey: ["career"] });
        toast(t("resumeImported"), { tone: "good" });
      }
    },
  });
  const [drag, setDrag] = useState(false);
  useEffect(() => {
    if (!tauriAdapter.isAvailable()) return;
    let active = true;
    const off = tauriAdapter.listen("tauri://drag-drop", (payload) => {
      setDrag(false);
      if (
        active &&
        !isPending &&
        payload &&
        typeof payload === "object" &&
        "paths" in payload &&
        Array.isArray(payload.paths) &&
        typeof payload.paths[0] === "string"
      )
        load(payload.paths[0]);
    });
    const listeners = [
      off,
      tauriAdapter.listen("tauri://drag-enter", () => setDrag(true)),
      tauriAdapter.listen("tauri://drag-leave", () => setDrag(false)),
    ];
    return () => {
      active = false;
      listeners.forEach((p) => void p.then((fn) => fn()).catch(() => undefined));
    };
  }, [load, isPending]);
  const p = resume.data?.parsed;
  return (
    <section className="screen">
      <header className="screen-header">
        <h1 className="screen-title">{t("navProfile")}</h1>
        <span className="screen-subtitle">{t("profilePrivacy")}</span>
      </header>
      <div className="screen-body screen-pad">
        <div className="screen-wide split-content">
          <div>
            <ResourceState queries={[profile]} />
            {profile.data !== undefined && <ProfileForm initial={profile.data} parsed={p} />}
          </div>
          <div className="grid gap-4 min-w-0">
            <button
              type="button"
              className="dropzone"
              data-active={drag}
              disabled={isPending}
              onClick={() => load(undefined)}
            >
              <FileUp />
              <strong>{t(isPending ? "loading" : "importResume")}</strong>
              <span className="muted">{t("dropResume")}</span>
            </button>
            {isError && (
              <p role="alert" className="callout callout-bad">
                {t("importError")}
              </p>
            )}
            <ResourceState queries={[list, resume, checks]} />
            {list.data?.map((r) => (
              <div key={r.id} className="flex items-center gap-2">
                <span className="truncate flex-1" title={r.fileName}>
                  {r.fileName}
                </span>
                <span className="faint">{formatDate(r.importedAt)}</span>
                {r.isPrimary ? (
                  <span className="badge badge-good">{t("primary")}</span>
                ) : (
                  <Button
                    size="sm"
                    disabled={action.busy}
                    onClick={() => action.run(() => careerApi.setPrimaryResume(r.id))}
                  >
                    {t("makePrimary")}
                  </Button>
                )}
                <Button
                  size="sm"
                  icon
                  variant="ghost"
                  aria-label={t("delete") + " " + r.fileName}
                  onClick={() => setRemove(r.id)}
                >
                  <Trash2 />
                </Button>
              </div>
            ))}
            {p && (
              <article className="panel p-5 grid gap-3">
                <h2 className="section-title">{p.headline || t("resume")}</h2>
                {p.warnings.map((w) => (
                  <p key={w} className="callout callout-warn">
                    {t(w as MessageKey) ?? w}
                  </p>
                ))}
                <div className="chips">
                  {p.skills.map((s) => (
                    <span className="chip" key={s.name}>
                      {s.name} ×{s.mentions}
                    </span>
                  ))}
                </div>
                <p>
                  {[
                    p.seniority && seniorityLabels[p.seniority],
                    p.totalExperienceYears != null ? t("years") + " " + p.totalExperienceYears : null,
                    ...p.languages,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </p>
                {p.experience.map((x, i) => (
                  <div key={i}>
                    <strong>{[x.title, x.company].filter(Boolean).join(" · ")}</strong>{" "}
                    <span className="muted">
                      {x.start} – {x.current ? t("present") : x.end}
                    </span>
                  </div>
                ))}
                {p.education.map((x, i) => (
                  <p key={i}>{[x.institution, x.degree ?? x.level, x.year].filter(Boolean).join(" · ")}</p>
                ))}
                <details>
                  <summary>{t("extracted")}</summary>
                  <p className="whitespace-pre-wrap mt-3">{resume.data?.text}</p>
                </details>
              </article>
            )}
            {checks.data && (
              <div className="panel p-5">
                <div className="flex gap-3 items-center">
                  <div className="score-ring" style={{ "--value": checks.data.score } as CSSProperties}>
                    <span>{checks.data.score}</span>
                  </div>
                  <h2 className="section-title">{t("offlineReview")}</h2>
                </div>
                {checks.data.checks.map((c) => (
                  <div key={c.code} className="check-row" data-status={c.status}>
                    {c.status === "pass" ? (
                      <CheckCircle2 aria-label={t("passed")} />
                    ) : (
                      <CircleAlert aria-label={t("needsWork")} />
                    )}{" "}
                    {t(c.code as MessageKey) ?? c.code}
                    <span className="ml-auto tabular">{c.value}</span>
                  </div>
                ))}
                <Button variant="emmy" onClick={() => open("review")}>
                  {t("studioReview")}
                </Button>
              </div>
            )}
          </div>
        </div>
      </div>
      <Dialog
        open={!!remove}
        title={t("deleteResume")}
        onClose={() => setRemove(null)}
        footer={
          <Button
            variant="danger"
            disabled={action.busy}
            onClick={() =>
              remove &&
              action.run(
                () => careerApi.deleteResume(remove),
                () => setRemove(null),
              )
            }
          >
            {t("delete")}
          </Button>
        }
      >
        {list.data?.find((r) => r.id === remove)?.fileName}
      </Dialog>
    </section>
  );
}
