# Catalogue des intentions et de leurs providers

Établi le 2026-12-10. Spike 00 (catalogue), pour le modèle « Codebase = orchestrateur » de `../BRIEF.md`.

## Lecture

**Marques de vérification** (une affirmation sans marque est à lire comme [NV]).
- **[V]** vérifié le 2026-12-10 dans une source primaire : licence lue dans le fichier `LICENSE`/`COPYING` du dépôt (`raw.githubusercontent.com/<dépôt>/HEAD/...`), ou page officielle citée en fin de fichier.
- **[R]** repris d'un document de `/home/user/codebase` (fichier cité, dates propres à ce fichier : 2026-12-05 pour `design/16` et `design/19`, 2026-12-07 pour `work/research/RES-000x`, 2026-11-22 pour `research/codebase-landscape.md`) et non revérifié ici.
- **[NV]** non vérifié : mémoire du rédacteur, à confirmer avant de bâtir dessus.

**Licences** : SPDX court. Les licences GPL, AGPL et LGPL sont **en gras** : la règle du dépôt `codebase` refuse ces dépendances, et `design/19` §4 (Q-C4) n'autorise qu'un processus séparé, jamais par défaut [R].

**Familles de résultat** (le modèle central de sortie) :
- **diag** : diagnostics (fichier, plage, règle, sévérité, message), avec ou sans `edits` ;
- **edits** : réécriture de fichiers (formateur) ou patch ;
- **test** : rapport de test (cas, statut, durée) ;
- **cov** : couverture ;
- **verdict** : passe/échoue avec motif, sans localisation fine ;
- **inv** : inventaire (SBOM, liste de dépendances, d'outils) ;
- **plan** : plan de version/publication (version suivante, changelog, tags) ;
- **prop** : proposition de mise à jour (PR, diff de manifeste) ;
- **scaf** : rendu ou diff de gabarit ;
- **art** : artefact produit (binaire, image, archive, attestation).

**Colonne « Varie »** : ce qu'un adaptateur doit déclarer parce que les providers divergent. La synthèse transversale est dans `report.md` §3.

Sources du dépôt `codebase` relues : `design/19-capabilities-and-engines.md`, `design/16-repository-infrastructure-map.md`, `work/research/RES-0001` (Trunk, qlty, MegaLinter, pre-commit, treefmt…), `RES-0002` (portabilité des règles, formats de sortie), `RES-0003` (Copier, cookiecutter, projen, Renovate presets…), `research/codebase-landscape.md` (§7 release et mises à jour), `research/junit-xml.md`, `research/github-reporting-limits.md`.

---

## A. Qualité du code source

| Intention | Providers principaux (licence) | Languages | Sortie machine native | Fix / check | Varie (à déclarer) | Résultat |
| --- | --- | --- | --- | --- | --- | --- |
| **format** | Prettier (MIT) [V]; Biome (MIT) [V]; oxfmt (famille Oxc, MIT) [V]; dprint (MIT) [V]; rustfmt (MIT/Apache) [NV]; ruff format (MIT) [V]; gofmt/gofumpt [NV]; treefmt (MIT, multiplexeur) [V] | JS/TS/CSS/JSON/MD (Prettier, Biome, oxfmt, dprint); Rust; Python; Go | surtout aucune : code retour + liste de fichiers ; Biome `--reporter` : json, junit, github, gitlab, checkstyle, rdjson, sarif [V, biomejs.dev/reference/cli, 2026-12-10] ; mode `--check`/`--diff` (unified diff) à convertir en edits [R design/19 §4] | check et fix (`--write`) | fichiers via argv ou stdin ; idempotence ; languages couverts ; config native (`.prettierrc`, `biome.json`, `rustfmt.toml`) ou rendue ; stabilité de version (oxfmt < 1.0 [R design/19 §12.1]) ; formatage inter-outils différent (swap = gros diff [R]) | edits (+ verdict) |
| **lint** | ESLint (MIT) [V]; Biome; oxlint (MIT) [V]; Ruff (MIT) [V]; clippy (MIT/Apache) [V MIT]; golangci-lint (**GPL-3.0**) [V]; Stylelint (MIT) [V]; RuboCop, Pylint, PMD, Checkstyle [NV] | JS/TS, Python, Rust, Go, CSS, Java… | oxlint `-f` : checkstyle, github, gitlab, json, junit, sarif, stylish, unix [V oxc.rs, 2026-12-10] ; Ruff : full, concise, grouped, json, junit, github, gitlab, pylint, azure [V docs.astral.sh, 2026-12-10] et sarif, rdjson, json-lines présents dans le code source `crates/ruff_linter/src/settings/types.rs` [V, 2026-12-10] ; golangci-lint : text, json, tab, html, checkstyle, code-climate, junit-xml, teamcity, sarif [V golangci-lint.run/docs/configuration/file, 2026-12-10] ; ESLint : stylish, json, json-with-metadata, html seulement (pas de SARIF/JUnit intégré) [V eslint.org, 2026-12-10] ; clippy : `--message-format=json` (cargo), SARIF via `clippy-sarif` [R RES-0002 §4] | check ; fix sûr/non sûr (`--fix`, Ruff `--unsafe-fixes`, Biome `--unsafe`, oxlint `--fix-suggestions`, `--fix-dangerously` [V]) | fichiers vs project (clippy = project entier via cargo) ; édits fournis ou non ; niveaux de fix (safe/unsafe) ; type-aware (oxlint `--type-aware` [V]) ; plugins (ESLint) ; incrémental « nouveaux problèmes seulement » (golangci-lint `new-from-rev`, `new-from-merge-base` [V]) ; ids de règles non portables [R RES-0002] | diag + edits |
| **typecheck** | tsc (Apache-2.0, [NV]) et TypeScript natif `typescript-go` [NV]; mypy (MIT) [V]; pyright (MIT) [V]; `cargo check`; `go vet` [NV]; ty (Astral, MIT) [V] ; oxlint `--type-check` [V] | TS, Python, Rust, Go | texte `file(l,c): error TSxxxx` ; mypy : JSON/regex [NV] ; pyright `--outputjson` [NV] ; cargo `--message-format=json` [R] | check seulement | project entier, pas de fichiers isolés ; incrémental (tsc `--incremental`, mypy daemon) ; dépend du lockfile et des fichiers de configuration (`tsconfig`) ; monorepo-aware (project references) | diag (sans edits) |
| **static-analysis (SAST)** | Semgrep CE (**LGPL-2.1**) [V]; CodeQL (licence restrictive, usage OSS) [NV]; SonarQube/Qlty [NV]; qlty CLI (BSL-1.1) [V] ; Bandit, gosec [NV] | multi | SARIF natif (Semgrep `--sarif`, CodeQL) [R RES-0002 §4, [NV] de mémoire pour Semgrep] | check | licences de règles (règles Pro payantes pour Semgrep [R/NV]) ; réseau (CodeQL, règles distantes) ; durée ; CWE | diag |
| **dead code / unused deps** | knip (ISC) [V]; cargo-machete (MIT) [V]; cargo-udeps (nightly, licence [NV]); vulture (MIT) [V]; deadcode, `ts-prune` [NV] | JS/TS ; Rust ; Python | JSON, texte | check ; knip `--fix` [NV] | faux positifs ; dépend de la résolution du gestionnaire de paquets ; monorepo (knip workspaces) | diag |
| **duplication** | jscpd (MIT) [V]; PMD CPD [NV]; Sonar [NV] | multi | JSON, XML, SARIF (jscpd reporters [NV]) | check | seuils ; languages | diag / verdict |
| **complexité / métriques** | scc (MIT) [V]; rust-code-analysis [NV]; lizard [NV]; règles de lint (complexité cyclomatique) | multi | JSON, CSV (scc [NV]) | check | métriques ≠ diagnostics (pas de localisation de défaut) | inv + verdict |
| **règles d'import / frontières** | dependency-cruiser (MIT) [V]; ESLint boundaries/import plugins [NV]; Nx `enforce-module-boundaries` (Nx, MIT) [V]; cargo-deny `bans` [V]; archunit-like [NV] | JS/TS ; Rust (cargo-deny) | JSON, texte, DOT [NV] | check | modèle de graphe = résolution des modules du language ; dépend de tsconfig | diag |
| **orthographe** | typos (MIT) [V]; codespell (**GPL-2.0 ou GPL-3.0**, `COPYING` GNU GENERAL [V], version non précisée) ; cspell (MIT) [V]; Vale (MIT, prose) [V] | multi | typos `--format json` [NV] ; cspell reporters [NV] | check ; typos `--write-changes` [NV] | dictionnaires ; faux positifs ; langue (français : cspell/Vale) | diag + edits |
| **test** | cargo-nextest (MIT/Apache) [V MIT]; vitest (MIT) [V]; jest (MIT) [V]; pytest (MIT) [V]; gotestsum (Apache) [V]; `go test -json` [NV] | par language | JUnit XML (de facto) [R research/junit-xml.md] ; TAP 14, CTRF [R RES-0002 §4] ; JSON natifs (Vitest, Jest, `go test -json`) [NV] ; nextest : JUnit [R/NV] | check (exécution) | parallélisme, retries, flaky ; identité d'un test (module/classe/nom) [R junit-xml §3] ; sélection `affected`/`--changed` (vitest `--changed`, nextest filtersets) [NV] ; isolation ; doctests séparés (nextest ne les exécute pas [R design/19 §12.3]) ; sharding | test |
| **couverture** | cargo-llvm-cov (MIT) [V]; tarpaulin (MIT) [V]; coverage.py (Apache) [V]; c8 / istanbul (nyc) [V c8 : ISC probable, licence non lue] ; go cover [NV] | par language | lcov, Cobertura XML [R RES-0002 : « non recherché en sources primaries »] | check (+ seuil) | format (lcov vs Cobertura vs JSON) ; motor (LLVM vs ptrace) ; fusion de rapports (monorepo, shards) ; branchement/ligne | cov |
| **mutation / fuzz / bench** | cargo-mutants, Stryker, mutmut, cargo-fuzz, criterion [NV] | multi | JSON/texte | check | hors MVP ; lent ; non déterministe | test / verdict |

## B. Fichiers de config, docs, shell, contenders

| Intention | Providers principaux (licence) | Languages | Sortie machine native | Fix / check | Varie | Résultat |
| --- | --- | --- | --- | --- | --- | --- |
| **markdown** | markdownlint (MIT) / markdownlint-cli2 (MIT) [V]; Prettier ; Vale (prose) [V]; remark [NV] | MD | markdownlint-cli2 : formatters JUnit, JSON, SARIF, etc. [NV] | check, fix particle | règles ≠ formateur ; contenu fr/en | diag |
| **yaml** | yamllint (**GPL-3.0**, `LICENSE` « GNU GENERAL » v3 [V]) ; yamlfmt (Apache) [V]; Prettier ; actionlint (pour Actions) | YAML | yamllint `-f parsable/github/colored` [NV] | yamlfmt format ; yamllint check | licence GPL ⇒ provider non par défaut ; formateur vs linter séparés | diag / edits |
| **toml / json** | taplo (MIT) [V]; Prettier / Biome (json) ; `jq`/`yq` (MIT) [V] | TOML, JSON | texte | check, fix (format) | schémas JSON (`$schema`) ⇒ validation distinctive | diag / edits |
| **shell** | ShellCheck (**GPL-3.0**) [V]; shfmt (`mvdan/sh`, BSD-3) [V]; bashate [NV] | sh/bash | ShellCheck : json, json1, checkstyle, gcc, diff, quiet [V github.com/koalaman/shellcheck README, 2026-12-10, « JSON, CheckStyle »] ; SARIF via `shellcheck-sarif` (sarif-rs) [R RES-0002] | ShellCheck check + diff (patch) ; shfmt `-w` | ShellCheck est GPL-3 : processus séparé seulement ; formateur séparé du linter | diag + edits |
| **Dockerfile / contenders (lint)** | hadolint (**GPL-3.0**) [V]; dockle (Apache [NV]); Trivy config (Apache) [V] ; container-structure-test [NV] | Dockerfile | hadolint : tty, json, checkstyle, codeclimate, gitlab_codeclimate, gnu, codacy, sonarqube, sarif, junit [V github.com/hadolint/hadolint README, 2026-12-10] | check | licence GPL ; build vs lint | diag |
| **GitHub Actions / CI (lint)** | actionlint (MIT) [V]; zizmor (sécurité, licence [NV]); yamllint | YAML Actions | actionlint : gabarit Go (`-format '{{json .}}'`) [V github.com/rhysd/actionlint docs/usage.md, 2026-12-10] | check | spécifique à la forge ; pas de SARIF natif vérifié | diag |
| **SQL** | sqlfluff (MIT) [V]; pg_format [NV] | SQL (dialects) | JSON, GitHub annotations [NV] | check, fix | dialecte à déclarer | diag + edits |
| **OpenAPI / API** | Spectral (Apache) [V]; buf (Apache) [V] (protobuf) ; oasdiff (Apache) [V] (breaking changes) | OpenAPI, protobuf | JSON, SARIF (Spectral [NV]) | check | diff de contrat = verdict de compatibilité | diag / verdict |
| **liens de docs** | lychee (MIT/Apache) [V MIT]; markdown-link-check [NV] | MD, HTML | JSON, texte | check | réseau (hors hook) [R design/16 F10 : liens externes hors `check`] | diag |
| **style d'éditeur** | EditorConfig checkers [NV] | tous | texte | check, fix | souvent un simple fichier de configuration lu par d'autres outils | diag |
| **docs (build)** | mdBook, MkDocs, Docusaurus, rustdoc, typedoc [NV] | — | codes retour, HTML | build | build ≠ lint ; artefact ; déploiement séparé (forge) | art / verdict |

## C. Sécurité, chaîne d'approvisionnement, conformité

| Intention | Providers principaux (licence) | Languages | Sortie machine native | Fix / check | Varie | Résultat |
| --- | --- | --- | --- | --- | --- | --- |
| **secrets** | gitleaks (MIT) [V] (déclaré « feature complete », l'auteur travaille sure Betterleaks [V README, 2026-12-10, non daté]); Betterleaks [NV, licence non lue] ; TruffleHog (**AGPL-3.0**) [V]; detect-secrets (Apache) [V]; GitHub push protection (côté forge) | tout fichier | gitleaks `--report-format` : json, csv, junit, sarif, template [V README, 2026-12-10] | check (pas de fix) ; baseline (`-b`) [V] | modes : `git` (historique), `dir`, `stdin` [V] ; `--staged` non confirmé dans le README [NV] ; baseline ; vérification en ligne des secrets (TruffleHog : réseau) ; faux positifs | diag |
| **audit de vulnérabilités** | osv-scanner (Apache) [V]; Trivy (Apache) [V]; Grype (Apache) [V]; cargo-deny `advisories` (MIT) [V]; pip-audit (Apache) [V]; `npm audit`, OWASP Dependency-Check (Apache) [V]; GitHub Dependabot alerts (forge) | multi, via lockfiles/SBOM | osv-scanner : table, markdown, vertical, html, json, sarif, spdx, cyclonedx [V google.github.io/osv-scanner/output, 2026-12-10] ; Trivy : table, json, sarif, github, template (JUnit, HTML, ASFF) [V trivy.dev, 2026-12-10] ; cargo-deny : human, json, sarif [V embarkstudios.github.io/cargo-deny, 2026-12-10] | check ; remédiation guidée (osv-scanner, expérimental [V]) | réseau obligatoire (base de vulnérabilités) ⇒ pas en hook rapide [R design/16 §1 règle 3] ; schéma OSV commun [R RES-0002] ; accepter/ignorer avec expiration ; sévérités CVSS | diag + inv |
| **licences (conformité des dépendances)** | cargo-deny `licenses` (MIT) [V]; Trivy licence [V]; ORT (Apache) [V]; ScanCode (Apache) [V]; LicenseFinder [NV]; `license-checker` JS [NV] | multi | cargo-deny : json, sarif [V] | check | liste autorisée/refusée ; expression SPDX ; ecosystème par ecosystème (aucun outil unique) | diag / verdict |
| **SBOM** | Syft (Apache) [V]; Trivy ; cdxgen (Apache) [V]; cyclonedx-rust-cargo (Apache) [V]; Microsoft sbom-tool (MIT) [V]; osv-scanner `--all-packages` [V] | multi | CycloneDX (1.4–1.7), SPDX 2.3/3.0 [V osv-scanner ; R RES-0002 §4] ; Syft JSON | génération (pas de « fix ») | format de sortie ; conversion entre formats avec perte (Syft `convert` expérimental) [R RES-0002 §4] ; génération depuis le modèle de dépôt ou depuis le build | inv |
| **provenance / signature** | cosign (Apache) [V]; slsa-github-generator [NV]; GitHub attestations [NV] | artefacts | JSON in-toto [NV] | génération/vérification | dépend de la forge et de l'identité OIDC ; réseau | art + verdict |
| **posture du dépôt** | OpenSSF Scorecard (Apache) [V]; Allstar [R RES-0003 §1.15] | — | JSON, SARIF (Scorecard [NV]) | check | appelle l'API de la forge | verdict + diag |
| **IaC (sécurité)** | Trivy config (Apache) [V]; Checkov (Apache) [V]; KICS (Apache) [V]; tfsec [NV]; conftest/OPA (Apache) [V] | Terraform/OpenTofu, K8s, Dockerfile, Helm | SARIF, JSON (Checkov, KICS, Trivy [V pour Trivy]) | check | politique en Rego (conftest) ; plan vs source | diag |
| **politique en code** | OPA/conftest (Apache) [V]; Kyverno [NV] | JSON/YAML | JSON | check | language de règles propre | verdict + diag |

## D. Git et conventions

| Intention | Providers principaux (licence) | Languages | Sortie machine native | Fix / check | Varie | Résultat |
| --- | --- | --- | --- | --- | --- | --- |
| **hooks git** | lefthook (MIT) [V]; pre-commit (MIT) [V]; prek (MIT, compatible pre-commit, Rust) [V]; husky (MIT) [V]; hk (MIT, jdx) [V]; ou hook maison | — | aucune (code retour, texte) | fixe + re-stage | stages (pre-commit, commit-msg, pre-push…) ; fichiers indexés ; parallélisme ; installation de `.git/hooks` ; coexistence [R design/17, DEC-0068] ; worktrees | verdict |
| **message de commit** | commitlint (MIT) [V]; commitizen (MIT) [V]; cocogitto (MIT) [V]; intégré à Codebase (DEC-0071 §2 [R]) | Conventional Commits | JSON (commitlint `--format` [NV]) | check | règles (portées, longueur) ; lit un fichier ou une plage | diag |
| **hygiène git** (taille de fichier, marqueurs de conflict, collisions de casse, BOM, bit exécutable) | `pre-commit-hooks` (MIT [NV]) ; règles de Codebase (F3 [R design/16]) | tous | aucune | check, certain fix | purement local, pas de provider tiers nécessaire | diag |
| **en-têtes de licence (SPDX)** | REUSE tool (Apache-2.0 pour le code; dépôt avec fichiers GPL/CC0/CC-BY-SA [V pyproject, 2026-12-10, interprétation à confirmer]) ; addlicense [NV] | tous | JSON, SPDX | check, fix (annotate) | conformité par fichier ; faible valeur (F13 [R design/16]) | diag + edits |
| **CODEOWNERS / branches protégées** | règles maison ; API forge | — | JSON de l'API forge | check | dépend de la forge (voir famille J) | verdict |

## E. Orchestration : tâches, cache, affected, CI

| Intention | Providers principaux (licence) | Languages | Sortie machine native | Fix / check | Varie | Résultat |
| --- | --- | --- | --- | --- | --- | --- |
| **workflow / tâches** | moon (MIT) [V]; Nx (MIT) [V]; Turborepo (MIT) [V]; just (CC0 probable [V « Creative Commons », variante non lue]) ; Task/go-task (MIT) [V]; Bazel (Apache) [V]; mise tasks (MIT) [V]; Dagger (Apache) [V] | multi | JSON particle (Nx, moon [R codebase-landscape §1]) | exécution | graphe `dependsOn`/`needs` ; entrées/sorties déclarées ; matrices ; conditions (`when`) ; exécution parallèle ; sandbox (seul Bazel) [R codebase-landscape §5] | verdict + sous-résultats |
| **affected / sélection** | Nx `affected`, Turborepo `--filter=...[ref]`, moon `--affected` [R codebase-landscape §4] ; Bazel (query) | multi | liste de projects (JSON) | — | base de comparison ; graphe de dépendances dérivé de manifests ; fichiers globaux qui invalident tout | liste de projects |
| **cache local** | Nx, Turborepo, moon, Bazel [R codebase-landscape §3] | — | — | — | clé de cache (entrées, env, version d'outil) ; faux positifs [R §3] ; sorties restaurables | art |
| **cache distant** | Bazel Remote Execution API (REAPI), Turborepo Remote Cache, Nx Cloud, moon (REAPI) [R codebase-landscape §2] | — | protocole | — | protocole ; authentication ; politique de lecture seule en PR [NV] | art |
| **CI (génération / exécution)** | GitHub Actions, GitLab CI, Forgejo Actions [NV pour Forgejo], Jenkins [NV] ; act (exécution locale) [NV] | — | fichiers YAML ; annotations GitHub ; SARIF vers Code Scanning [R github-reporting-limits.md] | — | format de workflow propre à chaque forge ; limites de l'API des checks [R github-reporting-limits.md] ; cache et sharding propres | verdict + rapports |
| **reporting CI** | reviewdog (MIT) [V] (consomme errorformat, rdjson, SARIF, checkstyle) ; annotations GitHub ; GitLab Code Quality | — | SARIF, rdjson [R RES-0002 §4] | — | limites d'annotations ; « seulement les nouvelles lignes » (hold-the-line : Trunk, qlty, golangci-lint) [R RES-0001, V golangci] | diag |

## F. Release, versions, publication

| Intention | Providers principaux (licence) | Languages / écosystèmes | Sortie machine native | Fix / check | Varie | Résultat |
| --- | --- | --- | --- | --- | --- | --- |
| **versionnement + changelog + release** | release-please (Apache) [V]; semantic-release (MIT) [V]; Changesets (MIT) [V]; release-plz (MIT) [V]; cargo-release (MIT) [V]; knope (MIT) [V]; Nx release [R codebase-landscape §7] | npm, Rust, Python, Java, Go (release-please : types node, python, rust, java, plugin maven-workspace [V github.com/googleapis/release-please docs/manifest-releaser.md, 2026-12-10]) | release-please : PR de release + `CHANGELOG.md` + fichier manifeste `.release-please-manifest.json` + tags + GitHub Releases [V même page] ; autres : JSON/texte [NV] | `plan` (dry-run) ou exécution | **modèle** : PR de release (release-please, release-plz) vs publication directe (semantic-release) vs fichiers d'intention écrits par les contributes (Changesets) [R codebase-landscape §7] ; monorepo (manifest mode) ; la publication n'est pas toujours includes (release-please ne publie pas [V]) ; dépend de la forge | plan |
| **changelog seul** | git-cliff (MIT) [V]; conventional-changelog, release-please | multi | Markdown (gabarit) | génération | gabarit ; groupes de commits | plan / art |
| **publication de paquets** | `cargo publish`, `npm publish` (avec provenance), `twine`/uv [NV] | par écosystème | codes retour | action à effets externes | secrets ; irréversible ; ne jamais sans approbation (cf. F5 « never the publish step » [R design/16]) | verdict |
| **binaires multiplateformes** | cargo-dist (MIT) [V]; GoReleaser (MIT) [V]; cargo-binstall [NV] | Rust, Go | manifeste JSON [NV] | build/publish | génère aussi la CI ; cibles ; installeurs | art |
| **images de conteneur** | Docker Buildx / BuildKit [NV], Dagger (Apache) [V], Earthly [NV] | — | digest, SBOM, attestations | build | cache de build ; multi-arch ; registre | art |
| **signature d'artefacts** | cosign (Apache) [V] ; voir C | — | — | — | OIDC | art |

## G. Dépendances

| Intention | Providers principaux (licence) | Écosystèmes | Sortie machine native | Fix / check | Varie | Résultat |
| --- | --- | --- | --- | --- | --- | --- |
| **mises à jour de dépendances** | Renovate (**AGPL-3.0-only** : `package.json` `license` [V 2026-12-10]; auto-hébergeable ou app) ; Dependabot (dependabot-core MIT [V] ; service GitHub) | très large : Dependabot (version updates) liste entre autres Bun, Cargo, Composer, Deno, Dev containers, Docker, Docker Compose, Gradle, Maven, Go modules, GitHub Actions, Helm, npm, NuGet, OpenTofu, pip, pnpm, Poetry, Nix [V docs.github.com page tronquée à 100 000 caractères, 2026-12-10, liste incomplète] | PR avec diff de manifeste/lockfile ; pas de sortie normalisée ; config `renovate.json` / `.github/dependabot.yml` | exécution = ouvre des PR (action externe) | **plates-formes** : Renovate GitHub, GitLab, Gitea, Forgejo, Bitbucket, Azure DevOps ; expérimentales CodeCommit, Gerrit, Local, SCM-Manager [V docs.renovatebot.com/modules/platform, version 45.25.3, 2026-12-10] ; Dependabot = GitHub seulement [NV] ; groupement, planification, automerge ; Renovate : presets partageables [R RES-0003 §1.9] | prop |
| **fraîcheur / outdated** | `cargo outdated`, `npm outdated`, `uv pip list --outdated`, `mise outdated` [NV] ; `tool outdated` Codebase [R design/16] | par écosystème | JSON (npm, cargo [NV]) | check | n'écrit rien | inv |
| **cohérence des lockfiles** | `cargo --locked`, `npm ci`, `bun install --frozen-lockfile`, `uv lock --check` [NV] | par écosystème | code retour | check | « le lockfile est-il à jour ? » = verdict | verdict |
| **graphe de dépendances / inventaire** | `cargo metadata`, `npm ls --json`, `go list -m -json`, osv-scanner, Syft [V pour osv/Syft] | par écosystème | JSON | — | base du modèle de dépôt et de `affected` | inv |
| **vérification des dépendances (vet)** | cargo-vet (MIT) [V] ; cargo-deny `bans`/`sources` [V] | Rust | texte | check | politique d'audit ; confiance | verdict |

## H. Outillage et environment de développement

| Intention | Providers principaux (licence) | Outils gérés | Sortie machine native | Fix / check | Varie | Résultat |
| --- | --- | --- | --- | --- | --- | --- |
| **installation et figeage des outils** | proto (MIT) [V] : `.prototools`, `proto pin`, plugins WASM, backends asdf/npm/cargo, `.protolock` sous option `unstable-lockfile` (nom du fichier : `.protolock`) [V moonrepo.dev/docs/proto/config, 2026-12-10] ; mise (MIT) [V] : `mise.toml`, `mise.lock` (versions résolues + sommes de contrôle), backends `github:`, `cargo:` [V mise.jdx.dev, 2026-12-10], aqua/ubi/npm [NV] ; asdf (MIT) [V] (`.tool-versions`) ; Nix/devenv (Apache pour devenv [V]) ; Volta, rustup/`rust-toolchain.toml`, nvm [NV] | languages et CLI | JSON (`mise ls --json` [NV]) | install, pin, upgrade | **lockfile** (mise oui; proto expérimental ; asdf non [NV]) ; sommes de contrôle ; backends ; installation sans réseau ; shims vs PATH ; Windows ; confiance des plugins (`proto trust` [V]) | inv + verdict |
| **environment de dev reproducible** | devcontainers CLI (MIT) [V]; Nix flakes / devenv [R RES-0003 §1.12] ; direnv (MIT) [V]; Docker Compose [NV] | — | JSON (`devcontainer.json` + features) | build/up | niveau d'isolation ; poids ; Windows ; Codespaces/DevPod [NV] | art |
| **variables et secrets d'environment** | sops (MPL-2.0) [V]; age [NV] ; dotenvx, Vault [NV] ; `.env.example` (règle) | — | — | check de cohérence | **secrets** : jamais traités par Codebase sans règle explicite (hors périmètre MVP) | verdict |
| **diagnostic de la machine** | `mise doctor`, `proto` [NV] ; `codebase doctor` [R design/16] | — | texte | check | réseau ; locaux | verdict |

## I. Scaffolding, gabarits et standards

| Intention | Providers principaux (licence) | Languages | Sortie machine native | Fix / check | Varie | Résultat |
| --- | --- | --- | --- | --- | --- | --- |
| **création depuis un gabarit** | Copier (MIT) [V]; cookiecutter (BSD-3) [V]; Yeoman [NV]; Nx generators, moon templates [R RES-0003 §1.4-1.5] ; create-* (C3 [R]) ; projen (Apache) [V] ; Backstage templates [R] | agnostique (Copier, cookiecutter, projen : code) | fichier de réponses (`.copier-answers.yml`, `.cruft.json`) [R RES-0003] | rendu | questions interactives ou fichier de réponses ; tâches post-rendu (exécution de code) ; sécurité : un gabarit exécute du code | scaf |
| **mise à jour depuis le gabarit** | `copier update` (fusion à trois voies) [R RES-0003 §1.1] ; `cruft update` / `cruft check` [R RES-0003 §1.2] ; projen (re-synthèse, fichiers en lecture seule) [R §1.3] ; Renovate presets (config vivante) [R §1.9] | idem | diff/patch, codes retour | `check` (dérive) et `update` | modèle de propriété : fusion (Copier/cruft) vs régénération (projen) vs préréglage (Renovate) [R RES-0003 §2] ; conflicts | scaf (diff) |
| **fraîcheur des fichiers générés** | tâche + `git diff --exit-code` ; `xtask shop --check` [R design/16 F7] | tout | code retour | check | déclaration « cette commande produit ces chemins » | verdict |
| **conformité de dépôt (standards d'organisation)** | repolinter (TODO Group) [R RES-0003 §1.14] ; OpenSSF Scorecard/Allstar [R §1.15] ; règles maison de Codebase | — | JSON | check | politique par type de dépôt | verdict + diag |

## J. Forge (GitHub, GitLab, Forgejo)

| Intention | Providers principaux (licence) | Plates-formes | Sortie machine native | Fix / check | Varie | Résultat |
| --- | --- | --- | --- | --- | --- | --- |
| **politique de forge** (branches protégées, rulesets, checks requis, secret scanning activé) | API GitHub (rulesets, REST/GraphQL) [NV] ; API GitLab ; API Forgejo/Gitea (compatible partiellement avec GitHub [NV]) ; Terraform providers [NV] ; Allstar [R] | GitHub, GitLab, Forgejo | JSON | lecture (check) ; écriture (apply) = effect externe | **le plus hétérogène** : modèles de droits différents ; écrire exige un jeton ; GitHub `GITHUB_TOKEN` limites [R github-reporting-limits.md] | verdict |
| **reporting dans la forge** (annotations, checks, SARIF, commentaries de PR) | GitHub Checks API et Code Scanning (SARIF) [R github-reporting-limits.md] ; GitLab Code Quality / SAST report [NV] ; reviewdog [V] | GitHub, GitLab, Forgejo (limité [NV]) | SARIF, rdjson | — | limites de taille et de nombre d'annotations [R github-reporting-limits.md] ; GitHub `GITHUB_TOKEN` en PR de fork | diag |
| **gestion des PR / releases** | `gh` (MIT [NV]) ; `glab` ; `fj`/`tea` [NV] | forge-spécifique | JSON | action externe | jamais sans approbation | — |

## K. Infrastructure as Code (si le dépôt en contient)

| Intention | Providers principaux (licence) | Sortie machine native | Fix / check | Varie | Résultat |
| --- | --- | --- | --- | --- | --- |
| **format / validate IaC** | `terraform fmt/validate` (**BUSL-1.1**, Terraform [V]) ; OpenTofu (MPL-2.0) [V] ; TFLint (MPL-2.0) [V] ; ansible-lint (**GPL-3.0** probable : `COPYING` « GNU GENERAL » [V], version non lue) ; kubeconform, helm lint [NV] | JSON, SARIF (TFLint : json, sarif, checkstyle, junit [NV]) | check, fmt | licences (Terraform BUSL, hors règle « permissive ») ; réseau (providers, modules) ; état distant | diag |
| **plan IaC** | terraform/tofu `plan`, Infracost [NV] | JSON du plan | action sans effect (plan) | **apply = hors périmètre** (effect externe) | plan |

---

## Intentions « méta » spécifiques à l'orchestration

| Intention | Remarques |
| --- | --- |
| **status / doctor / explain** | n'appellent pas de provider externe ; lisent le modèle et le lockfile [R design/19 §3] |
| **catalogue des capacités requises par type de project** | `capability-missing` [R design/19 §3] ; c'est la couche « contrat » |
| **fix (appliquer les edits normalisés)** | dépend de la présence d'`edits` dans le résultat ; sinon relance en mode fix natif |
| **engine switch** (changer de formateur) | produit un commit de reformatage et une entrée `.git-blame-ignore-revs` [R design/19 §8] |

## Sources web consultées (2026-12-10)

- https://biomejs.dev/reference/cli/ (reporters, `--staged`, `--changed`, `--write`/`--unsafe`)
- https://oxc.rs/docs/guide/usage/linter/cli.html (formats `-f`, fix, type-aware)
- https://docs.astral.sh/ruff/settings/ (page tronquée par l'outil à 100 000 caractères sure 180 221) et https://raw.githubusercontent.com/astral-sh/ruff/HEAD/crates/ruff_linter/src/settings/types.rs (valeurs `junit`, `rdjson`, `sarif` de l'énumération)
- https://golangci-lint.run/docs/configuration/file/ (formats, `new-from-rev`, section `formatters` ; la page affiche « Last updated on 2026-12-09 »)
- https://eslint.org/docs/latest/use/formatters/ (formats intégrés)
- https://google.github.io/osv-scanner/output/ ; https://trivy.dev/latest/docs/configuration/reporting/ ; https://embarkstudios.github.io/cargo-deny/cli/common.html
- https://raw.githubusercontent.com/gitleaks/gitleaks/HEAD/README.md (formats, modes, baseline, statut « feature complete »)
- https://raw.githubusercontent.com/hadolint/hadolint/HEAD/README.md ; https://raw.githubusercontent.com/koalaman/shellcheck/HEAD/README.md ; https://raw.githubusercontent.com/rhysd/actionlint/HEAD/docs/usage.md
- https://raw.githubusercontent.com/googleapis/release-please/HEAD/docs/manifest-releaser.md
- https://docs.github.com/en/code-security/dependabot/ecosystems-supported-by-dependabot/supported-ecosystems-and-repositories (tronquée à 100 000 caractères sure 160 039)
- https://docs.renovatebot.com/modules/platform/ (plates-formes)
- https://mise.jdx.dev/dev-tools/ ; https://moonrepo.dev/docs/proto/config
- Licences : fichiers `LICENSE`/`COPYING` de `raw.githubusercontent.com/<dépôt>/HEAD/`, lus le 2026-12-10 (la licence de Renovate : champ `license` de `package.json`).
