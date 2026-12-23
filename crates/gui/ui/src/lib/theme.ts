// `[colours]` roles (converted by the Rust side) as CSS variables over the
// light / dark defaults of app.css.
import type { CssColours } from "./api";
import type { Properties } from "./style";

/** CSS variable of each colour role. */
const VARIABLES: Record<keyof CssColours, string> = {
  accent: "--accent",
  success: "--success",
  warning: "--warning",
  error: "--error",
  muted: "--muted",
  selection: "--selection",
};

/** The configured roles as CSS variables; unset ones keep the defaults. */
export function themeProperties(colours: CssColours): Properties {
  const properties: Properties = {};
  for (const [role, variable] of Object.entries(VARIABLES)) {
    const value = colours[role as keyof CssColours];
    if (value !== null) {
      properties[variable] = value;
    }
  }
  return properties;
}
