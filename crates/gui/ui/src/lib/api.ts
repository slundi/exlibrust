// Typed wrappers over the Rust commands (crates/gui/src/commands.rs). Each
// command must also be declared in build.rs and allowed in capabilities/.
import { invoke } from "@tauri-apps/api/core";

/** A book container format, as exlibrust-core's `serde` feature writes it. */
export type BookFormat = "epub" | "cbz" | "cbr" | "cb7";

/** Answer of the `about` command. */
export interface About {
  name: string;
  version: string;
  formats: BookFormat[];
}

/** Name, version and supported formats of the running build. */
export function about(): Promise<About> {
  return invoke<About>("about");
}
