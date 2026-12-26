import { useIsMutating, useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api, type Harness, type LoginResult, type Provider } from "../api";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { accountName, PROVIDER_NAMES, PROVIDERS } from "./providers";

/** ブラウザに出るコードを貼り付けて終えることがあるツール。ほかは、ブラウザだけで終わる */
const WITH_CODE: Harness[] = ["claude-code", "grok"];

const keyOf = ({ harness, home }: Provider) => ["login", harness, home];

const nameOf = ({ harness, home }: Provider) =>
  home ? accountName(home) : PROVIDER_NAMES[harness];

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
  const name = nameOf(account);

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

/** ブラウザに出たコードを貼り付ける欄。待っている間だけ出す。 */
export function LoginCode({ account }: { account: Provider }) {
  const isLoggingIn = useIsLoggingIn(account);
  return isLoggingIn && WITH_CODE.includes(account.harness) && <CodeForm account={account} />;
}

function CodeForm({ account }: { account: Provider }) {
  const t = useT();
  const toast = useToast();
  const { harness, home } = account;
  const [code, setCode] = useState("");
  const { mutate, isPending } = useMutation({
    mutationFn: () => api.enterLoginCode(harness, home, code),
    networkMode: "always",
  });
  const send = () =>
    // 確認が済めば、成功でも失敗でもログインが終わり、この欄は消える。
    mutate(undefined, {
      onSuccess: (isChecked) => {
        setCode("");
        if (!isChecked) toast(t("providers.codeRejected"));
      },
    });
  return (
    <form
      className="provider-field login-code"
      onSubmit={(event) => {
        event.preventDefault();
        send();
      }}
    >
      <span aria-hidden>{t("providers.code")}</span>
      <input
        className="field mono"
        aria-label={t("providers.codeOf", { name: nameOf(account) })}
        placeholder={t("providers.codeHint")}
        autoComplete="off"
        spellCheck={false}
        autoFocus
        disabled={isPending}
        value={code}
        onChange={(event) => setCode(event.target.value)}
      />
      <button type="submit" className="btn" disabled={isPending || code.trim() === ""}>
        {t(isPending ? "providers.checking" : "providers.sendCode")}
      </button>
    </form>
  );
}
