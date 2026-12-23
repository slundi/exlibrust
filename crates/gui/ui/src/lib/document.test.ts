import { describe, expect, it } from "vitest";

import type { Block, TextStyle } from "./api";
import { blockIndent, blockTag, inlineClass, isWebLink } from "./document";

const plain: TextStyle = {
  bold: false,
  italic: false,
  code: false,
  strike: false,
  underline: false,
  superscript: false,
  subscript: false,
};

describe("document", () => {
  it("picks the element of each block kind", () => {
    expect(blockTag("paragraph")).toBe("p");
    expect(blockTag("preformatted")).toBe("pre");
    expect(blockTag("rule")).toBe("hr");
    expect(blockTag({ heading: 2 })).toBe("h2");
    expect(blockTag({ heading: 9 })).toBe("h6");
    expect(blockTag({ heading: 0 })).toBe("h1");
    expect(blockTag({ list_item: { marker: "1." } })).toBe("li");
    expect(blockTag({ image: { href: "/a.png", alt: "" } })).toBe("figure");
    expect(blockTag({ table: { rows: [] } })).toBe("table");
  });

  it("names the classes of a style", () => {
    expect(inlineClass(plain)).toBe("");
    expect(inlineClass({ ...plain, bold: true, italic: true, superscript: true })).toBe(
      "bold italic sup",
    );
  });

  it("indents nested blocks and spots web links", () => {
    const block: Block = { kind: "paragraph", content: [], list_depth: 2, quote_depth: 1 };
    expect(blockIndent(block)).toEqual({ "--list-depth": 2, "--quote-depth": 1 });
    expect(isWebLink("https://example.org")).toBe(true);
    expect(isWebLink("MAILTO:someone@example.org")).toBe(true);
    expect(isWebLink("javascript:alert(1)")).toBe(false);
    expect(isWebLink("/OEBPS/two.xhtml#end")).toBe(false);
  });
});
