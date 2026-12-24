import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";
import { useT } from "./i18n";

interface Toast {
  id: number;
  text: string;
  undo?: () => void;
}

type ShowToast = (text: string, undo?: () => void) => void;

const ToastContext = createContext<ShowToast>(() => {});
export const useToast = () => useContext(ToastContext);

const PLAIN_MS = 2800;

export function ToastProvider({ children }: { children: ReactNode }) {
  const t = useT();
  const [toast, setToast] = useState<Toast>();
  const show = useCallback<ShowToast>((text, undo) => {
    setToast((last) => ({ id: (last?.id ?? 0) + 1, text, undo }));
  }, []);

  useEffect(() => {
    if (!toast || toast.undo) return;
    const timer = setTimeout(() => setToast(undefined), PLAIN_MS);
    return () => clearTimeout(timer);
  }, [toast]);

  return (
    <ToastContext value={show}>
      {children}
      <div className="toast" role="status" hidden={!toast}>
        {toast?.text}
        {toast?.undo && (
          <>
            <button
              type="button"
              onClick={() => {
                setToast(undefined);
                toast.undo?.();
              }}
            >
              {t("common.undo")}
            </button>
            {/* 満タンになったら閉じる。続けて操作したときは空から数え直す。 */}
            <span
              key={toast.id}
              className="undo-progress"
              aria-hidden
              onAnimationEnd={() => setToast(undefined)}
            />
          </>
        )}
      </div>
    </ToastContext>
  );
}
