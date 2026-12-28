import type { ReactNode } from "react";
import { Sheep } from "./Sheep";

/** アプリが出す通知。 */
export const Notice = ({ title, children }: { title: string; children: ReactNode }) => (
  <div className="notice">
    <i>
      <Sheep />
    </i>
    <p>
      <b>{title}</b>
      {children}
    </p>
  </div>
);
