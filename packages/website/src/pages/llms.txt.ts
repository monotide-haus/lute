import type { APIRoute } from "astro";
import { llmsPages } from "../lib/llms";
import { versions } from "../lib/versions";

export const GET: APIRoute = async ({ site }) => {
  const list = (await llmsPages()).map(
    ({ id, data }) => `- [${data.title}](${new URL(`/${id}/`, site)}): ${data.description}`,
  );
  return new Response(`# Lute

> Lute is a statically analyzable narrative language for branching games: \`.lute\` documents compile to a versioned JSON IR plus CEL. Write dialogue, quests, cinematic beats, and relational world state; check reachability, simulate outcomes, and compile before you ship.

The current language version is **${versions.language}** and the current IR version is **${versions.ir}**.

## Check a file

Run \`lute check <file> --json\`, or \`lute check --project <dir> --json\` for a whole project. \`lute context <file> --json\` prints what the project lets that file say. Read it before you write. For a new scene, quest, lore entry or schema, make the file with \`lute new\` first.

With \`--json\`, a command prints one line, \`{ok, data | error, meta}\`, and leaves stderr empty. Branch on the exit status:

- \`0\`: success. The report is in \`data\`.
- \`1\`: the command ran and its answer is negative, or it could not finish. \`error.code\` says which, such as \`CHECK_FAILED\` or \`TRACE_INCOMPLETE\`; the report, when there is one, is in \`data\`.
- \`2\`: the call was refused and nothing changed on disk. There is no \`data\`; read \`error.code\`.

## Pages

The text of every page below is in one file: ${new URL("/llms-full.txt", site)}

${list.join("\n")}
`);
};
