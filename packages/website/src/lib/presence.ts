/**
 * Appearing, disappearing and replaced content for script-driven UI (the
 * playground). Durations and curves come from `styles/motion.css` through
 * `motion.ts`; reduced motion arrives as a zero `shift` and shorter durations,
 * so both helpers become plain fades there.
 */
import { motion } from "./motion";

const running = new WeakMap<HTMLElement, Animation>();

/**
 * Show or hide an element that uses the `hidden` attribute. Showing removes
 * `hidden` and fades the element in; hiding fades it out first and sets
 * `hidden` once it has left. Resolves when the element has settled.
 */
export const setVisible = async (el: HTMLElement, visible: boolean): Promise<void> => {
  if (!visible && el.hidden) {
    running.get(el)?.cancel();
    return;
  }
  const { enter, exit, shift, easeIn, easeOut } = motion();
  running.get(el)?.cancel();
  if (visible) {
    el.hidden = false;
    const animation = el.animate(
      [
        { opacity: 0, transform: `translateY(${shift}px)` },
        { opacity: 1, transform: "none" },
      ],
      { duration: enter, easing: easeOut },
    );
    running.set(el, animation);
    // failure-policy: a newer call cancels this fade and takes over the element.
    await animation.finished.catch((error) => console.debug("fade-in cancelled", error));
    return;
  }
  const animation = el.animate(
    [
      { opacity: 1, transform: "none" },
      { opacity: 0, transform: `translateY(${-shift}px)` },
    ],
    { duration: exit, easing: easeIn, fill: "forwards" },
  );
  running.set(el, animation);
  const finished = await animation.finished.then(
    () => true,
    (error) => {
      console.debug("fade-out cancelled", error);
      return false;
    },
  );
  if (!finished) return;
  el.hidden = true;
  animation.cancel();
};

/**
 * Replace what an element shows. `update` changes the element as usual; when
 * that changed anything, a copy of the old content stays in place and fades
 * out (quickly, after a beat) while the new content fades in beneath it.
 * The element's offset parent must be positioned.
 */
export const crossfade = (el: HTMLElement, update: () => void): void => {
  const parent = el.offsetParent;
  if (!(parent instanceof HTMLElement) || el.hidden) return update();
  const before = el.innerHTML;
  const ghost = el.cloneNode(true);
  if (!(ghost instanceof HTMLElement)) return update();
  update();
  if (el.innerHTML === before) return;
  const { enter, exit, easeIn, easeOut } = motion();
  for (const node of ghost.querySelectorAll("[id]")) node.removeAttribute("id");
  ghost.removeAttribute("id");
  ghost.setAttribute("aria-hidden", "true");
  ghost.style.cssText = `position:absolute;top:${el.offsetTop}px;left:${el.offsetLeft}px;width:${el.offsetWidth}px;height:${el.offsetHeight}px;margin:0;overflow:hidden;pointer-events:none`;
  parent.append(ghost);
  el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: enter, easing: easeOut });
  const leaving = ghost.animate([{ opacity: 1 }, { opacity: 0 }], {
    duration: exit,
    delay: enter - exit,
    easing: easeIn,
    fill: "both",
  });
  void leaving.finished.then(
    () => ghost.remove(),
    () => ghost.remove(),
  );
};
