/**
 * Animated `<details>`: the sidebar groups, the docs' own disclosures and the
 * mobile "On this page" dropdown. `<details>` opens and closes in one frame
 * (and `::details-content` is not in every engine), so the toggle is driven
 * from the summary: open at once and animate in, animate out and then close.
 *
 * Reduced motion: the height does not animate; the content fades instead.
 */
import { motion, reducedMotion } from "./motion";

const SELECTOR =
  ".sidebar-content details, .sl-markdown-content details, mobile-starlight-toc details";
/** Disclosures whose content floats over the page: it fades and slides, it does not push. */
const OVERLAY = "mobile-starlight-toc details";

interface Running {
  readonly animations: Animation[];
  /** The direction in flight. */
  readonly opening: boolean;
}

const running = new WeakMap<HTMLDetailsElement, Running>();

const summaryOf = (details: HTMLDetailsElement): HTMLElement | null =>
  details.querySelector<HTMLElement>(":scope > summary");

const bodyOf = (details: HTMLDetailsElement): HTMLElement[] =>
  [...details.children].filter(
    (child): child is HTMLElement => child instanceof HTMLElement && child.tagName !== "SUMMARY",
  );

/** The element's height closed and open, measured without painting in between. */
const heights = (details: HTMLDetailsElement): { closed: number; open: number } => {
  const wasOpen = details.open;
  details.open = false;
  const closed = details.getBoundingClientRect().height;
  details.open = true;
  const open = details.getBoundingClientRect().height;
  details.open = wasOpen;
  return { closed, open };
};

const finish = (details: HTMLDetailsElement, state: Running, closeAfter: boolean): void => {
  if (running.get(details) !== state) return;
  running.delete(details);
  details.removeAttribute("data-disclosure-running");
  if (closeAfter) details.open = false;
};

const run = (details: HTMLDetailsElement, opening: boolean): void => {
  const { enter, exit, shift, easeOut, easeIn } = motion();
  const duration = opening ? enter : exit;
  const easing = opening ? easeOut : easeIn;
  const previous = running.get(details);
  const fromHeight = details.getBoundingClientRect().height;
  if (previous !== undefined) for (const animation of previous.animations) animation.cancel();

  details.open = true;
  details.setAttribute("data-disclosure-running", "");
  const animations: Animation[] = [];
  const state: Running = { animations, opening };
  running.set(details, state);

  if (details.matches(OVERLAY) || reducedMotion()) {
    // Fade (and, outside reduced motion, a short slide) of the content only.
    const targets = details.matches(OVERLAY)
      ? [...details.querySelectorAll<HTMLElement>(":scope > :not(summary)")]
      : bodyOf(details);
    const out = { opacity: 0, transform: `translateY(${opening ? shift : -shift}px)` };
    const rest = { opacity: 1, transform: "none" };
    for (const target of targets) {
      animations.push(
        target.animate(opening ? [out, rest] : [rest, out], { duration, easing, fill: "both" }),
      );
    }
  } else {
    const { closed, open } = heights(details);
    const to = opening ? open : closed;
    const from = previous === undefined ? (opening ? closed : open) : fromHeight;
    animations.push(
      details.animate([{ height: `${from}px` }, { height: `${to}px` }], { duration, easing }),
    );
  }

  const settle = Promise.all(animations.map((animation) => animation.finished));
  settle.then(
    () => {
      for (const animation of animations) animation.cancel();
      finish(details, state, !opening);
    },
    (error) => console.debug("disclosure animation cancelled", error),
  );
  if (animations.length === 0) finish(details, state, !opening);
};

document.addEventListener(
  "click",
  (event) => {
    if (!(event.target instanceof Element)) return;
    const summary = event.target.closest("summary");
    const details = summary?.parentElement;
    if (
      !(details instanceof HTMLDetailsElement) ||
      !details.matches(SELECTOR) ||
      summaryOf(details) !== summary
    )
      return;
    // Links inside a summary keep their own behaviour.
    if (event.target.closest("a") !== null) return;
    event.preventDefault();
    const state = running.get(details);
    const opening = state === undefined ? !details.open : !state.opening;
    run(details, opening);
  },
  true,
);
