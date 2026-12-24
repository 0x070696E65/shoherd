import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api, type Harness, type Settings } from "../api";
import { describeError } from "../common/errors";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { Card, Row, Toggle } from "./fields";

const NAMES: Record<Harness, string> = { "claude-code": "Claude Code", codex: "Codex" };

interface Props {
  settings: Settings;
  change: (patch: Partial<Settings>) => void;
}

export function SoundCard({ settings, change }: Props) {
  const t = useT();
  const toast = useToast();
  const fail = (error: unknown) => toast(t("sound.failed", { reason: describeError(error, t) }));
  const { completionSound, useCustomSound, customSound } = settings;

  return (
    <Card title={t("settings.soundCard")}>
      <Toggle
        label={t("settings.sound")}
        note={t("settings.soundNote")}
        checked={completionSound}
        onChange={(checked) => change({ completionSound: checked })}
      />
      <Row label={t("sound.choice")}>
        {(id) => (
          <>
            <button type="button" className="btn" onClick={() => api.previewSound().catch(fail)}>
              {t("settings.preview")}
            </button>
            <select
              id={id}
              className="field"
              value={useCustomSound && customSound !== null ? "custom" : "standard"}
              onChange={(event) => change({ useCustomSound: event.target.value === "custom" })}
            >
              <option value="standard">{t("sound.standard")}</option>
              {customSound !== null && <option value="custom">{customSound}</option>}
            </select>
          </>
        )}
      </Row>
      <Creator
        fail={fail}
        onAdopt={(name) => change({ customSound: name, useCustomSound: true })}
      />
    </Card>
  );
}

interface CreatorProps {
  fail: (error: unknown) => void;
  onAdopt: (name: string) => void;
}

/** 言葉で頼んで、効果音を作ってもらう。使うと決めるまで、今の音は変わらない。 */
function Creator({ fail, onAdopt }: CreatorProps) {
  const t = useT();
  const toast = useToast();
  const { data, isError } = useQuery({
    queryKey: ["sound-makers"],
    queryFn: api.soundMakers,
    gcTime: 0,
  });
  const makers = isError ? [] : data;
  const [chosen, setChosen] = useState<Harness>();
  const [request, setRequest] = useState("");
  const [working, setWorking] = useState(false);
  const [created, setCreated] = useState<string>();

  const maker = chosen ?? makers?.[0];
  const create = async () => {
    if (!maker) return;
    setWorking(true);
    setCreated(undefined);
    try {
      const { name } = await api.createSound(maker, request);
      setCreated(name || t("sound.untitled"));
      await api.previewCreatedSound();
    } catch (error) {
      fail(error);
    }
    setWorking(false);
  };
  const adopt = (name: string) =>
    api.adoptSound().then(() => {
      onAdopt(name);
      setCreated(undefined);
      toast(t("sound.adopted", { name }));
    }, fail);

  if (makers?.length === 0) return <p className="setting-note">{t("sound.noMaker")}</p>;
  return (
    <form
      className="sound-creator"
      onSubmit={(event) => {
        event.preventDefault();
        void create();
      }}
    >
      <label className="setting-label" htmlFor="sound-request">
        {t("sound.create")}
      </label>
      <div className="setting-note">{t("sound.createNote")}</div>
      <textarea
        id="sound-request"
        className="field"
        rows={2}
        maxLength={500}
        placeholder={t("sound.example")}
        value={request}
        disabled={working}
        onChange={(event) => setRequest(event.target.value)}
      />
      <div className="sound-actions">
        <select
          className="field"
          aria-label={t("sound.maker")}
          value={maker}
          disabled={working || !makers}
          onChange={(event) => setChosen(event.target.value as Harness)}
        >
          {makers?.map((harness) => (
            <option key={harness} value={harness}>
              {NAMES[harness]}
            </option>
          ))}
        </select>
        <button type="submit" className="btn" disabled={working || !maker || !request.trim()}>
          {t(working ? "sound.working" : "sound.make")}
        </button>
      </div>
      {created !== undefined && (
        <div className="sound-created" role="status">
          <span>{t("sound.created", { name: created })}</span>
          <button
            type="button"
            className="btn"
            onClick={() => api.previewCreatedSound().catch(fail)}
          >
            {t("sound.again")}
          </button>
          <button type="button" className="btn" onClick={() => adopt(created)}>
            {t("sound.adopt")}
          </button>
        </div>
      )}
    </form>
  );
}
