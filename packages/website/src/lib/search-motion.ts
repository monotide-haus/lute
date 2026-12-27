/**
 * Pagefind's UI removes the results it is replacing in the same frame it
 * paints the new ones, and hides the whole drawer the moment the box is
 * emptied. Before it reacts to a keystroke, leave a copy of what is on screen
 * in place and fade that copy out (durations: `styles/motion.css`). The
 * arriving results fade in through CSS.
 */
import { motion } from "./motion";

const container = (): HTMLElement | null => document.getElementById("starlight__search");

document.addEventListener(
  "input",
  (event) => {
    const input = event.target;
    const host = container();
    if (host === null || !(input instanceof HTMLInputElement) || !host.contains(input)) return;
    const drawer = host.querySelector<HTMLElement>(
      ".pagefind-ui__drawer:not(.pagefind-ui__hidden)",
    );
    if (
      drawer === null ||
      drawer.querySelector(".pagefind-ui__result, .pagefind-ui__message") === null
    )
      return;
    if (host.querySelector(".lute-search-ghost") !== null) return;
    const hostBox = host.getBoundingClientRect();
    const box = drawer.getBoundingClientRect();
    const ghost = drawer.cloneNode(true);
    if (!(ghost instanceof HTMLElement)) return;
    ghost.classList.add("lute-search-ghost");
    ghost.setAttribute("aria-hidden", "true");
    ghost.removeAttribute("id");
    ghost.style.cssText = `top:${box.top - hostBox.top}px;left:${box.left - hostBox.left}px;width:${box.width}px;height:${box.height}px;overflow:hidden`;
    // The copy must not replay the arrival fade.
    for (const node of ghost.querySelectorAll<HTMLElement>(
      ".pagefind-ui__result, .pagefind-ui__message",
    ))
      node.style.animation = "none";
    host.append(ghost);
    window.setTimeout(() => ghost.remove(), motion().exit);
  },
  true,
);
