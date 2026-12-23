// Licence check of the npm packages (cargo-deny does not see them), from
// package-lock.json: what ships in the bundle must be permissive; build tools
// (dev packages, never in `dist/`) may also be MPL-2.0 (Vite's lightningcss).
// Run with `npm run licences`; exits 1 on a rejected or unknown licence.
import { readFileSync } from "node:fs";

const PERMISSIVE = new Set([
  "MIT",
  "ISC",
  "0BSD",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "Apache-2.0",
  "Apache-2.0 OR MIT",
  "MIT OR Apache-2.0",
]);
/** Accepted for build tools only: file-level copyleft, not shipped. */
const BUILD_ONLY = new Set(["MPL-2.0"]);

const lock = JSON.parse(readFileSync(new URL("../package-lock.json", import.meta.url), "utf8"));
const rejected = [];
let checked = 0;
for (const [path, entry] of Object.entries(lock.packages ?? {})) {
  if (path === "") {
    continue; // the project itself
  }
  checked += 1;
  const name = path.replace(/^.*node_modules\//, "");
  const licence = entry.license ?? "(none)";
  const allowed = PERMISSIVE.has(licence) || (entry.dev === true && BUILD_ONLY.has(licence));
  if (!allowed) {
    rejected.push(`${name}: ${licence}${entry.dev ? " (build tool)" : " (shipped)"}`);
  }
}

if (rejected.length > 0) {
  console.error(`Licences not allowed:\n  ${rejected.join("\n  ")}`);
  process.exit(1);
}
console.log(`licences ok (${checked} packages)`);
