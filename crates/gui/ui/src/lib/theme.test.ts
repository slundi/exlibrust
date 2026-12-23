import { describe, expect, it } from "vitest";

import { themeProperties } from "./theme";

describe("theme", () => {
  it("maps the configured roles only", () => {
    expect(
      themeProperties({
        accent: "#ff8700",
        success: null,
        warning: null,
        error: "#cd0000",
        muted: null,
        selection: null,
      }),
    ).toEqual({ "--accent": "#ff8700", "--error": "#cd0000" });
  });
});
