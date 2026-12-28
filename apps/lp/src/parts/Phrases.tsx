import { Fragment } from "react";

/** `|` を、折り返してよい所にする。ほかの所では、CSS の keep-all で折り返さない。 */
export const Phrases = ({ children }: { children: string }) =>
  children.split("|").map((phrase, index) => (
    <Fragment key={phrase}>
      {index > 0 && <wbr />}
      {phrase}
    </Fragment>
  ));

/** 日本語の説明文を、文の終わりで折り返しやすくする。 */
export const Sentences = ({ children }: { children: string }) =>
  children.includes("。")
    ? (children.match(/[^。]+。/g) ?? []).map((sentence) => (
        <span key={sentence} className="sentence">
          {sentence}
        </span>
      ))
    : children;
