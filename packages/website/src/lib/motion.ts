/**
 * Motion tokens for scripts. The durations live in `styles/motion.css`
 * (`:root { --motion-* }`); this reads them back so a script and a stylesheet
 * can never disagree, and so the reduced-motion values arrive with the media
 * query instead of a second table.
 */

const root = (): CSSStyleDeclaration => getComputedStyle(document.documentElement);

const ms = (name: string): number => {
  const raw = root().getPropertyValue(name).trim();
  if (raw.endsWith("ms")) return Number.parseFloat(raw);
  if (raw.endsWith("s")) return Number.parseFloat(raw) * 1000;
  throw new Error(`motion token ${name} is not a time: "${raw}"`);
};

/**
 * Wait until `styles/motion.css` has been applied to `:root`.
 *
 * Module scripts in WebKit can run before `<link rel="stylesheet">` finishes
 * loading on a cold cache, leaving `motion()` with empty custom properties.
 */
export const motionReady = (): Promise<void> => {
  if (document.readyState === "complete") return Promise.resolve();
  const pending = [...document.querySelectorAll<HTMLLinkElement>('link[rel="stylesheet"]')].filter(
    (link) => link.sheet === null,
  );
  if (pending.length === 0 && root().getPropertyValue("--motion-enter").trim() !== "") {
    return Promise.resolve();
  }
  return new Promise((resolve) => {
    let settled = false;
    const finish = () => {
      if (settled) return;
      settled = true;
      window.removeEventListener("load", finish);
      for (const link of pending) {
        link.removeEventListener("load", onLink);
        link.removeEventListener("error", onLink);
      }
      resolve();
    };
    let remaining = pending.length;
    const onLink = () => {
      remaining -= 1;
      if (remaining === 0 && root().getPropertyValue("--motion-enter").trim() !== "") finish();
    };
    window.addEventListener("load", finish, { once: true });
    for (const link of pending) {
      link.addEventListener("load", onLink, { once: true });
      link.addEventListener("error", onLink, { once: true });
    }
  });
};

const px = (name: string): number => {
  const probe = document.createElement("div");
  probe.style.cssText = `position:absolute;visibility:hidden;width:var(${name})`;
  document.body.append(probe);
  const width = probe.getBoundingClientRect().width;
  probe.remove();
  return width;
};

export interface Motion {
  /** Milliseconds a thing takes to arrive. */
  readonly enter: number;
  /** Milliseconds a thing takes to leave; always shorter than `enter`. */
  readonly exit: number;
  /** Milliseconds a layout move takes. */
  readonly move: number;
  /** Milliseconds a value takes to settle once written. */
  readonly settle: number;
  /** Milliseconds feedback stays before it clears. */
  readonly hold: number;
  /** CSS pixels a slide travels; 0 when reduced motion asks for fades only. */
  readonly shift: number;
  readonly easeOut: string;
  readonly easeIn: string;
}

/** The current tokens (re-read on every call: the media query may change). */
export const motion = (): Motion => ({
  enter: ms("--motion-enter"),
  exit: ms("--motion-exit"),
  move: ms("--motion-move"),
  settle: ms("--motion-settle"),
  hold: ms("--motion-hold"),
  shift: px("--motion-shift"),
  easeOut: root().getPropertyValue("--ease-out").trim(),
  easeIn: root().getPropertyValue("--ease-in").trim(),
});

/** Whether the reader asked for less movement. Movement then becomes a fade. */
export const reducedMotion = (): boolean =>
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;
