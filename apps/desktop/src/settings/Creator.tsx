import { useQuery } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { api, type Harness } from "../api";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { HARNESS_NAMES } from "../sessions/text";

interface Props<T> {
  /** 文の種類。`sound.*` か `icon.*` を使う */
  kind: "sound" | "icon";
  /** `refine` なら、今の案を直す */
  create: (maker: Harness, request: string, refine: boolean) => Promise<T>;
  canRefine?: boolean;
  /** できたものを試す部品 */
  children: (created: T, title: string) => ReactNode;
  adopt: () => Promise<unknown>;
  onAdopt: (name: string) => void;
  fail: (error: unknown) => void;
}

/** 言葉で頼んで、AI に作ってもらう。使うと決めるまで、今のものは変わらない。 */
export function Creator<T extends { name: string }>(props: Props<T>) {
  const { kind, create, canRefine = false, children, adopt, onAdopt, fail } = props;
  const t = useT();
  const toast = useToast();
  const { data, isError } = useQuery({
    queryKey: ["designers"],
    queryFn: api.designers,
    gcTime: 0,
  });
  const makers = isError ? [] : data;
  const [chosen, setChosen] = useState<Harness>();
  const [request, setRequest] = useState("");
  const [working, setWorking] = useState(false);
  const [created, setCreated] = useState<T>();

  const maker = chosen ?? makers?.[0];
  const isReady = !working && maker !== undefined && request.trim() !== "";
  const make = async (refine: boolean) => {
    if (!isReady) return;
    setWorking(true);
    try {
      setCreated(await create(maker, request, refine));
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

  if (makers?.length === 0) return <p className="setting-note">{t(`${kind}.noMaker`)}</p>;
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
      />
      <div className="creator-actions">
        <select
          className="field"
          aria-label={t("creator.maker")}
          value={maker}
          disabled={working || !makers}
          onChange={(event) => setChosen(event.target.value as Harness)}
        >
          {makers?.map((harness) => (
            <option key={harness} value={harness}>
              {HARNESS_NAMES[harness]}
            </option>
          ))}
        </select>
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
          <span>{t("creator.created", { name: title })}</span>
          {children(created, title)}
          <button type="button" className="btn" disabled={working} onClick={use}>
            {t(`${kind}.adopt`)}
          </button>
        </div>
      )}
    </form>
  );
}
