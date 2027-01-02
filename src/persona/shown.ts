// What the person shows to a persona: a picture, made small enough, or what a text file says.
import type { PersonaGiven } from "../api";
import { h } from "../dom";
import { visible } from "../unseen";
import type { Block } from "./pure";

/** The longest side. Claude makes a larger one smaller by itself. */
const WIDE = 1568;
/** In letters of base64, a little under what `pictures.rs` keeps. */
const MOST = 1_500_000;

/** Drawn anew: a photo also says where it was taken, and that is not for anybody. */
export async function drawn(url: string): Promise<string> {
  const img = new Image();
  img.src = url;
  try {
    await img.decode();
  } catch {
    throw new Error("This picture could not be read.");
  }
  const by = Math.min(1, WIDE / Math.max(img.naturalWidth, img.naturalHeight, 1));
  const c = h("canvas", { width: Math.max(1, Math.round(img.naturalWidth * by)), height: Math.max(1, Math.round(img.naturalHeight * by)) });
  const to = c.getContext("2d")!;
  to.drawImage(img, 0, 0, c.width, c.height);
  const png = c.toDataURL("image/png").split(",")[1];
  if (png.length <= MOST) return png;
  // A JPEG has no clear parts; they would turn black.
  to.globalCompositeOperation = "destination-over";
  to.fillStyle = "white";
  to.fillRect(0, 0, c.width, c.height);
  for (const how of [0.9, 0.75, 0.5]) {
    const jpeg = c.toDataURL("image/jpeg", how).split(",")[1];
    if (jpeg.length <= MOST) return jpeg;
  }
  throw new Error("This picture is too large.");
}

/** As a browser wants it. The first letters say which kind it is. */
export const urlOf = (data: string): string => `data:image/${data.startsWith("iVBOR") ? "png" : data.startsWith("R0lG") ? "gif" : data.startsWith("UklG") ? "webp" : "jpeg"};base64,${data}`;

export const asText = (name: string, text: string): Block => ({ text: `${name}\n\n${text}`, own: false });

export async function blockOf(name: string, given: PersonaGiven): Promise<Block> {
  return "picture" in given ? { text: visible(name), own: false, picture: await drawn(urlOf(given.picture)) } : asText(visible(name), given.text);
}

/** From the clipboard, where a file has no path. */
export async function pastedBlock(f: File): Promise<Block> {
  const name = visible(f.name || "Picture");
  if (f.size > 10 * 1024 * 1024) throw new Error(`${name} is larger than 10 MB.`);
  if (f.type.startsWith("image/")) {
    const url = URL.createObjectURL(f);
    try {
      return { text: name, own: false, picture: await drawn(url) };
    } finally {
      URL.revokeObjectURL(url);
    }
  }
  const text = await f.text();
  if (/[\0\ufffd]/.test(text)) throw new Error("It can look at pictures (PNG, JPEG, GIF, WebP) and read text files. This is something else.");
  return asText(name, text);
}
