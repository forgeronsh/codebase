# Spike 06 : `release` (plan, préparation, tag, forge)

> Rapport rendu en texte par l'agent du spike (l'écriture du fichier lui a été refusée) et versé ici par l'orchestrateur, sans modification de fond.

Date : 2026-12-10. Machine : Linux 6.18, 4 cœurs, 15 GiB. Node 22.23.5 (Node 26.15.0 pour semantic-release), Bun 1.4.4, rustc/cargo 1.97.0. Tout est mesuré ici, sauf mention « non vérifié ». Lu avant : DEC-0088 et RES-0004 (taille de release-please, non refaite).

## 1. Question posée
Peut-on placer derrière l'intention `release` des outils existants, avec :
- un plan machine (JSON) produit sans rien écrire et sans forge ;
- une séparation planifier / préparer / taguer / publier, indépendante de la forge (GitHub, puis Factory) ;
- un modèle neutre de plan, et un calcul maison pour en mesurer le coût ?

## 2. Ce qui a été fait
**Fixture** (`fixture/repo`, 17 commits, dates et auteur fixes) : `@ex/a` 1.0.0, `@ex/b` 1.0.0 (dépend de `a` en `^1.0.0`), crate `ex-c` 0.3.0. Tags `v1.0.0`, `@ex/a@1.0.0`, `@ex/b@1.0.0`, `ex-c-v0.3.0`. Après le tag, 16 commits :
- `feat(a)!` avec pied BREAKING CHANGE, `feat(c)!` sans pied ;
- `fix:` sans portée qui touche `a` et `b` ;
- un squash `feat: add shared helpers (#12)` qui touche `a` et `c` ;
- un commit non conventionnel (`Update stuff`, touche `b`) ;
- `fix(deps)` qui ne touche que la racine ;
- `chore`, `docs`, `ci`, `test`, `refactor`, `perf`.

Attendu à la main : `a` 2.0.0 ; `b` 1.0.1 avec sa plage `^1.0.0` qui devient `^2.0.0` ; `c` 1.0.0 en semver strict, 0.4.0 si un breaking à 0.x vaut minor.

**Versions des outils** : release-please 17.12.0, @changesets/cli 3.1.0, semantic-release 26.0.2 (commit-analyzer 14.0.0-beta.4, release-notes-generator 15.0.0-beta.3, tels que résolus par npm), multi-semantic-release 3.1.0 (couplé à semantic-release 24.2.9), git-cliff 2.14.2, cocogitto 7.0.0, knope 0.24.0, release-plz 0.4.3. La 0.5.0 exige rustc 1.98 et la machine a 1.97.

github.com est refusé par le proxy de la session : tout vient de npm et crates.io. Les outils Rust sont installés par `cargo install --locked`.

**Prototype** : `scripts/plan.ts`, 182 lignes. Comparison des sorties : `scripts/verdicts.ts` → `out/verdicts.json`.

| Outil | a | b | ex-c | Remarque |
|---|---|---|---|---|
| attendu | 2.0.0 | 1.0.1 | 1.0.0 / 0.4.0 | |
| release-please | 2.0.0 | 1.0.1 | 1.0.0 | 0.4.0 avec `bump-minor-pre-major` |
| changesets (changesets écrits à la main) | 2.0.0 | 1.0.1 | non géré | sans fichier `.changeset/*.md` : plan vide |
| changesets (seul `a` major) | 2.0.0 | 1.0.1 (dépendant) | non géré | |
| semantic-release, dépôt entier | 2.0.0 | (global) | (global) | une seule version pour tout |
| semantic-release lancé dans `packages/b` | | **2.0.0 (faux)** | | pas de filtre par chemin |
| multi-semantic-release | 2.0.0 | 1.0.1 | non géré | note de b : « @ex/a upgraded to 2.0.0 » |
| git-cliff `--bumped-version` | 2.0.0 | 1.0.1 | 1.0.0 | 0.4.0 avec `breaking_always_bump_major=false` |
| cocogitto | 2.0.0 | 1.0.1 | **0.4.0** | |
| knope | 2.0.0 | **1.1.0 (faux)** | 0.4.0 | `b` reçoit un `feat` qui n'est pas le sien |
| release-plz | Rust seul | | 0.4.0 | |
| plan.ts strict / `--zero-ver shift` | 2.0.0 | 1.0.1 | 1.0.0 / 0.4.0 | |

## 3. Matrice de capacités
Colonnes : RP = release-please, CS = changesets, SR = semantic-release, MSR = multi-semantic-release, GC = git-cliff, CG = cocogitto, KN = knope, RZ = release-plz.

| Capacité | RP | CS | SR | MSR | GC | CG | KN | RZ |
|---|---|---|---|---|---|---|---|---|
| Versions depuis les commits conventionnels | oui | **non** (fichiers d'intention) | oui | oui | oui | oui | oui | oui |
| Monorepo | oui | oui | **non** | oui (npm) | particle (`--include-path` + `--tag-pattern` à la main) | oui | oui, par **portée** | oui (Cargo) |
| Attribution par chemin | oui | n/a | non | oui | oui | oui | **non** | oui |
| Bump des dépendants (b quand a change) | oui (plugin node-workspace) | oui | non | oui | non | non pour npm | non | oui (Cargo, non testé) |
| Multi-language npm + Rust | oui | non | non | non | oui | oui | oui | non (Rust) |
| Plan JSON sans écrire | particle (voir §5.1) | **oui** (`status -o`, `publish-plan -o` expérimental) | non (log) | non | **oui** (`--context`) | non | non | non (`update` écrit) |
| Dry-run sans forge | particle (faux serveur d'API) | oui | oui (URL http requise) | oui | oui | oui | oui | oui (`--registry-manifest-path`) |
| Changelog Markdown | oui | oui | oui | oui | oui | oui (global) | oui | oui |
| Écrit les fichiers | oui (via PR) | oui (`version`) | plugins, non testé | idem | non | oui (`bump` : commit + tag local) | oui | oui (`update`) |
| Crée le tag | oui | oui | oui | oui | non | oui (local) | oui (forge, non testé) | oui (`release --dry-run`) |
| Séparer planifier / publier | oui (`release-pr` / `github-release`) | oui | **non** | non | n/a | oui | oui | oui |
| Forge côté outil | GitHub seul | aucune | plugins GitHub/GitLab, non testés | idem | aucune | aucune | non testé | `--forge`, non testé |
| Pré-versions | non testé | non testé | non testé | non testé | non | non testé | non testé | non testé |

## 4. Ce qui se normalise bien, ce qui perd de l'information
**Se normalise bien** :
- `current` / `next` / `bump` pour `a` et `b` : tous les outils comparables donnent 2.0.0 et 1.0.1, sauf knope et semantic-release hors monorepo.
- La liste des commits qui justifient la version (sha, type, portée, sujet, breaking, numéro de PR du squash).
- Les fichiers à modifier (release-please les liste, y compris des fichiers absents comme `package-lock.json` ou `samples/package.json`).
- Le tag future : la convention est propre à chaque outil mais se déduit du project.

**Diverge ou perd de l'information** :
- **Politique 0.x** : `ex-c` vaut 1.0.0 chez release-please, git-cliff et plan.ts par défaut, 0.4.0 chez cocogitto, release-plz et knope. C'est un paramètre (`zero_ver`) à porter par le modèle.
- **Dépendants** : seuls release-please, changesets et multi-semantic-release propagent. Le plan de git-cliff est faux dès qu'une dépendance change seule.
- **Attribution** : le squash sans portée va à `a` et `c` par chemin, mais à **tous** les paquets chez knope (`b` 1.1.0). semantic-release lancé par paquet voit tous les commits (`b` 2.0.0).
- **Commits non conventionnels** : ignorés avec un avertissement par release-please, semantic-release et git-cliff. cocogitto en fait une erreur (`cog check` échoue). Le modèle doit garder la liste `skipped`.
- **`feat(c)!` sans pied** : ignoré par semantic-release avec le préréglage angular par défaut. Il faut `preset: conventionalcommits`. L'écart est invisible ici parce que `feat(a)!` a un pied.
- **Changelog** : seul le Markdown final et la liste structurée des raisons sont normalisables, pas le rendu.

**Modèle neutre de plan** (example réel : `out/custom.plan.json`) :

```
{ "schema":"release-plan/v0", "head":"<sha>", "options":{"zeroVer":"strict","depPolicy":"range"},
  "projects":[{ "project":"@ex/b","kind":"npm","path":"packages/b","current":"1.0.0","next":"1.0.1","bump":"patch",
    "first_release":false,"base_tag":"@ex/b@1.0.0","tag":"@ex/b@1.0.1",
    "reasons":[{"sha","type","scope","subject","breaking","pr","bump","via":"commit"|"dependency"}],
    "changelog_md":"## 1.0.1 ...",
    "dependents_bumped":[],"dependency_ranges_updated":{"@ex/a":"^1.0.0 -> ^2.0.0"} }],
  "skipped":[{"sha","subject":"Update stuff","why":"not conventional"}] }
```

Le plan est une donnée pure : même git, même graphe et mêmes options donnent la même sortie, sans réseau.

**Étapes et frontière forge** :
1. `plan` : historique git + graphe + options → JSON. N'écrit rien, pas de forge.
2. `prepare` : plan → fichiers modifiés (manifests, lockfiles, changelogs), commit sure une branche, puis demande de revue. Seule la PR passe par l'adaptateur forge.
3. `tag` : tags annotés en git local. La release (notes) passe par l'adaptateur forge.
4. `publish` : registres. C'est une tâche d'un workflow (DEC-0088 point 2), pas de forge.

L'adaptateur forge (GitHub, GitLab, Factory) se réduit à quatre verbes :
- `open_or_update_release_request`
- `find_merged_release_request`
- `create_release`
- `list_tags_or_releases` (utile à release-please seulement)

Tout le reste est local et déterministe. cocogitto, git-cliff, knope et release-plz le prouvent. Seul release-please mélange ces verbes à la lecture de l'état.

## 5. Surprises et pièges
1. **release-please n'a pas de mode local réel.** Le CLI 17.12.0 a `--dry-run`, `--local` et `--local-path`. `LocalGitHub` lit commits et tags dans git, mais appelle encore l'API pour la branche par défaut (REST) et les PR/releases fusionnées (GraphQL). Contournement mesuré :
   - un faux serveur de 23 lignes (`scripts/mock-github.ts`) via `--api-url` et `--graphql-url` ;
   - un `origin` git, car le clone fait `fetch origin` puis `reset --hard origin/main`.

   Le dry-run du CLI n'émet que du texte. Le JSON de `out/release-please.plan.json` vient de la bibliothèque (`Manifest.buildPullRequests()` via un import profond `release-please/build/src/local-github`, non exporté par `index.js`, donc fragile entre versions).
2. **Tags de release-please.** Le component d'un paquet npm est son nom sans portée (`a`) et le tag par défaut est `a-v1.0.0`. Le tag `@ex/a@1.0.0` n'a pas été trouvé et il est retombé sure le manifeste. Corrigé avec `component`, `tag-separator` et `include-v-in-tag` par paquet. La correspondence project ↔ tag est une donnée du modèle.
3. **Plugins release-please par défaut.** `node-workspace` fusionne les trois PR en une, et `cargo-workspace` s'y perd (« missing [package.name] »). Il faut `"separate-pull-requests": true`. Un avertissement « Unable to find root candidate » persiste sans effect sure les versions.
4. **semantic-release 26.0.2 exige Node ≥ 26.13.** Node 26.15.0 via le paquet npm `node@26` fonctionne. Le générateur de notes plante (`Invalid URL`) si `repositoryUrl` n'est pas http(s). Contournement : remote `https://example.test/…` plus `git config url.<bare>.insteadOf`.
5. **multi-semantic-release 3.1.0 est cassé avec semantic-release 26** (`semanticGetConfig is not a function`). Il marche avec semantic-release 24.2.9. Il touche aux internes de semantic-release : risque de maintenance.
6. **changesets 3.1.0 ne voit pas un workspace npm sans lockfile** (« @ex/a not in the workspace »). Surtout, il ne calcule rien depuis les commits : sans fichier changeset, le plan est vide (code retour 0). C'est un modèle par intention, pas par historique.
7. **cocogitto 7.0.0.**
   - Config : `[monorepo.packages.<nom>]`. `[packages.<nom>]` est rejeté (« unknown field `packages` »), alors que la doc dans le code le montre.
   - Tags : il attend `<paquet><sép><version>`. `ex-c-v0.3.0` n'est pas reconnu : il propose 0.1.0, il faut `ex-c@0.3.0`.
   - `cog check` échoue sure un commit non conventionnel, et `--dry-run` n'imprime que la version.
8. **knope 0.24.0.** Attribution par portée uniquement. Tags `<nom>/v<version>`. Les noms viennent de `knope.toml`, pas des manifests.
9. **release-plz.** Par défaut il compare au registre crates.io. Pour rester local : `--registry-manifest-path` vers un checkout au dernier tag, ce qui donne 0.4.0 sans réseau. `update` écrit (`Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`), donc pas de plan JSON. Le lien de comparison du changelog suppose un tag `v0.3.0`.
10. **Squash `(#12)`** : le numéro de PR est reconnu. Un squash avec plusieurs commits conventionnels dans le corps (release-please sait les éclater) n'a pas été testé.
11. **Compilation Rust** : cocogitto, knope et release-plz ont pris environ une heure au total sure 4 cœurs. `cargo install release-plz` a échoué deux fois avec « could not execute process rustc … No such file » (cause non établie, probablement la machine partagée), puis a réussi en `-j1`. Un adaptateur « marketplace » aura besoin de binaires précompilés. GitHub étant bloqué ici, ce point est non vérifié.

## 6. Effort estimé pour un adaptateur de ce type
Ordres de grandeur non mesurés, sauf le prototype.
- **Calcul de plan maison** : 182 lignes de TS (Bun), sans dépendance. Il couvre le graphe npm + Cargo, les tags par project, l'attribution par chemin, le bump, la propagation aux dépendants et le changelog. En Rust, deux à trois fois plus.
- **Ce qui manque par rapport aux outils** : pré-versions, `Release-As:`, groupes liés, `version.workspace = true`, dépendances Cargo par `path`, plages npm complexes (`workspace:^`, `||`), mise à jour des lockfiles, historique non linéaire (`--no-merges` perd le titre d'un merge commit, tag inatteignable depuis HEAD), squash multi-commit, reverts, premier release (le prototype prend la version du manifeste telle quelle). C'est ce que RES-0004 appelait la valeur cachée de release-please : ses 31 521 lignes de tests.
- **Adaptateur release-please pour le plan** : 20 lignes de glue (`rp-plan.cjs`), un faux serveur de 23 lignes, la génération de la config et du manifeste, la correspondence de tags. Fragile.
- **Adaptateur git-cliff** : le plus simple (une commande par project, JSON de contexte). Il ne connaît ni graphe ni dépendants, donc c'est un lecteur de commits, pas un planificateur.
- **Adaptateurs `prepare`** : un par écosystème. changesets (`version`), release-plz (`update`) et knope le font déjà en local, avec chacun sa convention de tags.
- **Adaptateur forge** : quatre verbes. GitHub par `gh` : petit. Factory : non étudié.

## 7. Verdict
Réaliste sous conditions : un plan neutre sans forge coûte peu (182 lignes, mêmes versions que release-please sure la fixture) à condition que Codebase porte lui-même le graphe, le mapping project ↔ tag, la politique 0.x et les commits ignorés, et que les outils existants ne servent qu'à `prepare` et à la forge ; release-please, sans vrai mode local ni JSON par le CLI, est à garder pour `prepare`/forge ou comme référence de comparison (`review_if` de DEC-0088), pas comme source du plan.
