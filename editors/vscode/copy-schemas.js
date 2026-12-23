// `vscode:prepublish`: copies the schemas `yamlValidation` names into the
// extension. A copy has no `$id` and refers to the other by file name: the
// ids are names, not addresses, and an editor that resolves them would fetch
// them.
const fs = require("node:fs");
const path = require("node:path");

const BASE = "https://github.com/monotide-haus/lute/schemas/";
const SCHEMAS = ["lute.schema.json", "lute.plugin.json"];

/** The text of the schema `name` as the extension ships it. */
function shippedSchema(name) {
  const source = path.join(__dirname, "../../schemas", name);
  const { $id, ...schema } = JSON.parse(fs.readFileSync(source, "utf8"));
  if ($id !== BASE + name) throw new Error(`${source}: unexpected $id ${$id}`);
  return `${JSON.stringify(schema, null, 2).replaceAll(`"$ref": "${BASE}`, '"$ref": "')}\n`;
}

module.exports = { SCHEMAS, shippedSchema };

if (require.main === module) {
  const target = path.join(__dirname, "schemas");
  fs.mkdirSync(target, { recursive: true });
  for (const name of SCHEMAS) fs.writeFileSync(path.join(target, name), shippedSchema(name));
}
