// CSS custom properties set through the CSSOM: the production CSP has no
// `'unsafe-inline'` for styles, so templates never write `style="…"`.
import type { Attachment } from "svelte/attachments";

/** CSS custom properties (`--name`) and their values. */
export type Properties = Record<string, string | number | null>;

/** The element parts `applyProperties` touches (an `HTMLElement` has them). */
export interface Styled {
  style: Pick<CSSStyleDeclaration, "setProperty" | "removeProperty">;
}

/** Sets `next` on `element` and removes what `previous` had that `next` has not. */
export function applyProperties(element: Styled, next: Properties, previous: Properties = {}): void {
  for (const name of Object.keys(previous)) {
    if (next[name] === undefined || next[name] === null) {
      element.style.removeProperty(name);
    }
  }
  for (const [name, value] of Object.entries(next)) {
    if (value !== null) {
      element.style.setProperty(name, String(value));
    }
  }
}

/** `{@attach properties({ "--depth": 2 })}`: set while attached, removed after. */
export function properties(values: Properties): Attachment<HTMLElement> {
  return (element) => {
    applyProperties(element, values);
    return () => applyProperties(element, {}, values);
  };
}
