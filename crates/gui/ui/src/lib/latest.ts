// Stale answers: each request takes a generation number and only the answer
// to the newest one is used (as the Rust `Generations`), plus a debounce for
// search as you type.

/** Numbers the requests of one stream (book list, search…). */
export class Latest {
  #current = 0;

  /** A new request: its generation. */
  next(): number {
    this.#current += 1;
    return this.#current;
  }

  /** Whether `generation` is the newest request. */
  isCurrent(generation: number): boolean {
    return generation === this.#current;
  }
}

/** A function delayed until `delay` ms passed without a new call. */
export interface Debounced<A extends unknown[]> {
  (...args: A): void;
  /** Drops the pending call. */
  cancel(): void;
}

/** Calls `job` with the last arguments once calls stop for `delay` ms. */
export function debounce<A extends unknown[]>(job: (...args: A) => void, delay: number): Debounced<A> {
  let timer: ReturnType<typeof setTimeout> | null = null;
  const cancel = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  };
  const debounced = (...args: A) => {
    cancel();
    timer = setTimeout(() => {
      timer = null;
      job(...args);
    }, delay);
  };
  return Object.assign(debounced, { cancel });
}
