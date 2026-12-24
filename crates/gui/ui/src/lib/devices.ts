// E-readers as the send dialog and the device panel show them: the image
// checklist (all / none / cover only / hand-picked), the size estimate with
// the "does not fit" warning, send progress and outcomes. As the TUI's
// send dialog and device panel (crates/tui/src/app/devices*.rs).
import type { BookImage, Device, Estimate, ImageChoice, SendProgress, Sent } from "./api";
import { formatSize, plural } from "./format";

/** Every image sent. */
export const ALL_IMAGES: ImageChoice = "all";
/** No image sent. */
export const NO_IMAGES: ImageChoice = { only: [] };
/** Only the declared cover sent. */
export const COVER_ONLY: ImageChoice = "cover_only";

/** Whether `image` is sent with `choice` (as core's `ImageChoice::keeps`). */
export function keepsImage(choice: ImageChoice, image: BookImage): boolean {
  if (choice === "all") {
    return true;
  }
  if (choice === "cover_only") {
    return image.cover;
  }
  return choice.only.includes(image.name);
}

/** `choice` with `image` kept or dropped: a hand-picked list (the back-end
 * simplifies it to "all" or "cover only" when it amounts to that). */
export function toggleImage(choice: ImageChoice, images: readonly BookImage[], image: BookImage): ImageChoice {
  const kept = new Set(images.filter((each) => keepsImage(choice, each)).map((each) => each.name));
  if (kept.has(image.name)) {
    kept.delete(image.name);
  } else {
    kept.add(image.name);
  }
  return { only: [...kept].sort() };
}

/** The choice in a few words. */
export function imageChoiceLabel(choice: ImageChoice, images: readonly BookImage[]): string {
  const kept = images.filter((image) => keepsImage(choice, image)).length;
  if (kept === images.length) {
    return "all images";
  }
  if (kept === 0) {
    return "no images";
  }
  if (choice === "cover_only") {
    return "the cover only";
  }
  return `${kept} of ${plural(images.length, "image")}`;
}

/** Bytes of the images kept, of all of them. */
export function keptBytes(choice: ImageChoice, images: readonly BookImage[]): { kept: number; total: number } {
  const total = images.reduce((sum, image) => sum + image.size, 0);
  const kept = images.reduce((sum, image) => sum + (keepsImage(choice, image) ? image.size : 0), 0);
  return { kept, total };
}

/** The book is copied (not on the device yet, or sent again). */
export function willCopy(estimate: Estimate, force: boolean): boolean {
  return !estimate.on_device || force;
}

/** A remark beside the size estimate. */
export interface Remark {
  text: string;
  kind: "muted" | "warning" | "error";
}

/** The size estimate and what to know before sending: already on the
 * device, does not fit, the free space. `null` when it cannot be sent. */
export function estimateLine(estimate: Estimate, force: boolean): { size: string; remarks: Remark[] } | null {
  if (estimate.estimate === null) {
    return null;
  }
  const { original, estimated } = estimate.estimate;
  const remarks: Remark[] = [];
  const copied = willCopy(estimate, force);
  if (!copied) {
    remarks.push({ text: "already on the e-reader", kind: "warning" });
  }
  if (estimate.free !== null) {
    if (copied && !estimate.fits) {
      remarks.push({ text: `does not fit: ${formatSize(estimate.free)} free`, kind: "error" });
    } else {
      remarks.push({ text: `${formatSize(estimate.free)} free`, kind: "muted" });
    }
  }
  return { size: `${formatSize(original)} → about ${formatSize(estimated)}`, remarks };
}

/** Whether the send button may be pressed with `estimate`. */
export function canSend(estimate: Estimate | null, force: boolean): boolean {
  return estimate !== null && estimate.estimate !== null && (!willCopy(estimate, force) || estimate.fits);
}

/** Progress of a send in words, and its share done (0 to 1). */
export function sendStage(progress: SendProgress): { text: string; share: number } {
  const share = progress.total > 0 ? Math.min(progress.done / progress.total, 1) : 0;
  if (progress.stage === "preparing") {
    return {
      text: progress.total > 0 ? `Preparing ${progress.done} / ${progress.total}` : "Preparing…",
      share,
    };
  }
  return { text: `Copying ${formatSize(progress.done)} / ${formatSize(progress.total)}`, share };
}

/** What a send did. */
export function sentText(sent: Sent, device: Device): string {
  return sent.size === null
    ? `${device.label} already has this version.`
    : `Sent to ${device.label} (${formatSize(sent.size)}).`;
}

/** Profile facts of a device: screen, colour, formats, fixed path. */
export function deviceFacts(device: Device): string[] {
  const { profile } = device;
  const facts = [
    profile.name,
    `${profile.width}×${profile.height}`,
    profile.colour ? "colour" : "greyscale",
    profile.formats.map((format) => format.toUpperCase()).join(", "),
  ];
  if (profile.path !== null) {
    facts.push("fixed path");
  }
  return facts;
}
