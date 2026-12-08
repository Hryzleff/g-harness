const SLUG_PATTERN = /^[a-z0-9][a-z0-9-]{0,63}$/;

/** Lowercase ASCII/digit kebab slug accepted by the owned skill stores. */
export function slugify(value: string): string {
  return value
    .toLowerCase()
    .trim()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 64);
}

export function isValidSlug(value: string): boolean {
  return SLUG_PATTERN.test(value);
}

/**
 * The first free slug for a duplicated skill. The base is shortened so the
 * suffix always fits the 64-character limit, and `-copy-2`, `-copy-3`, ...
 * skip candidates already present in the same store.
 */
export function duplicateSlug(base: string, taken: Iterable<string>): string {
  const used = new Set(taken);
  for (let counter = 1; ; counter += 1) {
    const suffix = counter === 1 ? "-copy" : `-copy-${counter}`;
    const candidate = `${base.slice(0, 64 - suffix.length)}${suffix}`;
    if (isValidSlug(candidate) && !used.has(candidate)) return candidate;
  }
}
