// Rendering helpers of core `Document`s (synopses now, chapters in 9.5): the
// element of each block and the classes of each inline, never raw HTML.
import type { Block, BlockKind, TextStyle } from "./api";
import type { Properties } from "./style";

/** The element a block is rendered as. */
export type BlockTag =
  | "p"
  | "pre"
  | "hr"
  | "h1"
  | "h2"
  | "h3"
  | "h4"
  | "h5"
  | "h6"
  | "li"
  | "figure"
  | "table";

/** The element of a block kind (headings clamped to h1–h6). */
export function blockTag(kind: BlockKind): BlockTag {
  if (kind === "paragraph") {
    return "p";
  }
  if (kind === "preformatted") {
    return "pre";
  }
  if (kind === "rule") {
    return "hr";
  }
  if ("heading" in kind) {
    const level = Math.min(Math.max(Math.round(kind.heading), 1), 6);
    return `h${level}` as BlockTag;
  }
  if ("list_item" in kind) {
    return "li";
  }
  if ("image" in kind) {
    return "figure";
  }
  return "table";
}

const STYLE_CLASSES: [keyof TextStyle, string][] = [
  ["bold", "bold"],
  ["italic", "italic"],
  ["code", "code"],
  ["strike", "strike"],
  ["underline", "underline"],
  ["superscript", "sup"],
  ["subscript", "sub"],
];

/** The classes of an inline's style ("bold italic"). */
export function inlineClass(style: TextStyle): string {
  return STYLE_CLASSES.filter(([flag]) => style[flag])
    .map(([, name]) => name)
    .join(" ");
}

/** Indentation of nested lists and quotes, as CSS variables. */
export function blockIndent(block: Block): Properties {
  return { "--list-depth": block.list_depth, "--quote-depth": block.quote_depth };
}

/** Whether a link leaves the book for the web (opened by the default program). */
export function isWebLink(href: string): boolean {
  return /^(https?:\/\/|mailto:)/i.test(href.trim());
}
