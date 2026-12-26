import { useIsMutating, useMutation, useQueryClient } from "@tanstack/react-query";
import { api, type LoginResult, type Provider } from "../api";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { accountName, PROVIDER_NAMES, PROVIDERS } from "./providers";

const keyOf = ({ harness, home }: Provider) => ["login", harness, home];

/** ほかの画面に移って戻っても、待っていることを覚えておく。 */
export const useIsLoggingIn = (account: Provider | null | undefined) =>
  useIsMutating({ mutationKey: account ? keyOf(account) : ["login", null] }) > 0;

/** 待っている間は「やめる」、ログインしていなければ「ログイン」。どちらでもなければ何も出さない。 */
export function LoginButton({ account }: { account: Provider }) {
  const t = useT();
  const toast = useToast();
  const client = useQueryClient();
  const isLoggingIn = useIsLoggingIn(account);
  const { harness, home } = account;
  const name = home ? accountName(home) : PROVIDER_NAMES[harness];

  const finish = (result: LoginResult) => {
    if (result === "failed") toast(t("providers.loginFailed", { name }));
    if (result === "timed-out") toast(t("providers.loginTimedOut", { name }));
    if (result === "signed-in") {
      // 調べ直すのに数秒かかるので、先に見せる。
      const isSame = (one: Provider) => one.harness === harness && one.home === home;
      client.setQueryData<Provider[]>(PROVIDERS, (all) =>
        all?.map((one) => (isSame(one) ? { ...one, signedIn: true } : one)),
      );
    }
    void client.invalidateQueries({ queryKey: PROVIDERS });
  };
  const { mutate } = useMutation({
    mutationKey: keyOf(account),
    mutationFn: () => api.login(harness, home),
    networkMode: "always",
    onSuccess: finish,
    onError: () => finish("failed"),
  });

  if (isLoggingIn) {
    return (
      <button
        type="button"
        className="btn"
        aria-label={t("providers.cancelLoginOf", { name })}
        // 「ログイン」を2度押しただけで、やめないようにする。
        onClick={(event) => event.detail < 2 && void api.cancelLogin(harness)}
      >
        {t("providers.cancelLogin")}
      </button>
    );
  }
  const canLogin =
    account.installed && account.signedIn === false && (account.exists || home === null);
  if (!canLogin) return null;
  return (
    <button
      type="button"
      className="btn"
      aria-label={t("providers.loginTo", { name })}
      // 2度押しても、ブラウザを2つ開かない。
      onClick={(event) => event.detail < 2 && mutate()}
    >
      {t("providers.login")}
    </button>
  );
}
