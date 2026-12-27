import { useReducer, type ReactNode } from "react";
import type { Created, Info, Maker, Provider } from "../api";
import { useNow } from "../common/clock";
import { formatDuration } from "../common/format";
import { useT } from "../common/i18n";
import { isEnter } from "../common/keys";
import { useToast } from "../common/toast";
import { StatusIcon } from "../sessions/StatusIcon";
import { change, type Creation, type Sent } from "./creation";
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
  const [state, dispatch] = useReducer(change<T>, { request: "" } satisfies Creation<T>);
  const { request, sent, failed, created } = state;

  const isReady = !sent && selection !== undefined && request.trim() !== "";
  const make = async (refine: boolean) => {
    if (!isReady) return;
    const model = selection.model?.name ?? t("creator.standard");
    dispatch({ type: "send", model, at: Date.now() });
    try {
      dispatch({ type: "succeed", made: await create(makerOf(selection), request, refine) });
    } catch (error) {
      dispatch({ type: "fail" });
      fail(error);
    }
  };
  const title = created?.made.name || t(`${kind}.untitled`);
  const maker = created && modelName(providers, created.made.model);
  const use = () =>
    adopt().then(() => {
      onAdopt(title);
      dispatch({ type: "adopt" });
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
        onChange={(event) => dispatch({ type: "write", text: event.target.value })}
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
          {t(`${kind}.make`)}
        </button>
      </div>
      {failed && (
        <div className="creator-result">
          <span className="creator-text">
            <Asked text={failed} />
            <span className="setting-note">{t("creator.failed")}</span>
          </span>
        </div>
      )}
      {sent && <Working kind={kind} sent={sent} />}
      {/* 頼んでいる間は、前の案の場所に出す。 */}
      {created && !sent && (
        <div className="creator-result" role="status">
          {children(created.made, title)}
          <span className="creator-text">
            {t("creator.created", { name: title })}
            <span className="setting-note creator-source divided">
              <span title={created.text}>{created.text}</span>
              {maker && <span>{maker}</span>}
            </span>
          </span>
          <button type="button" className="btn" onClick={use}>
            {t(`${kind}.adopt`)}
          </button>
        </div>
      )}
    </form>
  );
}

/** 頼んだ文、相手、かかっている時間。できると、同じ場所が案に変わる。 */
function Working({ kind, sent }: { kind: "sound" | "icon"; sent: Sent }) {
  const t = useT();
  const now = useNow(true);
  return (
    <div className="creator-result">
      <span className={kind === "icon" ? "creator-mark icon-large" : "creator-mark"}>
        <StatusIcon status="running" />
      </span>
      <span className="creator-text">
        <Asked text={sent.text} />
        <span className="setting-note creator-source divided">
          <span role="status">{t(`${kind}.working`)}</span>
          <span>{sent.model}</span>
          <span className="duration">{formatDuration(now - sent.startedAt)}</span>
        </span>
      </span>
    </div>
  );
}

function Asked({ text }: { text: string }) {
  return (
    <span className="creator-asked" title={text}>
      {text}
    </span>
  );
}

/** 実際に作ったモデルの名前。一覧になければ ID で示す。 */
function modelName(providers: Provider[] | undefined, id: string | null) {
  const models = providers?.flatMap((provider) => provider.models);
  return models?.find((model) => model.id === id)?.name ?? id;
}
