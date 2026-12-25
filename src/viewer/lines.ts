import { EditorState, type Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

/**
 * How an editor tells its lines apart. A "\r" that is still in the text is none of its line endings,
 * so there only "\n" ends a line. What is pasted or dropped brings its own endings, which would then
 * stay in the lines and be written beside the file's.
 */
export function lineEndings(text: string): Extension {
  if (!text.includes("\r")) return [];
  return [EditorState.lineSeparator.of("\n"), EditorView.clipboardInputFilter.of((t) => t.replace(/\r\n/g, "\n"))];
}
