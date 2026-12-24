/* ==========================================================================
   Roster motion — small reusable primitives shared by every scene on the page.
   No dependencies. One frame ticker for the whole page. Everything degrades to
   a static end state under prefers-reduced-motion.
   ========================================================================== */

import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';

/* ---------------------------------------------------------------- reduce */

function queryReduce() {
  return typeof window !== 'undefined' && window.matchMedia
    ? window.matchMedia('(prefers-reduced-motion: reduce)').matches
    : false;
}

export function useReducedMotion(): boolean {
  const [reduced, setReduced] = useState(queryReduce);
  useEffect(() => {
    if (!window.matchMedia) return;
    const mq = window.matchMedia('(prefers-reduced-motion: reduce)');
    const onChange = () => setReduced(mq.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);
  return reduced;
}

/* ---------------------------------------------------------------- ticker */

type TickFn = (dt: number, now: number) => void;
const subscribers = new Set<TickFn>();
let rafId = 0;
let lastNow = 0;

function runFrame(now: number) {
  const dt = lastNow ? Math.min(80, now - lastNow) : 16;
  lastNow = now;
  subscribers.forEach((fn) => fn(dt, now));
  if (subscribers.size) {
    rafId = requestAnimationFrame(runFrame);
  } else {
    rafId = 0;
    lastNow = 0;
  }
}

/** Subscribe to the page's single requestAnimationFrame loop. Returns an unsubscribe function. */
export function subscribeTicker(fn: TickFn): () => void {
  subscribers.add(fn);
  if (!rafId) {
    lastNow = 0;
    rafId = requestAnimationFrame(runFrame);
  }
  return () => {
    subscribers.delete(fn);
  };
}

/** Run a callback each frame while active. The callback may change between renders. */
export function useTicker(active: boolean, fn: TickFn) {
  const ref = useRef(fn);
  ref.current = fn;
  useEffect(() => {
    if (!active) return;
    return subscribeTicker((dt, now) => ref.current(dt, now));
  }, [active]);
}

/* ---------------------------------------------------------------- in view */

const observers = new Map<string, IntersectionObserver>();
const viewHandlers = new Map<Element, (visible: boolean) => void>();

function observeView(
  el: Element,
  options: { threshold: number; rootMargin: string },
  handler: (visible: boolean) => void,
): () => void {
  const key = `${options.threshold}|${options.rootMargin}`;
  let observer = observers.get(key);
  if (!observer) {
    const handlers = new Map<Element, (visible: boolean) => void>();
    observer = new IntersectionObserver(
      (entries) => {
        entries.forEach((entry) => {
          const cb = handlers.get(entry.target);
          if (cb) cb(entry.isIntersecting);
        });
      },
      { threshold: options.threshold, rootMargin: options.rootMargin },
    );
    observers.set(key, observer);
    (observer as IntersectionObserver & { __handlers?: Map<Element, (v: boolean) => void> }).__handlers = handlers;
  }
  const handlers = (observer as IntersectionObserver & { __handlers?: Map<Element, (v: boolean) => void> }).__handlers!;
  handlers.set(el, handler);
  viewHandlers.set(el, handler);
  observer.observe(el);
  return () => {
    const h = handlers.get(el);
    if (h === handler) {
      handlers.delete(el);
      viewHandlers.delete(el);
      observer!.unobserve(el);
    }
  };
}

export interface ViewOptions {
  /** Only report the first time the element enters the viewport. */
  once?: boolean;
  threshold?: number;
  rootMargin?: string;
}

/**
 * Track whether an element is on screen. Returns a ref to attach and the
 * current visible state. With `once`, the value stays true after first entry.
 */
export function useInView<T extends Element>(options: ViewOptions = {}): { ref: RefObject<T | null>; inView: boolean } {
  const { once = false, threshold = 0.2, rootMargin = '0px 0px -8% 0px' } = options;
  const ref = useRef<T | null>(null);
  const [inView, setInView] = useState(false);
  const onceRef = useRef(once);
  onceRef.current = once;

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    if (typeof IntersectionObserver === 'undefined') {
      setInView(true);
      return;
    }
    let done = false;
    const stop = observeView(
      el,
      { threshold, rootMargin },
      (visible) => {
        if (done) return;
        if (visible) {
          if (onceRef.current) {
            done = true;
            setInView(true);
            stop();
          } else {
            setInView(true);
          }
        } else if (!onceRef.current) {
          setInView(false);
        }
      },
    );
    return stop;
  }, [threshold, rootMargin]);

  return { ref, inView };
}

/**
 * Adds `.in-view` to an element while it is on screen. Use this with CSS
 * timelines: `.m-on .x { animation: … paused both } .m-on .in-view .x { animation-play-state: running }`.
 */
export function useInViewClass<T extends HTMLElement>(options: ViewOptions = {}) {
  const { ref, inView } = useInView<T>(options);
  return { ref, inView };
}

/* ---------------------------------------------------------------- count up */

export function easeOutCubic(t: number) {
  return 1 - Math.pow(1 - t, 3);
}

export function useCountUp(
  target: number,
  options: { run?: boolean; duration?: number; from?: number; delay?: number } = {},
): number {
  const { run = true, duration = 1200, from = 0, delay = 0 } = options;
  const reduced = useReducedMotion();
  const [value, setValue] = useState(reduced ? target : from);
  const valueRef = useRef(reduced ? target : from);

  useEffect(() => {
    if (reduced) {
      valueRef.current = target;
      setValue(target);
      return;
    }
    if (!run) {
      valueRef.current = from;
      setValue(from);
      return;
    }
    let elapsed = -delay;
    let started = false;
    let startVal = from;
    let live = true;
    const unsub = subscribeTicker((dt) => {
      if (!live) return;
      elapsed += dt;
      if (elapsed < 0) return;
      if (!started) {
        started = true;
        startVal = valueRef.current;
      }
      const p = Math.min(1, elapsed / duration);
      const next = startVal + (target - startVal) * easeOutCubic(p);
      valueRef.current = next;
      setValue(next);
      if (p >= 1) {
        live = false;
        unsub();
      }
    });
    return () => {
      live = false;
      unsub();
    };
  }, [run, target, duration, from, delay, reduced]);

  return value;
}

export function formatMoney(value: number, decimals = 2) {
  const sign = value < 0 ? '-' : '';
  const fixed = Math.abs(value).toFixed(decimals);
  const [whole, frac] = fixed.split('.');
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  return frac ? `${sign}$${grouped}.${frac}` : `${sign}$${grouped}`;
}

/* ---------------------------------------------------------------- script */

export interface SceneCue {
  /** Time in ms from the start of the loop. Cues must be sorted by `at`. */
  at: number;
  run: () => void;
}

/**
 * One looping, scripted scene. Ticks with the shared frame loop and fires
 * each cue when its time comes. When `duration` passes, the clock wraps and
 * the cues run again from the top. `playing = false` freezes the clock in
 * place (used for offscreen pause and reduced motion).
 */
export function useScript(cues: SceneCue[], options: { duration: number; playing?: boolean }) {
  const { duration, playing = true } = options;
  const cuesRef = useRef(cues);
  cuesRef.current = cues;
  const durationRef = useRef(duration);
  durationRef.current = duration;
  const elapsedRef = useRef(0);
  const indexRef = useRef(0);

  useEffect(() => {
    if (!playing) return;
    return subscribeTicker((dt) => {
      elapsedRef.current += dt;
      const list = cuesRef.current;
      let guard = 0;
      while (indexRef.current < list.length && list[indexRef.current].at <= elapsedRef.current && guard < 200) {
        const cue = list[indexRef.current];
        indexRef.current += 1;
        guard += 1;
        cue.run();
      }
      if (elapsedRef.current >= durationRef.current) {
        elapsedRef.current -= durationRef.current;
        indexRef.current = 0;
        const first = cuesRef.current[0];
        if (first && first.at > 0) {
          // Next frame picks up cues from the top.
        }
      }
    });
  }, [playing]);

  /** Restart the clock at zero. Useful for replay buttons. */
  return {
    restart() {
      elapsedRef.current = 0;
      indexRef.current = 0;
      cuesRef.current.forEach((cue) => {
        if (cue.at === 0) cue.run();
      });
    },
  };
}

/** Drives a value from 0 to 1 over `duration` ms whenever `run` turns true. */
export function useProgress(run: boolean, duration = 1000, delay = 0): number {
  const reduced = useReducedMotion();
  const [value, setValue] = useState(reduced ? 1 : 0);
  const ref = useRef(reduced ? 1 : 0);
  useEffect(() => {
    if (reduced) {
      ref.current = 1;
      setValue(1);
      return;
    }
    if (!run) {
      ref.current = 0;
      setValue(0);
      return;
    }
    let elapsed = -delay;
    let live = true;
    let unsub = () => {};
    unsub = subscribeTicker((dt) => {
      if (!live) return;
      elapsed += dt;
      if (elapsed < 0) return;
      const p = Math.min(1, elapsed / duration);
      ref.current = p;
      setValue(p);
      if (p >= 1) {
        live = false;
        unsub();
      }
    });
    return () => {
      live = false;
      unsub();
    };
  }, [run, duration, delay, reduced]);
  return value;
}

/* ---------------------------------------------------------------- flip */

/**
 * FLIP layout helper. Give animated children a `data-flip="unique-id"` attribute
 * and render them inside the returned ref. After every render, children that
 * moved get a short spring from their old spot to their new spot. This makes
 * list re-orders (a job moving to Done, a hand joining the org chart) look
 * smooth without extra libraries.
 */
export function useFlipLayout<T extends HTMLElement>(
  deps: unknown[],
  options: { duration?: number; easing?: string; selector?: string } = {},
) {
  const { duration = 460, easing = 'cubic-bezier(0.2, 0.8, 0.25, 1.12)', selector = '[data-flip]' } = options;
  const ref = useRef<T | null>(null);
  const prev = useRef<Map<string, DOMRect>>(new Map());
  const reduced = useReducedMotion();
  const reducedRef = useRef(reduced);
  reducedRef.current = reduced;

  useLayoutEffect(() => {
    const root = ref.current;
    if (!root) return;
    const nodes = Array.from(root.querySelectorAll<HTMLElement>(selector));
    const next = new Map<string, DOMRect>();
    nodes.forEach((el) => {
      const id = el.dataset.flip;
      if (!id) return;
      const rect = el.getBoundingClientRect();
      next.set(id, rect);
      const old = prev.current.get(id);
      if (old && !reducedRef.current && typeof el.animate === 'function') {
        const dx = old.left - rect.left;
        const dy = old.top - rect.top;
        if (Math.abs(dx) > 1 || Math.abs(dy) > 1) {
          el.animate(
            [
              { transform: `translate(${dx}px, ${dy}px)`, offset: 0 },
              { transform: 'none', offset: 1 },
            ],
            { duration, easing },
          );
        }
      }
    });
    prev.current = next;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);

  return ref;
}

/* ---------------------------------------------------------------- misc */

/** Stable small integer from a string, used for varied animation delays. */
export function hashSeed(input: string | number): number {
  const text = String(input);
  let hash = 0;
  for (let i = 0; i < text.length; i += 1) {
    hash = (hash * 31 + text.charCodeAt(i)) | 0;
  }
  return Math.abs(hash);
}

/** True when the user has asked for reduced motion at this moment. */
export function prefersReducedMotion(): boolean {
  return queryReduce();
}
