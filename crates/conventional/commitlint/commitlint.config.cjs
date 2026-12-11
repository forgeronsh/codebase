// The configuration Codebase gives commitlint: config-conventional, unchanged, and nothing else.
// commitlint is run with `--config` on this file, which makes it load this file alone: the
// repository's own commitlint configuration is never read.
//
// config-conventional is the one the repository installed from its package.json, found from the
// folder commitlint runs in.
module.exports = {
  extends: [require.resolve("@commitlint/config-conventional", { paths: [process.cwd()] })],
};
