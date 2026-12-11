// Records the commit message corpus with commitlint's verdicts into commit-corpus.json.
//
// Run once, by hand, never by the tests (no Node and no network in the test suite). To record again:
//
//   npm install --prefix /tmp/commitlint --save-exact \
//     @commitlint/lint@21.3.0 @commitlint/load@21.3.0 @commitlint/config-conventional@21.3.0
//   node crates/conventional/tests/fixtures/record.mjs /tmp/commitlint \
//     > crates/conventional/tests/fixtures/commit-corpus.json
//
// The configuration is config-conventional 21.3.0 unchanged. The machine output is the report that
// commitlint's Node API (`lint`) returns for a message, kept whole under `raw`; `verdict` is the
// same report reduced to what a mapping reads: valid, and the names of the rules that failed
// (errors) or warned (warnings).

import { pathToFileURL } from "node:url";
import { join } from "node:path";
import { readFileSync } from "node:fs";

const dir = process.argv[2];
if (!dir) {
  console.error("usage: node record.mjs <directory where the commitlint packages are installed>");
  process.exit(2);
}
const load = async (name) => {
  const root = join(dir, "node_modules", name);
  const { main } = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
  return import(pathToFileURL(join(root, main)).href);
};
const version = (name) => JSON.parse(readFileSync(join(dir, "node_modules", name, "package.json"), "utf8")).version;

const { default: lint } = await load("@commitlint/lint");
const { default: loadConfig } = await load("@commitlint/load");
const config = await loadConfig({ extends: ["@commitlint/config-conventional"] }, { cwd: dir });

const long = (n) => "feat: a" + "a".repeat(n - "feat: a".length);

// Hand cases: the rules of spike 04, section 3.2, one case each, boundaries on both sides.
const hand = [
  ["valid, plain", "feat: add parser"],
  ["valid, scope", "feat(core): add parser"],
  ["valid, breaking mark", "fix(cli)!: drop the flag"],
  ["valid, breaking mark without scope", "feat!: drop the flag"],
  ["empty scope: commitlint accepts it", "feat(): x"],
  ["space before the colon after revert: commitlint ignores it", "revert : x"],
  ["space before the colon", "feat : x"],
  ["revert with its body", "revert: feat: add parser\n\nThis reverts commit 1234567."],
  ["Merge message, ignored by default", "Merge branch 'main' into topic"],
  ["Merge pull request, ignored by default", "Merge pull request #1 from a/b"],
  ["fixup! message, ignored by default", "fixup! feat: add parser"],
  ["squash! message, ignored by default", "squash! fix: x"],
  ["git revert subject, ignored by default", "Revert \"feat: add parser\""],
  ["uppercase type", "Feat: add parser"],
  ["all-uppercase type", "FEAT: add parser"],
  ["no space after the colon", "feat:add parser"],
  ["colon alone", "feat:"],
  ["type alone", "feat"],
  ["no type", "add parser"],
  ["type not in the list", "wip: add parser"],
  ["empty message", ""],
  ["empty subject", "feat: "],
  ["subject ends with a period", "feat: add parser."],
  ["subject in sentence case", "feat: Add parser"],
  ["subject in upper case", "feat: ADD PARSER"],
  ["scope in upper case", "feat(Core): add parser"],
  ["two scopes", "feat(a,b): add parser"],
  ["scope with a slash", "feat(a/b): add parser"],
  ["header of 100 characters, the limit", long(100)],
  ["header of 101 characters, over the limit", long(101)],
  ["missing blank line before the body", "feat: x\nbody without a blank line"],
  ["blank line before the body", "feat: x\n\nbody with a blank line"],
  ["body line of 100 characters, the limit", "feat: x\n\n" + "b".repeat(100)],
  ["body line of 101 characters, over the limit", "feat: x\n\n" + "b".repeat(101)],
  ["footer after the body", "feat: x\n\nbody\n\nCloses #1"],
  ["footer with no blank line before it", "feat: x\n\nbody\nCloses #1"],
  ["BREAKING CHANGE footer", "feat: x\n\nBREAKING CHANGE: the flag is gone"],
  ["footer line of 101 characters", "feat: x\n\nbody\n\nRefs: " + "r".repeat(95)],
  ["trailing newline", "feat: x\n"],
  ["leading space", " feat: x"],
  ["trailing space in the header", "feat: x "],
  ["CRLF line ends", "feat: x\r\n\r\nbody"],
  ["comment line", "feat: x\n\n# a comment"],
  ["non-ASCII subject", "feat: ajouter l'analyseur de crédits"],
  ["Initial commit", "Initial commit"],
].map(([name, message]) => ({ name, message }));

// Combinatorial set: every combination of the parts of a header, in this order, 960 messages.
const types = ["feat", "fix", "docs", "revert", "Feat", "FEAT", "wip", "chore"];
const scopes = ["", "(core)", "()", "(a,b)", "(Core)"];
const marks = ["", "!"];
const colons = [": ", ":", " : "];
const subjects = ["add parser", "Add parser", "add parser.", ""];
const combinatorial = [];
for (const type of types)
  for (const scope of scopes)
    for (const mark of marks)
      for (const colon of colons)
        for (const subject of subjects) combinatorial.push({ message: `${type}${scope}${mark}${colon}${subject}` });

const record = async (cases) => {
  const out = [];
  for (const c of cases) {
    const raw = await lint(c.message, config.rules, {
      parserOpts: config.parserPreset?.parserOpts,
      ignores: config.ignores,
      defaultIgnores: config.defaultIgnores,
    });
    const names = (list) => list.map((r) => r.name);
    out.push({ ...c, verdict: { valid: raw.valid, errors: names(raw.errors), warnings: names(raw.warnings) }, raw });
  }
  return out;
};

const lines = (cases) => "[\n" + cases.map((c) => "  " + JSON.stringify(c)).join(",\n") + "\n]";
const recorded = {
  commitlint: version("@commitlint/lint"),
  "config-conventional": version("@commitlint/config-conventional"),
  node: process.version,
  date: new Date().toISOString().slice(0, 10),
  install:
    "npm install --prefix /tmp/commitlint --save-exact @commitlint/lint@21.3.0 @commitlint/load@21.3.0 @commitlint/config-conventional@21.3.0",
  command: "node crates/conventional/tests/fixtures/record.mjs /tmp/commitlint > crates/conventional/tests/fixtures/commit-corpus.json",
  config: "extends @commitlint/config-conventional, unchanged",
  api: "lint() of @commitlint/lint, with the rules, parserPreset.parserOpts, ignores and defaultIgnores that @commitlint/load resolves",
};
process.stdout.write(
  `{\n"recorded": ${JSON.stringify(recorded, null, 1)},\n"hand": ${lines(await record(hand))},\n"combinatorial": ${lines(await record(combinatorial))}\n}\n`,
);
