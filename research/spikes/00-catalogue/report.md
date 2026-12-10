# Spike 00 : catalogue des intentions et des providers

Date : 2026-12-10. Livrable principal : `catalogue.md` (même dossier). Marques : [V] vérifié aujourd'hui en source primaire, [R] repris d'un fichier de `/home/user/codebase`, [NV] non vérifié.

## 1. Question posée

Quelles intentions (actions) un orchestrateur de dépôt peut-il couvrir, quels providers existent pour chacune, avec quelles licences et quels formats de sortie machine, et quelles différences entre providers un adaptateur doit-il déclarer pour que le modèle central reste simple ? Quel ordre pour un MVP ?

## 2. Ce qui a été fait

- Relecture de `design/19-capabilities-and-engines.md`, `design/16-repository-infrastructure-map.md`, `work/research/RES-0001` à `RES-0003`, `research/codebase-landscape.md` (§7), `research/junit-xml.md` et `research/github-reporting-limits.md` (titres et passages utiles seulement ; `RES-0004` non lu, sans rapport avec la question).
- Licences : lecture du fichier `LICENSE`/`COPYING` de 110 dépôts par `curl` sure `raw.githubusercontent.com/<dépôt>/HEAD/` (script dans le scratchpad de session, non conservé). L'API GitHub (`gh api`) est refusée à cette session ; le champ SPDX officiel n'a donc pas été lu. Le premier mot-clé du texte a été relevé : une double licence (MIT/Apache) apparaît seulement comme « MIT ». Un `LICENSE` introuvable (renovate, cargo-udeps, rustsec, cargo-binstall) a été complété ou laissé en [NV].
- Documentation officielle lue par WebFetch (un petit modèle résume la page, ce qui peut tronquer ou omettre) : Biome, oxlint, Ruff, golangci-lint, ESLint, osv-scanner, Trivy, gitleaks, cargo-deny, release-please, Dependabot, Renovate, mise, proto ; READMEs de hadolint, ShellCheck, actionlint. Deux pages ont été tronquées par l'outil (Ruff 100 000 sure 180 221 caractères ; Dependabot 100 000 sure 160 039).
- Aucun outil installé ou exécuté : aucune measure. Aucun chiffre de performance n'est avancé.

## 3. Matrice de capacités

### 3.1 Capacités récurrentes que le modèle central doit prévoir

Ce sont des champs de déclaration d'adaptateur, pas des fonctionnalités de Codebase. « Fréquence » = nombre de familles de l'annexe `catalogue.md` concernées.

| Capacité | Sens | Où elle diffère | Intentions concernées |
| --- | --- | --- | --- |
| `modes` : `check`, `fix`, `plan`, `apply` | ce que l'outil sait faire | un formateur a `--check`/`--write` ; un audit n'a pas de fix ; `apply` (publier, écrire dans la forge) est à effect externe | presque toutes |
| `fix.safety` : `safe` / `unsafe` / `suggestions` | niveaux de correction | Ruff `--unsafe-fixes`, Biome `--unsafe`, oxlint `--fix-suggestions` et `--fix-dangerously` [V] ; ESLint : fix standard [NV] | lint, spelling, format |
| `edits` : l'outil donne les éditions exactes | permet `codebase fix` et l'éditeur | formateur : seulement le fichier réécrit ou un diff ; ShellCheck `diff` [V] ; Biome `rdjson`/SARIF avec suggestions [NV pour le contenu des suggestions] | diagnostics |
| `scope` : fichiers, project, dépôt | ce qu'on passe à l'outil | clippy, tsc, mypy, cargo-deny : project entier ; Prettier, Ruff, ShellCheck : fichiers | lint, typecheck, deps |
| `staged-only` : sûr sure des fichiers indexés | usage en hook | Biome `--staged` [V] ; gitleaks `--staged` non confirmé dans le README [V] ; les outils project-entier ne s'y prêtent pas | hooks |
| `changed-only` / « nouveaux problèmes » | ne rapporter que le delta | golangci-lint `new`, `new-from-rev`, `new-from-merge-base` [V] ; Biome `--changed` (CI) [V] ; Trunk/qlty « hold the line » [R RES-0001] | lint, SAST, coverage |
| `cache-safe` : résultat déterministe pour (entrées, version, config) | clé de cache, DEC-0060 [R] | audit de vulnérabilités : dépend du temps (base distante) ⇒ clé à durée limitée ; format/lint : pur | toutes ; `network` détermine |
| `network` : `none` / `read` / `write` | hook ou CI ; sandbox | aucune pour format/lint ; lecture : audit, liens, TruffleHog en vérification ; écriture : release, forge, Renovate | audit, secrets, release, forge |
| `output.native` : `sarif`, `junit`, `json`, `checkstyle`, `rdjson`, `lcov`, `cyclonedx`, `spdx`, `none` | sert de pivot | voir 3.2 | diagnostics, tests, cov, SBOM |
| `output.sarif` natif vs via convertisseur | coût de l'adaptateur | ESLint, ShellCheck, clippy : pas de SARIF natif [V pour ESLint ; R pour clippy ; ShellCheck : json/checkstyle/gcc/diff seulement] | diagnostics |
| `incremental` : cache/daemon de l'outil | gain réel | tsc `--incremental`, mypy daemon, cargo [NV] | typecheck, test |
| `config.generated` : Codebase rend la config de l'outil | « pas de fichier d'outil dans le dépôt » [R design/19 §5] | Biome/Ruff/oxlint : fichier TOML/JSON ; rustfmt : flags ; ESLint : flat config JS ; certaines configs doivent être à la racine | format, lint, typecheck |
| `config.native_only` : l'outil impose son fichier | échappatoire | plugins ESLint, règles Semgrep, Rego | lint, SAST, policy |
| `monorepo.aware` | l'outil connaît les sous-projects | knip workspaces, release-please manifest mode, nextest, Nx/Turborepo/moon ; sinon Codebase boucle sure les projects | deps, release, test |
| `tool.install` : `binary`, `npm`, `pip`, `cargo`, `go` | comment l'épingler | proto/mise : backends et `lockfile` [V] ; ShellCheck/hadolint : binaires ; Prettier/ESLint : npm | tous |
| `license.class` : `permissive`, `weak-copyleft`, `copyleft`, `source-available` | règle du dépôt et du client | **GPL-3.0** : ShellCheck, hadolint, golangci-lint, yamllint, ansible-lint (probable) [V] ; **LGPL-2.1** : Semgrep CE [V] ; **AGPL** : TruffleHog, Renovate, MegaLinter [V] ; **BUSL** : Terraform, qlty [V] | tous |
| `platform` : forge visée | GitHub seul ou multiforge | Renovate : GitHub, GitLab, Gitea, Forgejo, Bitbucket, Azure DevOps (+ expérimentales) [V] ; Dependabot : GitHub (reste [NV]) ; SARIF vers GitHub Code Scanning [R] | CI, release, deps, forge |
| `result.family` | diag, edits, test, cov, verdict, inv, plan, prop, scaf, art | un même outil peut produire plusieurs familles (Trivy : vuln, secret, licence, misconfig [V]) | toutes |
| `scan.targets` : fichiers, historique git, image, SBOM, lockfile | quoi scanner | gitleaks : `git`, `dir`, `stdin` [V] ; osv-scanner : lockfile, SBOM [V] ; Trivy : images, fichiers [V pour les scanners] | secrets, audit |
| `baseline` / `suppress` | gérer l'existent | gitleaks `--baseline-path` [V] ; commentaries de suppression propres à chaque outil, non portables [R RES-0002 §2] | secrets, lint, SAST |
| `side_effect` : aucun, local, externe | garde-fou d'approbation | publication, PR, écriture forge : externe ⇒ jamais sans approbation nommée | release, deps, forge |

### 3.2 Matrice représentative (adaptateur × capacité)

« oui / non / particle » ; [V] sauf mention.

| Adaptateur | check | fix | sortie SARIF native | sortie JUnit native | délta (nouveaux seulement) | staged-only | licence |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Biome | oui | oui (`--write`, `--unsafe`) | oui | oui | particle (`--changed`) | oui (`--staged`) | MIT |
| oxlint | oui | oui (3 niveaux) | oui | oui | non [NV] | non [NV] (fichiers en argument) | MIT |
| Ruff | oui | oui (safe/unsafe) | oui (code source) | oui | non [NV] | non [NV] (fichiers en argument) | MIT |
| ESLint | oui | oui [NV] | non (formateurs intégrés : stylish, json, json-with-metadata, html) | non | non [NV] | non [NV] | MIT |
| golangci-lint | oui | oui | oui | oui (`junit-xml`) | oui | non [NV] | **GPL-3.0** |
| ShellCheck | oui | particle (sortie `diff`) | non (json/checkstyle/gcc/diff) | non | non | oui par fichiers [NV] | **GPL-3.0** |
| hadolint | oui | non | oui | oui | non | oui par fichiers [NV] | **GPL-3.0** |
| gitleaks | oui | non | oui | oui | oui (baseline) | particle [NV] | MIT |
| osv-scanner | oui | particle (guided remediation expérimentale) | oui | non [NV] | non [NV] | non | Apache-2.0 |
| cargo-deny | oui | non | oui | non [NV] | non | non (project) | MIT |
| release-please | `plan` particle (PR) | n/a | n/a | n/a | n/a | n/a | Apache-2.0 |

## 4. Ce qui se normalise bien, ce qui perd de l'information

**Se normalise bien**
- **Diagnostics** de lint/SAST/secrets/IaC : SARIF 2.1.0 est émis nativement par Biome, oxlint, Ruff, golangci-lint, gitleaks, osv-scanner, Trivy, cargo-deny et hadolint [V pour chacun, sources dans `catalogue.md`]. Les rares absents (ESLint, ShellCheck, clippy) se couvrent par un convertisseur (`sarif-rs`) ou par un parseur de JSON [R RES-0002 §4].
- **Rapports de test** : JUnit XML, avec les réserves d'identité de test déjà relevées dans `research/junit-xml.md` [R].
- **Inventaire** : CycloneDX et SPDX (osv-scanner : SPDX 2.3, CycloneDX 1.4 à 1.7 [V]).
- **Verdicts binaires** (lockfile à jour, fichier généré propre, hook passé) : un code retour suffit.

**Perd de l'information**
- **Règles** : les identifiants et options de règles ne sont pas portables entre familles d'outils [R RES-0002 §6]. Normaliser la sévérité et le `ruleId` natif oui, l'équivalence de règles non.
- **Fix** : le niveau de sûreté (safe/unsafe) n'a pas de définition commune ; les edits exacts ne sont pas systématiques.
- **Mises à jour de dépendances et releases** : le résultat est une PR (Renovate, Dependabot, release-please), pas une donnée. On normalise ce que Codebase observe (diff de manifeste, version suivante, notes) mais pas ce que fait le bot.
- **Couverture** : formats lcov, Cobertura et JSON, non étudiés en sources primaries dans `RES-0002` [R] ; non vérifié ici.
- **Politique de forge** : les modèles de droits GitHub, GitLab, Forgejo diffèrent ; une intention « branche protégée » est un verdict par forge, pas un schéma unique.
- **Conversion entre SBOM** : avec perte hors format natif de l'émetteur [R RES-0002 §4, page Syft du 2026-11-20].

## 5. Surprises et pièges

1. **Licences copyleft sure des outils centraux** : ShellCheck, hadolint et golangci-lint sont **GPL-3.0** [V] ; `design/19` §4 les disait GPL « as far as I know » : c'est confirmé. Plus : yamllint (**GPL-3.0**), ansible-lint (**GPL**, version non lue), codespell (**GPL**, version non lue), Semgrep CE (**LGPL-2.1**), TruffleHog, Renovate et MegaLinter (**AGPL**), Terraform et qlty (BUSL) [V]. Contrainte du dépôt : aucun de ces outils ne peut être un défaut permissif ; l'adaptateur doit déclarer `license.class` et le processus séparé s'impose (Q-C4 [R]).
2. **Renovate est AGPL-3.0-only** [V `package.json`] : coexistence et configuration oui, intégration dans Codebase non. Cohérent avec F12 « do not build » [R design/16].
3. **gitleaks est « feature complete »** et son auteur announce se concentrer sure Betterleaks [V README, sans date] : l'adaptateur `secrets` doit rester interchangeable, comme le prévoit DEC-0069 [R]. Licence de Betterleaks non lue.
4. **Page de documentation incomplète ou en retard** : la page de réglages de Ruff ne mentionne pas `sarif` dans `output-format`, alors que l'énumération du code source (`crates/ruff_linter/src/settings/types.rs`) contient `Junit`, `Rdjson`, `Sarif` [V]. Moralité : pour un adaptateur, la source de vérité est `--help` de la version épinglée et le code, pas la page.
5. **Incohérence entre dépôts de notes** : `RES-0002` note qu'ESLint n'a pas de SARIF intégré ; c'est confirmé [V]. Pas de contradiction trouvée sure les autres formats.
6. **Lockfile de proto** : il s'appelle `.protolock` et reste derrière l'option `unstable-lockfile = true` [V moonrepo.dev, 2026-12-10] ; mise a un `mise.lock` avec sommes de contrôle [V]. Pour « figer les outils », mise est plus avancé sure ce point précis ; proto est cohérent avec moon.
7. **gitleaks `--staged`** : le README lu ne documente pas ce mode (seulement `git`, `dir`, `stdin` et l'intégration pre-commit) [V]. À vérifier avant de promettre « secrets sure fichiers indexés ».
8. **Date suspecte** : la page golangci-lint affiche « Last updated on 2026-12-09 », veille de la date de ce spike ; plausible, non investigué.
9. **Outils réseau** : audit, TruffleHog (vérification), liens, CodeQL : un `network` mal déclaré casse les hooks et le cache. À déclarer, pas à deviner.
10. **Terraform est BUSL-1.1** [V] ; OpenTofu est MPL-2.0 [V] : le provider IaC par défaut est une décision de licence, pas seulement technique.
11. **Les extraits de documentation passent par un modèle résumeur** : toute valeur citée vient de ce résumé, ou du texte brut pour les `curl` ; recoupée là où une deuxième source existait (Ruff). Les autres formats sont à reconfirmer par `--help` lors de la mission de l'adaptateur.

## 6. Effort estimé pour un adaptateur de ce type

Estimations, non mesurées (un développeur, avec agents) :

| Type d'adaptateur | Example | Effort |
| --- | --- | --- |
| Diagnostics par SARIF natif | Biome, oxlint, Ruff, gitleaks, osv-scanner, cargo-deny | S : un parseur SARIF commun, quelques lignes de déclaration et des fixtures par outil |
| Diagnostics par JSON propre | ESLint, ShellCheck, clippy | S à M : parseur `json-path` ou convertisseur ; fixtures |
| Formateur | Prettier, rustfmt | S, M si on veut des edits (diff unifié) |
| Rapport de test | nextest, vitest | M : identité des tests, flaky, `affected` |
| Couverture | cargo-llvm-cov, c8 | M : fusion de rapports, format non étudié |
| Audit/SBOM | osv-scanner, Trivy, Syft | M : réseau, cache à durée limitée, formats SBOM |
| Release (plan) | release-please, git-cliff | M à L : modèle de PR de release différent par outil, monorepo |
| Mises à jour de dépendances | Renovate, Dependabot | S pour « vérifier la présence et la config », L pour tout le reste ; ne pas construire un bot [R design/16 F12] |
| Forge | policy, checks | M par forge ; jeton ; effect externe |
| Tâches et cache (délégation) | moon, Nx, Turborepo | L : modèles de graphe et de cache différents (voir spike 02) |
| Gabarits | Copier, cookiecutter | M : questions, mise à jour, tâches post-rendu (voir spike 03) |

## 7. Verdict

**Réaliste sous conditions** : la plupart des intentions de qualité et de sécurité convergent vers SARIF/JUnit/CycloneDX/SPDX, donc un modèle de résultat central est tenable, à condition que l'adaptateur déclare ses capacités (surtout `fix.safety`, `scope`, `network`, `license.class`, `platform`) et que les intentions à effect externe (release, forge, mises à jour) restent des plans ou vérifications, jamais une normalisation de ce que fait le bot.

## Annexe : ordre de priorité proposé pour un MVP

Critères : valeur quotidienne (touche chaque commit ou chaque PR), facilité d'adaptation (sortie native normalisée, licence permissive, pas de réseau), cohérence avec les choix déjà acceptés [R design/19 §12.4, design/16 §3].

| Rang | Intention | Pourquoi | Providers de départ (licence permissive) |
| --- | --- | --- | --- |
| 1 | **format** | valeur maximale, risque minimal, sortie = fichiers réécrits ; prouve le modèle `check`/`fix` et le swap | Prettier, Biome, oxfmt, rustfmt |
| 2 | **lint** | prouve le modèle de diagnostics (SARIF) et les niveaux de fix | Biome, oxlint, Ruff, clippy ; ESLint en test de convertisseur |
| 3 | **test** | prouve la famille « rapport de test » (JUnit) et la sélection par `affected` | nextest, vitest, pytest |
| 4 | **secrets** | forte valeur, SARIF natif ; prouve `staged` et `baseline` ; adaptateur interchangeable (gitleaks puis Betterleaks) | gitleaks (MIT) |
| 5 | **hooks git et commit-msg** | consomme 1 à 4 ; hygiène git sans provider tiers | lefthook / prek en coexistence ; hooks Codebase |
| 6 | **typecheck** | simple (project entier, code retour + diagnostics) ; peu de variation | tsc, mypy, pyright, `cargo check` |
| 7 | **audit de vulnérabilités et licences** | valeur élevée ; premier cas `network` et cache à durée limitée ; SARIF natif | osv-scanner, cargo-deny, Trivy |
| 8 | **installation et figeage des outils** | base technique des rangs 1 à 7 ; lockfile et sommes de contrôle | binaires directs ou mise/proto |
| 9 | **workflow/tâches, cache, affected** (délégation ou motor) | transversal ; spike 02 tranche | moon, Nx, Turborepo |
| 10 | **orthographe, markdown, yaml, shell, Dockerfile, Actions** | petits adaptateurs, mais licences à filtrer (GPL : ShellCheck, hadolint, yamllint) | typos, markdownlint-cli2, actionlint, yamlfmt |
| 11 | **gabarits et mise à jour** | déjà un cœur de Codebase [R] ; spike 03 | Copier |
| 12 | **SBOM et provenance** | utile en livraison ; formats standard | Syft, cdxgen, cosign |
| 13 | **release (certifier, puis plan)** | valeur moyenne, forte variance entre outils ; après CI | release-please, git-cliff, release-plz |
| 14 | **forge (lecture d'abord), mises à jour de dépendances (présence de config seulement)** | hétérogène, effets externes | API des forges ; Renovate/Dependabot hors périmètre |
| Hors MVP | mutation, fuzz, benchmark, IaC, docs build, plan IaC, secrets d'environment | niche ou risque (effets externes, licences) | — |
