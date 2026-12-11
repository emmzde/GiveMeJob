import { useMutation, useQueryClient } from "@tanstack/react-query";
import { toast } from "@/app/store/toastStore";
import { t } from "@/lib/i18n";

export function useAction(...scopes: string[]) {
  const cache = useQueryClient();
  const action = useMutation({
    mutationFn: (run: () => Promise<unknown>) => run(),
    onSuccess: () => Promise.all(scopes.map((scope) => cache.invalidateQueries({ queryKey: [scope] }))),
    onError: () => toast(t("actionFailed"), { tone: "bad" }),
  });
  return {
    busy: action.isPending,
    run: (fn: () => Promise<unknown>, done?: () => void) => action.mutate(fn, { onSuccess: done }),
  };
}
