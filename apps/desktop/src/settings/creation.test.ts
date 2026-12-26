import { expect, test } from "vitest";
import { change, type Change, type Creation } from "./creation";

const run = (...events: Change<string>[]) =>
  events.reduce<Creation<string>>(change, { request: "" });
const write = (text: string): Change<string> => ({ type: "write", text });
const send: Change<string> = { type: "send", model: "Sonnet 5.6", at: 5 };
const succeed = (made: string): Change<string> => ({ type: "succeed", made });
const fail: Change<string> = { type: "fail" };

test("頼むと入力欄が空になり、できた案にもとの文が付く", () => {
  const sent = { text: "鈴", model: "Sonnet 5.6", startedAt: 5 };
  expect(run(write("鈴"), send)).toMatchObject({ request: "", sent });
  const made = run(write("鈴"), send, write("太鼓"), succeed("りん"));
  expect(made).toEqual({ request: "太鼓", created: { made: "りん", text: "鈴" } });
  expect(change(made, { type: "adopt" })).toMatchObject({ request: "太鼓", created: undefined });
});

// specs/Creation.tla の SentIsKept、DraftIsKept、MadeIsKept
test("失敗しても、頼んだ文、書きかけの文、前の案をなくさない", () => {
  const before = [write("鈴"), send, succeed("りん"), write("太鼓"), send];
  const created = { made: "りん", text: "鈴" };
  expect(run(...before, fail)).toEqual({ request: "太鼓", created });
  expect(run(...before, write(" \n"), fail)).toEqual({ request: "太鼓", created });
  const kept = run(...before, write("笛"), fail);
  expect(kept).toEqual({ request: "笛", failed: "太鼓", created });
  expect(change(kept, send).failed).toBeUndefined();
});
