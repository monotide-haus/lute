import type { APIRoute } from "astro";
import { llmsPages } from "../lib/llms";

// A fenced block, kept as it is, or a comment at the start of a line, dropped:
// the comments are markers for the repository's checks, not text.
const FENCE_OR_COMMENT =
  /^[ \t]*(`{3,}|~{3,})[^\n]*\n[\s\S]*?^[ \t]*\1[`~]*[ \t]*$|^(?:<!--(?:(?!-->)[\s\S])*-->|\{\/\*(?:(?!\*\/\})[\s\S])*\*\/\})[ \t]*\n+/gm;

export const GET: APIRoute = async ({ site }) => {
  const pages = (await llmsPages()).map(({ id, data, body }) => {
    if (body === undefined) throw new Error(`${id}: the content loader kept no body`);
    const text = body.replace(FENCE_OR_COMMENT, (match, fence) => (fence ? match : "")).trim();
    return `# ${data.title}\n\nSource: ${new URL(`/${id}/`, site)}\n\n> ${data.description}\n\n${text}\n`;
  });
  return new Response(pages.join("\n"));
};
