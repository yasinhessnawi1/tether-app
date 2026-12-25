import { HighlightStyle, defaultHighlightStyle } from "@codemirror/language";

/** Which of CodeMirror's own colours becomes which of ours. What each kind of word is stays its business. */
export const HUES: Record<string, string> = {
  "#708": "--c-keyword",
  "#219": "--c-number",
  "#164": "--c-number",
  "#a11": "--c-string",
  "#e40": "--c-string",
  "#00f": "--c-name",
  "#30a": "--c-name",
  "#256": "--c-name",
  "#00c": "--c-name",
  "#085": "--c-type",
  "#167": "--c-type",
  "#940": "--fg-muted",
  "#404740": "--fg-muted",
  "#f00": "--danger",
};

/** The colours of code in the editor. They follow tokens.css, so light and dark need no style of their own. */
export const codeStyle = HighlightStyle.define(
  defaultHighlightStyle.specs.map((s) => ("color" in s ? { ...s, color: `var(${HUES[String(s.color)] ?? "--fg"})` } : s)),
);
