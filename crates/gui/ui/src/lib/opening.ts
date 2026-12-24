// Book files given to the application (command line, file manager, a second
// launch): the first one already in the library opens in the reader, the
// others not in it go to the import dialog; restart notices of a settings
// reload.
import type { BookFormat, BookId, FileBook, Reloaded } from "./api";

/** The book a reader shows. */
export interface Reading {
  id: BookId;
  format: BookFormat | null;
}

/** What to do with opened files. */
export interface Opening {
  /** The book to read, if one of the files is in the library. */
  read: Reading | null;
  /** Files to offer for import. */
  imports: string[];
}

/** `found` is the answer for each path: the book, `null` when the file is
 * not in the library, `undefined` when it could not be looked up (the
 * import dialog then says why). */
export function planOpening(found: readonly { path: string; book: FileBook | null | undefined }[]): Opening {
  const known = found.find((each) => each.book);
  return {
    read: known?.book ? { id: known.book.id, format: known.book.format } : null,
    imports: found.filter((each) => !each.book).map((each) => each.path),
  };
}

/** What a reload says: applied, or the sections waiting for a restart. */
export function reloadedText(reloaded: Reloaded): string {
  if (reloaded.restart.length === 0) {
    return "Settings reloaded.";
  }
  const sections = reloaded.restart.map((section) => `[${section}]`).join(", ");
  return `Settings reloaded; restart exlibrust to apply ${sections}.`;
}
