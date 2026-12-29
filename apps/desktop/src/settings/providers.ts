import { useQuery } from "@tanstack/react-query";
import { api, type Effort, type Harness, type Maker, type Model, type Provider } from "../api";

export const PROVIDERS = ["providers"];

/** CLI に聞くので数秒かかる。使う画面を開いている間だけ調べ、しばらくは前の結果を使う。 */
export const useProviders = (enabled: boolean) =>
  useQuery({
    queryKey: PROVIDERS,
    queryFn: api.providers,
    enabled,
    staleTime: 30_000,
    gcTime: Infinity,
  });

export const PROVIDER_NAMES: Record<Harness, string> = {
  "claude-code": "Claude Code",
  codex: "Codex",
  agy: "Antigravity",
  grok: "Grok Build",
  opencode: "OpenCode",
};

/** 入っていないか。設定で決めた場所にコマンドがないだけなら、入っている。 */
export const isMissing = ({ installed, foundCommand }: Provider) => !installed && !foundCommand;

/** 選んだツール、モデル、深さ。モデルの一覧が取れなければ、ツールの標準のものを使う。 */
export interface Selection {
  provider: Provider;
  model: Model | undefined;
  effort: Effort | null;
}

/** 効果音やアイコンを、今すぐ頼めるもの。 */
export const canAsk = (provider: Provider) =>
  provider.canCreate && provider.installed && provider.signedIn !== false;

/** 前に選んだものを使う。なくなったモデルや深さは、そのツールの標準のものに替える。 */
export function select(providers: Provider[], saved: Maker | null): Selection | undefined {
  const ready = providers.filter(canAsk);
  const isSaved = (one: Provider) => one.harness === saved?.harness && one.home === saved.home;
  const provider = ready.find(isSaved) ?? ready[0];
  if (!provider) return undefined;
  const wanted = isSaved(provider) ? saved : null;
  const { models } = provider;
  const model =
    models.find((one) => one.id === wanted?.model) ??
    models.find((one) => one.suggested) ??
    models[0];
  return { provider, model, effort: suitable(model, wanted?.effort ?? null) };
}

/** 選べない深さなら、そのモデルの標準のものにする。 */
export const suitable = (model: Model | undefined, effort: Effort | null) =>
  effort && model?.efforts.includes(effort) ? effort : (model?.defaultEffort ?? null);

export const makerOf = ({ provider, model, effort }: Selection): Maker => ({
  harness: provider.harness,
  home: provider.home,
  model: model?.id ?? null,
  effort,
});

/** 加えたアカウントは、フォルダの名前で見分ける。 */
export const accountName = (home: string) => home.split("/").findLast(Boolean) ?? home;
