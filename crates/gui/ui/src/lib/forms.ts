// Edit form helpers: which fields an edit changes (they get locked on save),
// errors per field, and the bulk form's keep / set / clear per field.
import type {
  BulkText,
  Edit,
  FieldError,
  FieldName,
  FieldSet,
  FormField,
  MetadataText,
  SharedText,
} from "./api";

/** The lock of each form field: the number shares the series lock. */
export const FIELD_LOCK: Record<keyof MetadataText, FieldName> = {
  title: "title",
  authors: "authors",
  series: "series",
  number: "series",
  language: "language",
  publisher: "publisher",
  year: "year",
  isbn: "isbn",
  tags: "tags",
  synopsis: "synopsis",
};

/** Lockable fields in the form's order. */
export const LOCKABLE: FieldName[] = [
  "title",
  "authors",
  "series",
  "language",
  "publisher",
  "year",
  "isbn",
  "tags",
  "synopsis",
];

/** The fields whose text differs from `original` (by lock, in form order). */
export function changedFields(text: MetadataText, original: MetadataText): FieldSet {
  const changed = new Set<FieldName>();
  for (const [field, lock] of Object.entries(FIELD_LOCK)) {
    const key = field as keyof MetadataText;
    if (text[key] !== original[key]) {
      changed.add(lock);
    }
  }
  return LOCKABLE.filter((field) => changed.has(field));
}

/** The locks after a save: the chosen ones plus every changed field. */
export function locksAfterSave(locked: FieldSet, changed: FieldSet): FieldSet {
  const all = new Set([...locked, ...changed]);
  return LOCKABLE.filter((field) => all.has(field));
}

/** The first error of each field. */
export function errorsByField(errors: readonly FieldError[]): Partial<Record<FormField, string>> {
  const byField: Partial<Record<FormField, string>> = {};
  for (const error of errors) {
    byField[error.field] ??= error.message;
  }
  return byField;
}

/** Bulk form fields that can be kept, set or cleared. */
export type BulkField = "authors" | "series" | "language" | "publisher" | "year" | "tags";

/** Bulk form fields in display order. */
export const BULK_FIELDS: BulkField[] = ["authors", "series", "language", "publisher", "year", "tags"];

/** What the bulk form holds. */
export interface BulkValues extends Record<BulkField, string> {
  renumber_from: string;
  add_tags: string;
  remove_tags: string;
}

/** The bulk form pre-filled with the values every book shares. */
export function bulkInitial(shared: SharedText): BulkValues {
  return {
    authors: shared.authors ?? "",
    series: shared.series ?? "",
    language: shared.language ?? "",
    publisher: shared.publisher ?? "",
    year: shared.year ?? "",
    tags: shared.tags ?? "",
    renumber_from: "",
    add_tags: "",
    remove_tags: "",
  };
}

/** Keep an untouched value, clear a cleared one, set an edited one. */
function edit(value: string, initial: string, cleared: boolean): Edit<string> {
  if (cleared) {
    return "clear";
  }
  return value === initial ? "keep" : { set: value };
}

/** The bulk form as core validates and applies it. */
export function bulkText(
  values: BulkValues,
  initial: BulkValues,
  cleared: ReadonlySet<BulkField>,
): BulkText {
  const field = (name: BulkField) => edit(values[name], initial[name], cleared.has(name));
  return {
    authors: field("authors"),
    series: field("series"),
    renumber_from: values.renumber_from,
    language: field("language"),
    publisher: field("publisher"),
    year: field("year"),
    tags: field("tags"),
    add_tags: values.add_tags,
    remove_tags: values.remove_tags,
  };
}

/** Whether the bulk form would change nothing. */
export function bulkIsEmpty(text: BulkText): boolean {
  return (
    BULK_FIELDS.every((name) => text[name] === "keep") &&
    !text.renumber_from.trim() &&
    !text.add_tags.trim() &&
    !text.remove_tags.trim()
  );
}
