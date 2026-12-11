// Records what the commitlint command line prints for every message of commit-corpus.json, with
// the configuration and the formatter that Codebase gives it, into commitlint-cli.json.
//
// Run once, by hand, never by the tests (no Node and no network in the test suite). To record again:
//
//   npm install --prefix /tmp/commitlint --save-exact @commitlint/cli@21.3.0 @commitlint/config-conventional@21.3.0
//   node crates/conventional/tests/fixtures/record-cli.mjs /tmp/commitlint \
//     > crates/conventional/tests/fixtures/commitlint-cli.json
//
// Each message is written to a file and linted as git's commit-msg hook gives it:
//
//   commitlint --config <config> --format <formatter> --edit <file>
//
// in a git repository whose node_modules is the install above. The config and the formatter are
// the files of crates/conventional/commitlint, the ones Codebase supplies. `exit` is the exit
// code of the process and `stdout` all it printed there, byte for byte; `stderr` is kept for the
// failures only. The `failures` set are runs that go wrong in the ways the exit code alone does
// not tell: they show that exit code 1 is not always a verdict.

import { spawn, execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const dir = process.argv[2];
if (!dir) {
  console.error("usage: node record-cli.mjs <directory where @commitlint/cli is installed>");
  process.exit(2);
}
const here = dirname(fileURLToPath(import.meta.url));
const supplied = join(here, "..", "..", "commitlint");
const corpus = JSON.parse(readFileSync(join(here, "commit-corpus.json"), "utf8"));
const version = (name) => JSON.parse(readFileSync(join(dir, "node_modules", name, "package.json"), "utf8")).version;

const work = mkdtempSync(join(tmpdir(), "codebase-record-"));
const repo = join(work, "repo");
mkdirSync(repo);
execFileSync("git", ["init", "-q", repo]);
symlinkSync(resolve(dir, "node_modules"), join(repo, "node_modules"));
const files = join(work, "supplied");
mkdirSync(files);
for (const name of ["commitlint.config.cjs", "formatter.mjs"]) copyFileSync(join(supplied, name), join(files, name));
const config = join(files, "commitlint.config.cjs");
const formatter = join(files, "formatter.mjs");
const bin = join(repo, "node_modules", ".bin", "commitlint");

const run = (args, cwd = repo) =>
  new Promise((done) => {
    const child = spawn(bin, args, { cwd, stdio: ["ignore", "pipe", "pipe"] });
    const out = [];
    const err = [];
    child.stdout.on("data", (chunk) => out.push(chunk));
    child.stderr.on("data", (chunk) => err.push(chunk));
    child.on("close", (code) =>
      done({ exit: code, stdout: Buffer.concat(out).toString("utf8"), stderr: Buffer.concat(err).toString("utf8") }),
    );
  });

let counter = 0;
const lint = async (message) => {
  const file = join(work, `message-${counter++}`);
  writeFileSync(file, message);
  const { exit, stdout } = await run(["--config", config, "--format", formatter, "--edit", file]);
  return { message, exit, stdout };
};

// Four runs at a time: a run takes a few hundred milliseconds, most of it starting Node.
const all = async (messages) => {
  const out = new Array(messages.length);
  let next = 0;
  const worker = async () => {
    for (let i = next++; i < messages.length; i = next++) out[i] = await lint(messages[i]);
  };
  await Promise.all([worker(), worker(), worker(), worker()]);
  return out;
};

const message = join(work, "ok");
writeFileSync(message, "feat: add parser\n");
const missing = join(work, "missing");
const noRules = join(work, "no-rules.cjs");
writeFileSync(noRules, "module.exports = { rules: {} };\n");
// Paths of the machine that recorded are replaced, and only the first lines of stderr are kept.
const scrub = (text) => text.replaceAll(work, "<work>").replaceAll(resolve(dir), "<install>");
const failure = async (name, args, cwd) => {
  const { exit, stdout, stderr } = await run(args, cwd);
  return {
    name,
    args: args.map(scrub),
    exit,
    stdout: scrub(stdout),
    stderr: scrub(stderr).split("\n").slice(0, 8).join("\n"),
  };
};
// A git repository with no node_modules: config-conventional cannot be found from it.
const bare = join(work, "bare");
mkdirSync(bare);
execFileSync("git", ["init", "-q", bare]);
const failures = [
  await failure("a configuration file that does not exist", ["--config", missing + ".cjs", "--format", formatter, "--edit", message]),
  await failure("a formatter that does not exist", ["--config", config, "--format", missing + ".mjs", "--edit", message]),
  await failure("a message file that does not exist", ["--config", config, "--format", formatter, "--edit", missing]),
  await failure("a configuration with no rules", ["--config", noRules, "--format", formatter, "--edit", message]),
  await failure("an option commitlint does not know", ["--bogus"]),
  await failure("outside a git repository", ["--config", config, "--format", formatter, "--edit", message], work),
  await failure("config-conventional not installed", ["--config", config, "--format", formatter, "--edit", message], bare),
];

const texts = [...corpus.hand, ...corpus.combinatorial].map((c) => c.message);
const recorded = {
  commitlint: version("@commitlint/cli"),
  "config-conventional": version("@commitlint/config-conventional"),
  node: process.version,
  date: new Date().toISOString().slice(0, 10),
  install:
    "npm install --prefix /tmp/commitlint --save-exact @commitlint/cli@21.3.0 @commitlint/config-conventional@21.3.0",
  command:
    "node crates/conventional/tests/fixtures/record-cli.mjs /tmp/commitlint > crates/conventional/tests/fixtures/commitlint-cli.json",
  line: "commitlint --config <commitlint.config.cjs> --format <formatter.mjs> --edit <file>, with the files of crates/conventional/commitlint",
};
const lines = (items) => "[\n" + items.map((c) => "  " + JSON.stringify(c)).join(",\n") + "\n]";
process.stdout.write(
  `{\n"recorded": ${JSON.stringify(recorded, null, 1)},\n"runs": ${lines(await all(texts))},\n"failures": ${lines(failures)}\n}\n`,
);
