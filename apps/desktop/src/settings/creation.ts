/** 頼んでいる文と、頼んだ相手。 */
export interface Sent {
  text: string;
  model: string;
  startedAt: number;
}

/** 効果音かアイコンを頼む欄の状態。書いた文をなくさない決まりは specs/Creation.tla */
export interface Creation<T> {
  /** 入力欄の文。頼んでいる間も、次の文を書ける */
  request: string;
  sent?: Sent;
  /** 失敗した文。次の文を書き始めていて、入力欄に戻せなかったときだけ残す */
  failed?: string;
  created?: { made: T; text: string };
}

export type Change<T> =
  | { type: "write"; text: string }
  | { type: "send"; model: string; at: number }
  | { type: "succeed"; made: T }
  | { type: "fail" }
  | { type: "adopt" };

export function change<T>(state: Creation<T>, event: Change<T>): Creation<T> {
  const { request, sent, created } = state;
  switch (event.type) {
    case "write":
      return { ...state, request: event.text };
    case "send":
      return {
        request: "",
        sent: { text: request, model: event.model, startedAt: event.at },
        created,
      };
    case "succeed":
      return { request, created: { made: event.made, text: sent?.text ?? "" } };
    case "fail":
      return request.trim() === ""
        ? { request: sent?.text ?? "", created }
        : { request, failed: sent?.text, created };
    case "adopt":
      return { ...state, created: undefined };
  }
}
