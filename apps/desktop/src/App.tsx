import { Activity, Settings } from "lucide-react";
import { useEffect, useState } from "react";
import { fetchLogSources, type LogSource } from "./logSources";

const TABS = ["セッション", "ストレージ", "会話メモリ", "会話履歴"] as const;
type Tab = (typeof TABS)[number] | "設定";

export default function App() {
  const [tab, setTab] = useState<Tab>("セッション");

  return (
    <>
      <nav className="app-nav" aria-label="メイン">
        <div className="brand">
          <Activity size={20} strokeWidth={1.8} aria-hidden />
          Capataz
        </div>
        <div className="tabs">
          {TABS.map((name) => (
            <button
              key={name}
              type="button"
              className="tab"
              aria-current={tab === name ? "page" : undefined}
              onClick={() => setTab(name)}
            >
              {name}
            </button>
          ))}
        </div>
        <button
          type="button"
          className="tab settings"
          aria-label="設定"
          title="設定"
          aria-current={tab === "設定" ? "page" : undefined}
          onClick={() => setTab("設定")}
        >
          <Settings size={18} strokeWidth={1.7} aria-hidden />
        </button>
      </nav>
      <main>{tab === "セッション" ? <LogSources /> : <p className="sub">{tab}は準備中です。</p>}</main>
    </>
  );
}

function LogSources() {
  const [sources, setSources] = useState<LogSource[]>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    fetchLogSources().then(setSources, (reason) => setError(String(reason)));
  }, []);

  if (error) return <p role="alert">ログの保存先を確認できませんでした: {error}</p>;
  if (!sources) return <p className="sub">ログの保存先を確認しています…</p>;

  return (
    <>
      <h1>ログの保存先</h1>
      <ul className="sources">
        {sources.map((source) => (
          <li key={source.harness}>
            <strong>{source.label}</strong>
            <span>{describe(source)}</span>
            <code className="sub">{source.path}</code>
          </li>
        ))}
      </ul>
    </>
  );
}

function describe(source: LogSource) {
  switch (source.state) {
    case "found": {
      const count = `ログ ${source.log_files.toLocaleString()} 件`;
      return source.unreadable ? `${count}（読めない項目 ${source.unreadable} 件）` : count;
    }
    case "missing":
      return "見つかりません";
    case "unreadable":
      return `読めません: ${source.reason}`;
  }
}
