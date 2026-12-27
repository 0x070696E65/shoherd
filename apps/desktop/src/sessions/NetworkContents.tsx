import { useQuery } from "@tanstack/react-query";
import { api, type NetworkPiece, type NetworkRow } from "../api";
import { Divided } from "../common/Divided";
import { formatTokens, type Text } from "../common/format";
import { useT, type Key, type Translator } from "../common/i18n";
import { failureText, type SIDES } from "./network";
import { FOLLOW_MS, KEEP_MS } from "./useReading";

const LABELS: Record<NetworkPiece["kind"], Key> = {
  prompt: "context.author.user",
  added: "network.content.added",
  result: "context.part.results",
  reply: "context.author.agent",
  thinking: "network.content.thinking",
  call: "network.content.call",
  input: "network.content.input",
  output: "network.content.output",
};

/** 1トークンあたり、少なくともこれだけ送っていれば、会話を始めから送り直したとみなす（バイト）。 */
const LEAST_PER_TOKEN = 0.25;

interface Props {
  session: string;
  row: NetworkRow;
  side: (typeof SIDES)[number];
  /** 並べる件数。残りは数だけを出す */
  max: number;
}

/** 送った内容か、受け取った内容。吹き出しの中に出す。 */
export function NetworkContents({ session, row, side, max }: Props) {
  const t = useT();
  const { action, live } = row;
  const { data, isPending } = useQuery({
    queryKey: ["network-contents", session, row.id, live],
    enabled: action.kind !== "other",
    staleTime: live ? 0 : Infinity,
    gcTime: KEEP_MS,
    refetchInterval: live && FOLLOW_MS,
    queryFn: () => api.networkContents(session, row),
  });
  if (action.kind === "other") return <p>{t("network.content.sealed")}</p>;
  // すぐに読めるので、読んでいることは示さない。
  if (isPending) return null;

  const history = side === "sent" && (data?.isWhole ?? isLarge(row));
  const pieces = data?.[side] ?? [];
  if (!pieces.length && !history) {
    return (
      <p>
        <Divided items={absence(row, side, t)} />
      </p>
    );
  }
  const rest = pieces.length - max;
  return (
    <dl className="network-contents">
      {history && <History row={row} />}
      {pieces.slice(0, max).map((piece, index) => {
        const order = index + 1;
        return <Piece key={order} piece={piece} isCommand={action.kind === "command"} />;
      })}
      {rest > 0 && <p>{t("network.content.more", { count: rest })}</p>}
    </dl>
  );
}

/** 会話を始めから送ったかが記録にないときは、大きさで見分ける。 */
const isLarge = ({ action, measured }: NetworkRow) =>
  action.kind === "model" &&
  (!measured || !action.input || measured.sent >= action.input * LEAST_PER_TOKEN);

/** 内容がない理由。 */
function absence({ action, live }: NetworkRow, side: Props["side"], t: Translator): Text {
  if (side === "sent") return t("network.content.unknown");
  if (action.kind === "model" && action.failure) return failureText(action.failure, t);
  return t(live ? "network.content.waiting" : "network.content.unknown");
}

function History({ row: { action } }: { row: NetworkRow }) {
  const t = useT();
  return (
    <div>
      <dt>{t("network.content.history")}</dt>
      {action.kind === "model" && action.input !== null && (
        <dd>{formatTokens(action.input)} tokens</dd>
      )}
    </div>
  );
}

function Piece({ piece, isCommand }: { piece: NetworkPiece; isCommand: boolean }) {
  const t = useT();
  const { kind, title, text } = piece;
  const label = isCommand && kind === "output" ? "network.content.printed" : LABELS[kind];
  const isEmpty = !text && ["result", "output"].includes(kind);
  return (
    <div>
      <dt>{t(label)}</dt>
      {title && <dd>{title}</dd>}
      {(text || isEmpty) && <dd className="text">{text || t("network.content.empty")}</dd>}
    </div>
  );
}
