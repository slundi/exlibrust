import { describe, expect, it } from "vitest";

import { type Styled, applyProperties, properties } from "./style";

function element(): Styled & { values: Map<string, string> } {
  const values = new Map<string, string>();
  return {
    values,
    style: {
      setProperty: (name: string, value: string | null) => void values.set(name, value ?? ""),
      removeProperty: (name: string) => {
        const old = values.get(name) ?? "";
        values.delete(name);
        return old;
      },
    },
  };
}

describe("style", () => {
  it("sets, replaces and removes custom properties", () => {
    const target = element();
    applyProperties(target, { "--depth": 2, "--accent": "red" });
    expect(Object.fromEntries(target.values)).toEqual({ "--depth": "2", "--accent": "red" });
    applyProperties(target, { "--depth": 3, "--accent": null }, { "--depth": 2, "--accent": "red" });
    expect(Object.fromEntries(target.values)).toEqual({ "--depth": "3" });
  });

  it("removes the attachment's properties when detached", () => {
    const target = element();
    const detach = properties({ "--depth": 1 })(target as unknown as HTMLElement);
    expect(target.values.get("--depth")).toBe("1");
    if (typeof detach === "function") {
      detach();
    }
    expect(target.values.size).toBe(0);
  });
});
