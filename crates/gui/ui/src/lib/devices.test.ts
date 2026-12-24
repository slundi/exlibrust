import { describe, expect, it } from "vitest";

import type { BookImage, Device, Estimate } from "./api";
import {
  ALL_IMAGES,
  COVER_ONLY,
  NO_IMAGES,
  canSend,
  deviceFacts,
  estimateLine,
  imageChoiceLabel,
  keepsImage,
  keptBytes,
  sendStage,
  sentText,
  toggleImage,
  willCopy,
} from "./devices";

const image = (name: string, size: number, cover = false): BookImage => ({ name, media_type: "image/png", size, cover });
const IMAGES = [image("cover.png", 100, true), image("map.png", 50), image("plate.png", 25)];

const DEVICE: Device = {
  key: "kobo:KOBOeReader",
  label: "KOBOeReader",
  root: "/media/KOBOeReader",
  profile: {
    name: "kobo",
    width: 1072,
    height: 1448,
    colour: false,
    formats: ["epub", "cbz"],
    folder: "",
    markers: [".kobo"],
    path: null,
    image_format: "jpeg",
    jpeg_quality: 80,
    grey_levels: 16,
  },
};

const estimate = (overrides: Partial<Estimate> = {}): Estimate => ({
  estimate: { original: 2_000_000, estimated: 500_000 },
  problem: null,
  on_device: false,
  free: 10_000_000,
  fits: true,
  ...overrides,
});

describe("image choices", () => {
  it("keeps images as core does", () => {
    expect(IMAGES.map((each) => keepsImage(ALL_IMAGES, each))).toEqual([true, true, true]);
    expect(IMAGES.map((each) => keepsImage(COVER_ONLY, each))).toEqual([true, false, false]);
    expect(IMAGES.map((each) => keepsImage(NO_IMAGES, each))).toEqual([false, false, false]);
    expect(IMAGES.map((each) => keepsImage({ only: ["map.png"] }, each))).toEqual([false, true, false]);
  });

  it("toggles one image into a sorted hand-picked list", () => {
    expect(toggleImage(ALL_IMAGES, IMAGES, IMAGES[1]!)).toEqual({ only: ["cover.png", "plate.png"] });
    expect(toggleImage(COVER_ONLY, IMAGES, IMAGES[2]!)).toEqual({ only: ["cover.png", "plate.png"] });
    expect(toggleImage(NO_IMAGES, IMAGES, IMAGES[0]!)).toEqual({ only: ["cover.png"] });
    expect(toggleImage({ only: ["map.png"] }, IMAGES, IMAGES[1]!)).toEqual({ only: [] });
  });

  it("labels the choice and counts the bytes kept", () => {
    expect(imageChoiceLabel(ALL_IMAGES, IMAGES)).toBe("all images");
    expect(imageChoiceLabel({ only: ["cover.png", "map.png", "plate.png"] }, IMAGES)).toBe("all images");
    expect(imageChoiceLabel(NO_IMAGES, IMAGES)).toBe("no images");
    expect(imageChoiceLabel(COVER_ONLY, IMAGES)).toBe("the cover only");
    expect(imageChoiceLabel({ only: ["map.png"] }, IMAGES)).toBe("1 of 3 images");
    expect(keptBytes({ only: ["map.png", "plate.png"] }, IMAGES)).toEqual({ kept: 75, total: 175 });
  });
});

describe("estimateLine", () => {
  it("shows the sizes and the free space", () => {
    expect(estimateLine(estimate(), false)).toEqual({
      size: "1.9 MB → about 488 KB",
      remarks: [{ text: "9.5 MB free", kind: "muted" }],
    });
  });

  it("warns when the book does not fit, unless it is not copied", () => {
    const full = estimate({ fits: false, free: 100_000 });
    expect(estimateLine(full, false)?.remarks).toEqual([{ text: "does not fit: 98 KB free", kind: "error" }]);
    const present = estimate({ fits: false, on_device: true, free: 100_000 });
    expect(estimateLine(present, false)?.remarks).toEqual([
      { text: "already on the e-reader", kind: "warning" },
      { text: "98 KB free", kind: "muted" },
    ]);
    expect(estimateLine(present, true)?.remarks.at(-1)?.kind).toBe("error");
  });

  it("is empty when the book cannot be sent", () => {
    expect(estimateLine(estimate({ estimate: null, problem: "no EPUB" }), false)).toBeNull();
    expect(estimateLine(estimate({ free: null }), false)?.remarks).toEqual([]);
  });
});

describe("canSend", () => {
  it("needs an estimate that fits, or nothing to copy", () => {
    expect(canSend(null, false)).toBe(false);
    expect(canSend(estimate(), false)).toBe(true);
    expect(canSend(estimate({ estimate: null }), false)).toBe(false);
    expect(canSend(estimate({ fits: false }), false)).toBe(false);
    expect(canSend(estimate({ fits: false, on_device: true }), false)).toBe(true);
    expect(willCopy(estimate({ on_device: true }), true)).toBe(true);
  });
});

describe("send progress and outcome", () => {
  it("describes both stages", () => {
    expect(sendStage({ stage: "preparing", done: 0, total: 0 })).toEqual({ text: "Preparing…", share: 0 });
    expect(sendStage({ stage: "preparing", done: 3, total: 12 })).toEqual({ text: "Preparing 3 / 12", share: 0.25 });
    expect(sendStage({ stage: "copying", done: 1024, total: 2048 })).toEqual({ text: "Copying 1.0 KB / 2.0 KB", share: 0.5 });
  });

  it("says whether the book was copied", () => {
    expect(sentText({ path: "/media/KOBOeReader/Dune.epub", size: 2048 }, DEVICE)).toBe("Sent to KOBOeReader (2.0 KB).");
    expect(sentText({ path: "/media/KOBOeReader/Dune.epub", size: null }, DEVICE)).toBe("KOBOeReader already has this version.");
  });
});

describe("deviceFacts", () => {
  it("lists the profile and notes a fixed path", () => {
    expect(deviceFacts(DEVICE)).toEqual(["kobo", "1072×1448", "greyscale", "EPUB, CBZ"]);
    const fixed = { ...DEVICE, profile: { ...DEVICE.profile, colour: true, path: "/mnt/reader" } };
    expect(deviceFacts(fixed)).toEqual(["kobo", "1072×1448", "colour", "EPUB, CBZ", "fixed path"]);
  });
});
