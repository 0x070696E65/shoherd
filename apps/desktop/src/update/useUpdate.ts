import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type Update } from "../api";
import { describeError } from "../common/errors";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";

const UPDATE = ["update"];
/** 自動で見つけたことと、入れ替えの進み具合を、取りに行く間隔 */
const [WAITING, INSTALLING] = [5000, 300];

/** アプリの版と、その更新。 */
export function useUpdate() {
  const t = useT();
  const toast = useToast();
  const client = useQueryClient();
  const { data: update } = useQuery({
    queryKey: UPDATE,
    queryFn: api.update,
    staleTime: 0,
    refetchInterval: ({ state }) => (state.data?.progress == null ? WAITING : INSTALLING),
  });
  const show = (next: (last: Update) => Update) =>
    client.setQueryData<Update>(UPDATE, (last) => last && next(last));

  const check = useMutation({
    mutationFn: api.checkUpdate,
    networkMode: "always",
    onSuccess: (found) => show(() => found),
    onError: () => toast(t("update.checkFailed")),
  });
  // うまくいけば、アプリごと開き直す。
  const install = useMutation({
    mutationFn: api.installUpdate,
    networkMode: "always",
    onMutate: async () => {
      // 押す前に頼んでいた答えで、押せる表示に戻さない。
      await client.cancelQueries({ queryKey: UPDATE });
      show((last) => ({ ...last, progress: 0 }));
    },
    onError: (error) => {
      toast(t("update.failed", { reason: describeError(error, t) }));
      show((last) => ({ ...last, progress: null }));
    },
  });
  return { update, check, install };
}
