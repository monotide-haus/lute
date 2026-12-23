#!/usr/bin/env bash
# Re-record every generated file in the conformance corpus with the CLI
# (conformance/README.md, "Regenerating"). Never hand-edit the outputs; edit a
# fixture's source/mock/schema/translation and run this again.
#
#   cargo build -p lute-cli && conformance/regenerate.sh
#
# Every recorded report is the `data` of a `--json` answer, pretty-printed with
# sorted keys (`jq -S .data`).
#
# Replay fixtures: `lute compile source.lute -o artifact.json` (adding
#   `--locale-bundle locales.json`, itself `lute loc import loc/*.json`, when the
#   fixture has translations), then `lute run artifact.json --mock mock.yaml
#   [--entry …] [--beat …] --json | jq -S .data > expected.json`.
# invalid/removed-*: the compiled artifact is mutated by invalid/derive.py and
#   expected.json pins the `error.message` `lute run` refuses with and its exit
#   code.
# invalid/stale-minor and invalid/owned-write are hand-built artifacts the
#   compiler cannot produce; they are not regenerated.
# diagnostics/*: expected.json is the diagnostics report with the fixture's
#   absolute directory prefix removed.
set -euo pipefail
# Regeneration never writes the developer's telemetry (dsl 0.43.0 §6).
export LUTE_TELEMETRY=0
root=$(cd "$(dirname "$0")/.." && pwd)
lute=${LUTE:-$root/target/debug/lute}
[[ -x "$lute" ]] || { echo "missing binary: $lute (cargo build -p lute-cli)" >&2; exit 2; }
cd "$root/conformance"

# Replay and invalid-runtime fixtures.
while IFS= read -r src; do
  d=$(dirname "$src")
  case "$d" in
    ./invalid/stale-minor|./invalid/owned-write) continue ;;
  esac
  compile=(compile "$d/source.lute" -o "$d/artifact.json")
  if compgen -G "$d/loc/*.json" >/dev/null; then
    "$lute" loc import "$d"/loc/*.json -o "$d/locales.json"
    compile+=(--locale-bundle "$d/locales.json")
  fi
  "$lute" "${compile[@]}"
  run=(run "$d/artifact.json" --mock "$d/mock.yaml")
  [[ -f "$d/entry.txt" ]] && run+=(--entry "$(cat "$d/entry.txt")")
  [[ -f "$d/beat.txt" ]] && run+=(--beat "$(cat "$d/beat.txt")")
  case "$d" in
    ./invalid/*)
      python3 invalid/derive.py "$(basename "$d")" "$d/artifact.json"
      status=0
      answer=$("$lute" "${run[@]}" --json) || status=$?
      [[ "$status" -ne 0 ]] || { echo "$d: lute run accepted the invalid artifact" >&2; exit 1; }
      python3 - "$d/expected.json" "$status" "$answer" <<'PY'
import json, sys
path, status, answer = sys.argv[1], int(sys.argv[2]), json.loads(sys.argv[3])
error = answer["error"]["message"].strip().removeprefix("lute run: ").split(";")[0]
with open(path, "w", encoding="utf-8") as f:
    f.write(json.dumps({"error": error, "exit": status}, indent=2, ensure_ascii=False) + "\n")
PY
      ;;
    *)
      status=0
      answer=$("$lute" "${run[@]}" --json) || status=$?
      [[ "$status" -eq 0 || "$(jq -r .error.code <<<"$answer")" == RUN_INCOMPLETE ]] ||
        { echo "$d: lute run exited $status: $answer" >&2; exit 1; }
      jq -S .data <<<"$answer" > "$d/expected.json"
      ;;
  esac
  echo "recorded $d"
done < <(find . -name source.lute -not -path './edit-tasks/*' -not -path './diagnostics/*' | sort)

# Runtime session event streams and their seed/input halves. `--events` does not
# judge `expect:`, so each script first plays without it.
for project in session/*/project; do
  case_dir=${project%/project}
  report=$("$lute" play --project "$project" --script "$project/script.play.yaml") ||
    { printf '%s\n' "$report" >&2; exit 1; }
  "$lute" play --project "$project" --script "$project/script.play.yaml" --events > "$case_dir/expected.jsonl"
  jq -c 'if has("seed") then {seed:.seed} else {input:.input} end' "$case_dir/expected.jsonl" > "$case_dir/inputs.jsonl"
  echo "recorded $case_dir session"
done
runtime_fixture="$root/crates/lute-runtime-wasm/tests/fixtures/hub-once"
"$lute" compile --project "$root/conformance/session/hub-once/project" -o "$runtime_fixture"
jq -n --argjson hub "$(cat "$runtime_fixture/hub.lute.json")" \
  '{"hub.lute.json":$hub}' > "$runtime_fixture/artifacts.json"

# Diagnostic fixtures: run from the fixture directory so reported paths are
# fixture-relative, then strip the absolute prefix some messages carry.
for d in diagnostics/*/; do
  d=${d%/}
  abs=$(cd "$d" && pwd -P)
  if [[ -f "$d/lute.project.yaml" ]]; then
    cmd=(check --project . --json)
  elif compgen -G "$d/loc/*.json" >/dev/null; then
    (cd "$d" && "$lute" loc import loc/*.json -o locales.json)
    cmd=(compile source.lute --locale-bundle locales.json --json)
  else
    cmd=(check source.lute --json)
  fi
  status=0
  answer=$(cd "$d" && "$lute" "${cmd[@]}") || status=$?
  [[ "$status" -eq 1 ]] || { echo "$d: expected exit 1, got $status" >&2; exit 1; }
  out=$(jq -S .data <<<"$answer")
  printf '%s\n' "${out//$abs\//}" > "$d/expected.json"
  echo "recorded $d"
done
