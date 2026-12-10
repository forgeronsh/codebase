# Spikes of the reframing (December 2026)

Throwaway trials run on 2026-12-10, before this repository was started, to test whether Codebase can be an orchestrator. Codebase runs no tool itself. Each intention (format, lint, secrets, workflow, release…) goes to an interchangeable tool through an adapter. The adapter declares its capabilities, and the result keeps one shape whatever the tool.

Each spike was run by an agent in its own folder on one shared Linux machine (4 cores). The rules of every spike are in [BRIEF.md](BRIEF.md). The reports are kept as written: **in French**, the owner's language, as primary-source records. That is the one exception to this repository's English rule. Every figure in them was measured on that machine, on that day, with the versions they name; none is a general claim. The prototypes, fixtures and raw outputs were not kept: only the reports and the console screenshots.

The work that follows from them is planned in Linear (team `CB`), where each spike is a `Research:` document of the team.

## Index

| Spike | Question | Verdict |
| --- | --- | --- |
| [00-catalogue](00-catalogue/report.md) | Which intentions and which tools exist, and which capabilities recur? ([catalogue](00-catalogue/catalogue.md)) | Realistic under conditions |
| [01-format-lint](01-format-lint/report.md) | Can Prettier, Biome and oxfmt, and ESLint, Biome and oxlint, share one configuration and one result shape? ([rule map](01-format-lint/rule-map.md)) | Realistic under conditions |
| [02-workflow-cache](02-workflow-cache/report.md) | Can one workflow model drive turbo and moon, and their remote caches? | Realistic under conditions |
| [03-templates](03-templates/report.md) | Can Copier be a template provider, compared with the former Rust engine? | Realistic under conditions |
| [04-secrets-commits](04-secrets-commits/report.md) | Secret scanners, commit message linters, git hook managers | Realistic under conditions |
| [05-deps-updates](05-deps-updates/report.md) | Can Renovate, Dependabot, ncu and cargo-outdated give one update proposal? | Realistic under conditions |
| [06-release](06-release/report.md) | Can release planning be neutral, with the forge behind four verbs? | Realistic under conditions |
| [07-noyau](07-noyau/report.md) | A minimal core: intentions, adapters, capabilities, hooks, SARIF | Realistic |
| [08-console](08-console/report.md) | Terminal output: style guide, prototype, screenshots ([style guide](08-console/style-guide.md), [screens](08-console/screens/)) | Realistic |
| [09-polyglotte](09-polyglotte/report.md) | Several languages in one repository: facets, routing by file type, cross-language edges | Realistic under conditions |
| [10-tools](10-tools/report.md) | An interchangeable toolchain: own provider, proto, mise, behind `install` and `exec` | Realistic under conditions |
| [11-reprise](11-reprise/report.md) | What of the former repository (`codebase-old`) can be reused ([inventory](11-reprise/inventory.md)) | Realistic under conditions |
| [12-empreintes](12-empreintes/report.md) | Finding fingerprints stable across tools and code moves; baselines and waivers | Realistic under conditions |
| [13-verdicts](13-verdicts/report.md) | Signed verdicts that let CI skip a task an agent already proved: task key without tools, storage in git refs, trust policy | Realistic under conditions |
| [14-espace-partage](14-espace-partage/report.md) | A shared base between worktrees: target snapshot, shared target, sccache, Bun store, sparse checkout | Realistic under conditions |
| [15-anatomie-temps](15-anatomie-temps/report.md) | Where the time of agent work goes, and what is done twice | Hypothesis not confirmed; not measurable with these data |
| [16-reconstruction](16-reconstruction/report.md) | Rebuilding a warm workspace from a remote cache: archive, per-file CAS, sccache, per-unit task outputs | Realistic under conditions |
