import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { expect, it } from "vitest";
import { lineEndings } from "./lines";
import { detectEol, toDiskText, toEditorText } from "./pure";

/** What the editor does with a paste at the end, up to the text on the disk. */
function pasted(file: string, text: string): string {
  const doc = toEditorText(file);
  const state = EditorState.create({ doc, extensions: lineEndings(doc) });
  const insert = state.toText(state.facet(EditorView.clipboardInputFilter).reduce((t, f) => f(t, state), text));
  return toDiskText(state.update({ changes: { from: state.doc.length, insert } }).state.doc.toString(), detectEol(file));
}

it("a paste gets the line endings of the file, also beside a lone carriage return", () => {
  for (const paste of ["a\r\nb\r\n", "a\nb\n"]) {
    expect(pasted("x\n", paste)).toBe("x\na\nb\n");
    expect(pasted("x\r\n", paste)).toBe("x\r\na\r\nb\r\n");
    expect(pasted("50%\r100%\n", paste)).toBe("50%\r100%\na\nb\n");
    expect(pasted("50%\r100%\r\n", paste)).toBe("50%\r100%\r\na\r\nb\r\n");
  }
  // A copy out of the file itself stays what it is.
  expect(pasted("50%\r100%\n", "50%\r100%\n")).toBe("50%\r100%\n50%\r100%\n");
});
