import { useState, type ReactNode } from "react";
import type { Created, Info, Maker, Provider } from "../api";
import { useT } from "../common/i18n";
import { isEnter } from "../common/keys";
import { useToast } from "../common/toast";
import { ModelPicker } from "./ModelPicker";
import { makerOf, select, useProviders } from "./providers";

interface Props<T> {
  /** 文の種類。`sound.*` か `icon.*` を使う */
  kind: "sound" | "icon";
  icons: Info["toolIcons"];
  /** この項目を開いているか */
  isShown: boolean;
  /** 前に選んだツールとモデル */
  saved: Maker | null;
  onSelect: (maker: Maker) => void;
  /** `refine` なら、今の案を直す */
  create: (maker: Maker, request: string, refine: boolean) => Promise<T>;
  canRefine?: boolean;
  /** できたものを試す部品 */
  children: (created: T, title: string) => ReactNode;
  adopt: () => Promise<unknown>;
  onAdopt: (name: string) => void;
  fail: (error: unknown) => void;
}

/** 言葉で頼んで、AI に作ってもらう。使うと決めるまで、今のものは変わらない。 */
export function Creator<T extends Created>(props: Props<T>) {
  const { kind, create, canRefine = false, children, adopt, onAdopt, fail } = props;
  const t = useT();
  const toast = useToast();
  const { data, isError } = useProviders(props.isShown);
  const providers = isError ? [] : data;
  const selection = providers && select(providers, props.saved);
  const [request, setRequest] = useState("");
  const [working, setWorking] = useState(false);
  const [created, setCreated] = useState<T>();

  const isReady = !working && selection !== undefined && request.trim() !== "";
  const make = async (refine: boolean) => {
    if (!isReady) return;
    setWorking(true);
    try {
      setCreated(await create(makerOf(selection), request, refine));
    } catch (error) {
      fail(error);
    }
    setWorking(false);
  };
  const title = created?.name || t(`${kind}.untitled`);
  const use = () =>
    adopt().then(() => {
      onAdopt(title);
      setCreated(undefined);
      toast(t(`${kind}.adopted`, { name: title }));
    }, fail);

  if (providers && !selection) return <p className="setting-note">{t(`${kind}.noMaker`)}</p>;
  const field = `${kind}-request`;
  return (
    <form
      className="creator"
      onSubmit={(event) => {
        event.preventDefault();
        void make(false);
      }}
    >
      <label className="setting-label" htmlFor={field}>
        {t(`${kind}.create`)}
      </label>
      <div className="setting-note">{t(`${kind}.createNote`)}</div>
      <textarea
        id={field}
        className="field"
        rows={2}
        maxLength={500}
        placeholder={t(`${kind}.example`)}
        value={request}
        disabled={working}
        onChange={(event) => setRequest(event.target.value)}
        onKeyDown={(event) => {
          // Shift を押していれば改行する。
          if (!isEnter(event) || event.shiftKey) return;
          event.preventDefault();
          event.currentTarget.form?.requestSubmit();
        }}
      />
      <div className="creator-actions">
        {selection ? (
          <ModelPicker
            providers={providers}
            value={selection}
            icons={props.icons}
            disabled={working}
            onSelect={props.onSelect}
          />
        ) : (
          <span className="setting-note">{t("providers.checking")}</span>
        )}
        {canRefine && created && (
          <button type="button" className="btn" disabled={!isReady} onClick={() => make(true)}>
            {t("creator.refine")}
          </button>
        )}
        <button type="submit" className="btn" disabled={!isReady}>
          {t(working ? `${kind}.working` : `${kind}.make`)}
        </button>
      </div>
      {created && (
        <div className="creator-result" role="status">
          <span>
            {t("creator.created", { name: title })}
            <span className="setting-note">{modelName(providers, created.model)}</span>
          </span>
          {children(created, title)}
          <button type="button" className="btn" disabled={working} onClick={use}>
            {t(`${kind}.adopt`)}
          </button>
        </div>
      )}
    </form>
  );
}

/** 実際に作ったモデルの名前。一覧になければ ID で示す。 */
function modelName(providers: Provider[] | undefined, id: string | null) {
  const models = providers?.flatMap((provider) => provider.models);
  return models?.find((model) => model.id === id)?.name ?? id;
}
