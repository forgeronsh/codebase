# Routing

## Routing: a provider per file type

The provider of a file is chosen by the file's type, not by the language of its project: Biome formats JSON as well as TypeScript, and one folder can hold several languages. A file's type comes from its name alone: `.rs` is `rust`; `.ts` and `.tsx` are `typescript`; `.js` is `javascript`; `.json` is `json`; `.toml` is `toml`; `.yaml` and `.yml` are `yaml`; `.md` is `markdown`; a file named `Dockerfile` is `dockerfile`. Any other name (`LICENSE`, `Dockerfile.dev`, `main.RS`) has no known type and is covered by no adapter. The type is also what a configuration and an adapter call a *language*.

An adapter declares the languages it covers for each intention it serves; without `languages`, it covers none:

```toml
[intentions.lint]
output = "json"
capabilities = ["check", "position", "rule"]
check = ["--reporter=json"]
languages = ["typescript", "javascript", "json"]
```

The configuration gives, per intention, a default adapter per language and exceptions per folder:

```toml
[intentions.lint.default]
rust = "clippy"
typescript = "oxlint"

[intentions.lint.folders."packages/ui"]
typescript = "biome"
```

A folder is written from the root of the repository, with `/` between names, and no `.`, `..` or `/` at either end. For a file, the adapter is the first of:

1. the exception of the nearest folder above the file that names its language (`packages/ui` holds `packages/ui/a.ts`, not `packages/uikit/a.ts`; a folder that does not name the language leaves the choice to the folder above it);
2. the default for its language;
3. the adapter the intention names alone (`[intentions.lint] adapter = "name"`), when it declares the language.

The form `[intentions.lint] adapter = "name"` keeps working: with no default or exception, and a workspace-scoped adapter, `codebase lint` runs that one adapter once, with no file list, as before. Any other intention is routed (see [Several providers in one lint](projects.md#several-providers-in-one-lint)), and an intention that only has `default` and `folders` is one. Each file is routed to at most one adapter, and that adapter declares the file's language: a configuration that gives a language to an adapter that does not declare it is refused, with the line of the configuration, before anything runs.

`codebase config` shows, after each intention's own adapter, its defaults and exceptions, each with the adapter and the provider it drives:

```text
lint default rust: clippy (clippy)
lint default typescript: oxlint (oxlint)
lint exception packages/ui typescript: biome (biome)
```

The core's `routing::route` is the pure function behind it: for an intention and a list of paths relative to the root, it gives the files each adapter covers, in adapter name order, and the files no adapter covers. A path that is not clean (`./a.ts`, `..`, absolute, with a `\`) is refused, not normalised. File types from content (a shebang) and the generation of provider configurations are not part of it.
