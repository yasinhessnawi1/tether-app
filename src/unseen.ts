// What a text can hold that nobody sees: one list for everything that shows or passes on foreign text.
const HIDES = String.raw`\p{Default_Ignorable_Code_Point}\p{Cf}\p{Co}\p{Zl}\p{Zp}`;
const UNSEEN = new RegExp(String.raw`[^\P{Cc}\n\t]|[${HIDES}]`, "gu");
/** Also what is no character, and each space that only looks like the plain one. */
const STRICT = new RegExp(String.raw`[^\P{C}\n\t]|[${HIDES}]|[^\P{Zs} ]`, "gu");

const code = (c: string): string => "<U+" + c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0") + ">";

/** The sign that makes an emoji of the one before it, or of a digit in a key. */
const colours = (s: string, at: number): boolean => /\p{Extended_Pictographic}$/u.test(s.slice(Math.max(0, at - 2), at)) || (/[\d#*]/.test(s[at - 1] ?? "") && s[at + 1] === "\u20E3");
/** The joiner between two emoji. */
const joins = (s: string, at: number): boolean => /[\p{Extended_Pictographic}\p{Emoji_Modifier}\uFE0F]$/u.test(s.slice(Math.max(0, at - 2), at)) && /^\p{Extended_Pictographic}/u.test(s.slice(at + 1, at + 3));

/** Shows what cannot be seen, as in "<U+202E>". */
export const visible = (s: string): string => s.replace(STRICT, (c, at: number, all: string) => (c === "\uFE0F" && colours(all, at) ? c : code(c)));

/** The same for a conversation: a space of another width is only a space, and the joiner inside an emoji belongs
 *  to it. The last step before a text is shown or copied, and after everything that decodes it. */
export const seen = (s: string, mark: (c: string) => string = code): string =>
  s.replace(/\r\n?/g, "\n").replace(UNSEEN, (c, at: number, all: string) => ((c === "\uFE0F" && colours(all, at)) || (c === "\u200D" && joins(all, at)) ? c : mark(c)));

export const isEmpty = (s: string): boolean => !s.replace(UNSEEN, "").trim();

/** A name or path that is read as it stands, and stays inside the quotes around it. */
export const isPlain = (name: string): boolean => !/[\p{Cc}"]/u.test(name) && seen(name) === name;
export const NOT_PLAIN = "This name has characters that cannot be shown, or a quote. Rename the file first.";
