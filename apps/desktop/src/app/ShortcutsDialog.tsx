import { useAppUiStore } from "@/app/store/appUiStore";
import { Kbd } from "@/components/ui/controls";
import { Dialog } from "@/components/ui/dialog";
import { t } from "@/lib/i18n";
import type { MessageKey } from "@/lib/i18n";

const groups: ReadonlyArray<{ title: MessageKey; items: ReadonlyArray<{ keys: string[]; label: MessageKey }> }> = [
  {
    title: "shortcutsGeneral",
    items: [
      { keys: ["Ctrl", "K"], label: "commandPalette" },
      { keys: ["Ctrl", "E"], label: "openEmmy" },
      { keys: ["Ctrl", "1…8"], label: "shortcutScreens" },
      { keys: ["Ctrl", ","], label: "navSettings" },
      { keys: ["?"], label: "keyboardShortcuts" },
    ],
  },
  {
    title: "shortcutsJobs",
    items: [
      { keys: ["/"], label: "shortcutFocusSearch" },
      { keys: ["J"], label: "shortcutNextJob" },
      { keys: ["K"], label: "shortcutPreviousJob" },
      { keys: ["S"], label: "shortcutTrackJob" },
      { keys: ["O"], label: "shortcutOpenPosting" },
      { keys: ["C"], label: "shortcutCompare" },
      { keys: ["Esc"], label: "shortcutCloseDetail" },
    ],
  },
  {
    title: "shortcutsBoard",
    items: [
      { keys: ["N"], label: "newApplication" },
      { keys: ["Alt", "←/→"], label: "shortcutMoveStage" },
    ],
  },
];

export function ShortcutsDialog() {
  const open = useAppUiStore((state) => state.shortcutsOpen);
  const setOpen = useAppUiStore((state) => state.setShortcutsOpen);
  return (
    <Dialog onClose={() => setOpen(false)} open={open} title={t("keyboardShortcuts")}>
      <div className="grid gap-5 pt-1">
        {groups.map((group) => (
          <section className="grid gap-1.5" key={group.title}>
            <h3 className="m-0 text-[12px] font-medium text-[var(--text-tertiary)]">{t(group.title)}</h3>
            {group.items.map((item) => (
              <div className="flex items-center justify-between gap-4 text-[13px] text-[var(--text)]" key={item.label}>
                <span>{t(item.label)}</span>
                <span className="flex gap-1">
                  {item.keys.map((key) => (
                    <Kbd key={key}>{key}</Kbd>
                  ))}
                </span>
              </div>
            ))}
          </section>
        ))}
      </div>
    </Dialog>
  );
}
