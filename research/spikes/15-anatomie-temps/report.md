# Spike 15 : anatomie du temps d'une mission

Date des measures : 2026-12-10. Machine : Linux 6.18, 4 cœurs partagés entre les agents. Python 3.13.18 (scripts), `gh` en lecture seule (GET).

## 1. Question

L'hypothèse du propriétaire : environ un tiers du temps d'une mission part dans l'initialisation du worktree, l'installation des outils et des dépendances, et dans le travail fait en double (build et tests en local puis en CI, chaque agent qui recompile). Le spike pose une taxonomie des durées, la measure sure ce qui existe sure cette machine, et dit si l'hypothèse tient.

Fait : aucune de ces sources n'est une mission de code ordinaire (codeur, reviewer, CI) mesurée de bout en bout. Les transcriptions sont cells d'agents de spikes, les journaux de missions ne détaillent pas les phases, les durées de CI sont cells de jobs. L'hypothèse ne peut donc être testée que par morceaux (section 9).

## 2. Sources et méthode

| Source | Contenu utilisé | Accès |
|---|---|---|
| `/root/.claude/projects/-home-user/*.jsonl` et `*/subagents/agent-*.jsonl` | 15 sous-agents de spikes (4 encore en course au moment de la measure, voir section 7) et la session principale (orchestrateur). Mon propre agent est exclu. 921 appels d'outils des sous-agents, dont 832 commands Bash | lecture seule |
| `flow-log.md` de `codebase/work/archive`, `minifactory/work`, `ward/work`, `bench/work` | lignes par mission : sessions, minutes, tours de correction | lecture seule |
| `report.md` des missions (`codebase`, `minifactory`, `ward`, `bench`, `factory/.jig`) | recherche de durées, jetons, coûts | lecture seule |
| `.github/workflows/*.yml`, `lefthook.yml`, `package.json`, `scripts/check*`, `AGENTS.md` / `CLAUDE.md` | étapes locales et de CI | lecture seule |
| `gh api repos/<dépôt>/actions/runs` et `.../runs/<id>/jobs` | durées réelles de jobs et d'étapes, jusqu'à 15 runs terminés (push et pull request) par dépôt | accepté, GET seulement |
| `codebase/docs/observe.md`, `crates/codebase-observe/`, `docs/run.md` | ce que Codebase enregistre déjà | lecture seule |

Méthode sure les transcriptions. Chaque événement `assistant` ou `user` porte un horodatage. L'intervalle entre deux événements consécutifs est attribué à l'événement qui le determine : s'il est un résultat d'outil, à cet outil (donc à sa catégorie) ; s'il est un message de l'assistant, au modèle (réflexion et génération de texte) ; s'il est un message utilisateur non issue d'un outil, à une pause. Les sommes retombent exactement sure la durée totale. Quand plusieurs outils tournent en parallèle, l'intervalle est attribué au résultat qui le clôt.

Aucun contenu de message ou de fichier n'est copié : les scripts n'écrivent que des durées, des catégories et des noms génériques de commands (outil et sous-commande).

Scripts, dans `scripts/` : `classify.py` (classifieur), `analyse_transcripts.py` (measure), `aggregate.py` (tableaux), `mission_logs.py` (journaux), `ci_durations.py` (CI). Sorties : `out/raw.json`, `out/tables.md`, `out/ci.json`, `out/ci_table.md`, `out/missions.txt`. Pour rejouer : `python3 scripts/analyse_transcripts.py /root/.claude/projects/-home-user out/raw.json && python3 scripts/aggregate.py out/raw.json`.

## 3. Taxonomie et règle

| Catégorie | Contenu | Règle de classement (sure la commande Bash nettoyée) |
|---|---|---|
| `init_worktree` | initialisation du dépôt ou du clone | `git clone`, `git init`, `git worktree`, `git lfs pull`, `lefthook install`, `copier copy/update`, `bench init` |
| `install_outils` | installation d'outils | `proto install`, `rustup`, `cargo install`, `mise install`, `go install`, `apt install`, `pip install` d'un outil connu, `npm/bun install -g`, `curl \| sh` |
| `install_deps` | installation de dépendances | `bun/npm/pnpm install`, `pip install`, `uv sync`, `cargo fetch/add` |
| `build` | compilation | `cargo build/check/run/doc`, `bun build`, `tsc`, `moon run *build`, `make`, `turbo run build` |
| `tests_checks` | tests et vérifications | `cargo test/nextest/clippy/fmt/deny`, `bun run test/check/lint`, `vitest`, `pytest`, `moon run/ci`, outils de lint nommés en tête de commande |
| `reseau` | réseau et téléchargement | `curl`, `wget`, `gh api`, `git fetch/pull/push`, et les outils `WebFetch`, `WebSearch` |
| `attente` | attente active | `sleep`, `until`, `pgrep`, `wait`, outil `Monitor` |
| `script_autre` | script ou commande non reconnue (scripts de measure des spikes, `python3`, `bash x.sh`) | repli |
| `lecture_exploration` | lecture du code | `ls`, `cat`, `grep`, `find`, `head`, `tail`, `sed`, `jq`, `git log/status/diff`, outils `Read`, `Grep`, `Glob` |
| `ecriture` | écriture | `mkdir`, `cp`, `mv`, `rm`, `chmod`, redirections, outils `Write`, `Edit` |
| modèle ≤120 s | réflexion et génération entre un résultat d'outil et l'appel suivant | intervalle terminé par un message de l'assistant |
| modèle >120 s | même chose, mais l'écart dépasse 120 s : génération très longue, ou pause (orchestrateur, notification) | seuil fixe |
| `delegation` | lancement de sous-agents | outils `Agent`, `SendMessage` (aucune measure ici) |
| `review_iteration`, `ci` | review, itération, CI | non observables dans une transcription de spike : lus dans les journaux (section 5) et via `gh api` (section 6) |

Préparation de la commande avant classement : corps des heredocs et contenu des chaînes entre guillemets retirés (pour qu'un `echo "cargo build"` ou un fichier écrit ne compte pas), puis découpe en segments (`&&`, `;`, `|`, retour à la ligne), préfixes neutres retirés (`cd`, `export`, variables, `time`, `nice`, `npx`, `echo`). Une commande composée prend la catégorie de plus haute priorité de ses segments, dans l'ordre du tableau (init, outils, deps, build, tests, réseau, attente, script, lecture, écriture).

Règle d'attente : les `sleep`, `until` et `Monitor` sont rangés dans `attente`, car ce qu'ils attendant n'est pas mesuré. Une heuristique sure les mots de la commande (table T2b) indique ce qu'ils semblent attendre. C'est une hypothèse, pas une measure.

## 4. Résultats sure les transcriptions

Avertissement. Ce sont 15 agents de spikes, dont le travail consiste à installer des outils candidates pour les comparer, et la machine a 4 cœurs partagés par des agents qui tournaient en même temps (durée cumulée 272 min, durée réelle de l'ensemble 74 min). Ce ne sont pas des missions de code ordinaires : les parts d'installation et d'attente sont probablement surévaluées par rapport à un codeur sure un dépôt déjà installé. Ce n'est pas représentatif.

#### T1 durée et répartition (minutes, % du total)

| Agent (id court, mission) | Total min | Outils | Modèle ≤120 s | Modèle >120 s | init | outils | deps | build | tests | réseau | attente | lecture | écriture | script | délég. |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| a0e546d1 Spike format/lint adapters | 32.9 | 56 % | 25 % | 19 % | 0 % | 0 % | 1 % | 0 % | 7 % | 0 % | 45 % | 0 % | 0 % | 3 % | 0 % |
| a146deb4 Spike polyglot repository | 13.7 | 34 % | 66 % | 0 % | 0 % | 1 % | 2 % | 11 % | 1 % | 2 % | 0 % | 7 % | 0 % | 9 % | 0 % |
| a1cfb24f Spike dependency update providers | 24.4 | 85 % | 15 % | 0 % | 0 % | 25 % | 5 % | 0 % | 3 % | 1 % | 8 % | 0 % | 0 % | 42 % | 0 % |
| a3040cea Spike secrets and commit lint | 39.9 | 62 % | 38 % | 0 % | 1 % | 1 % | 1 % | 0 % | 0 % | 0 % | 16 % | 9 % | 0 % | 34 % | 0 % |
| a5580f9d Spike core engine prototype in Rust | 14.9 | 40 % | 60 % | 0 % | 2 % | 0 % | 1 % | 9 % | 2 % | 0 % | 0 % | 0 % | 0 % | 26 % | 0 % |
| a5fcf3f9 Spike 13 verdicts and CI trust | 2.5 | 9 % | 91 % | 0 % | 7 % | 0 % | 0 % | 0 % | 0 % | 0 % | 0 % | 0 % | 0 % | 2 % | 0 % |
| a6cfe337 Prototype console UX designs | 12.9 | 19 % | 80 % | 0 % | 1 % | 0 % | 2 % | 9 % | 0 % | 3 % | 0 % | 0 % | 0 % | 4 % | 0 % |
| a74e1376 Spike templates via Copier | 16.6 | 70 % | 30 % | 0 % | 4 % | 0 % | 0 % | 1 % | 0 % | 1 % | 54 % | 0 % | 0 % | 10 % | 0 % |
| a975d20e Spike reuse inventory of old repo | 16.3 | 89 % | 11 % | 0 % | 0 % | 0 % | 0 % | 2 % | 82 % | 0 % | 5 % | 0 % | 0 % | 1 % | 0 % |
| aab13849 Spike toolchain providers | 21.8 | 39 % | 61 % | 0 % | 0 % | 7 % | 0 % | 0 % | 0 % | 3 % | 0 % | 6 % | 6 % | 16 % | 0 % |
| aae6fff4 Spike 14 shared workspace cache | 2.4 | 54 % | 46 % | 0 % | 29 % | 0 % | 6 % | 0 % | 17 % | 0 % | 0 % | 0 % | 0 % | 2 % | 0 % |
| abefd423 Catalogue actions × providers | 4.9 | 14 % | 86 % | 0 % | 0 % | 0 % | 0 % | 0 % | 0 % | 10 % | 0 % | 4 % | 0 % | 0 % | 0 % |
| ace42eb4 Spike fingerprints and baselines | 16.4 | 21 % | 79 % | 0 % | 0 % | 0 % | 0 % | 1 % | 0 % | 0 % | 6 % | 3 % | 0 % | 10 % | 0 % |
| adbbc547 Spike workflow and cache providers | 19.0 | 48 % | 52 % | 0 % | 0 % | 1 % | 0 % | 30 % | 2 % | 1 % | 11 % | 2 % | 0 % | 1 % | 0 % |
| ae49ee2f Spike release providers | 34.6 | 76 % | 24 % | 0 % | 0 % | 3 % | 3 % | 0 % | 0 % | 0 % | 66 % | 1 % | 0 % | 3 % | 0 % |
| MAIN session principale (orchestrateur) | 94.8 | 1 % | 22 % | 77 % | 0 % | 0 % | 0 % | 0 % | 0 % | 0 % | 0 % | 0 % | 0 % | 1 % | 0 % |
| **Some des 15 sous-agents** | 273.3 | 56 % | 42 % | 2 % | 1 % | 4 % | 1 % | 4 % | 7 % | 1 % | 22 % | 3 % | 1 % | 14 % | 0 % |

Lecture : « Outils » = temps passé dans l'exécution des outils ; « Modèle » = réflexion et génération. La some de ces trois colonnes fait 100 %. Les colonnes suivantes découpent le temps d'outils (donc leur some ne dépasse pas la colonne « Outils »). La session principale est cell de l'orchestrateur : 1 % d'outils, le reste est de la réflexion et des attentes de plus de 120 s (messages de l'utilisateur, notifications de sous-agents). Son temps n'est pas du temps de mission.

#### T2 sous-agents agrégés : secondes par catégorie

| Catégorie | Secondes | % du total | % du temps outil |
|---|---|---|---|
| init_worktree | 133 | 1 % | 1 % |
| install_outils | 582 | 4 % | 6 % |
| install_deps | 225 | 1 % | 2 % |
| build | 633 | 4 % | 7 % |
| tests_checks | 1079 | 7 % | 12 % |
| reseau | 163 | 1 % | 2 % |
| attente | 3536 | 22 % | 39 % |
| lecture_exploration | 447 | 3 % | 5 % |
| ecriture | 84 | 1 % | 1 % |
| script_autre | 2292 | 14 % | 25 % |
| delegation | 0 | 0 % | 0 % |
| modèle ≤120 s | 6838 | 42 % | - |
| modèle >120 s | 384 | 2 % | - |

Init + outils + deps : 941 s = 6 % du total des sous-agents. Avec build : 1574 s = 10 %.

Calcul : init + outils + deps en commands directs = 941 s, soit 6 % du temps cumulé des sous-agents (16 397 s).

#### T2b attentes (sleep, until, Monitor) : ce qu'elles semblent attendre (heuristique sure les mots de la commande)

| Hypothèse | Secondes | % du total sous-agents |
|---|---|---|
| install_outils | 1603 | 10 % |
| tests_checks | 870 | 5 % |
| build | 578 | 4 % |
| indetermine | 315 | 2 % |
| install_deps | 169 | 1 % |

#### T2c bornes de la part « mise en place » (sous-agents, % du temps total)

| Définition | Secondes | % |
|---|---|---|
| Borne basse : init + install outils + install deps, commands directs | 941 | 6 % |
| Borne haute 1 : + attentes dont les mots désignent une installation | 2713 | 17 % |
| Borne haute 2 : + builds directs et attentes désignant un build | 3925 | 24 % |
| Pour mémoire : temps total des sous-agents / temps outil | 16397 / 9175 | - |

Fait : sure ces 15 agents, la part « mise en place » (init, installation d'outils et de dépendances) va de 6 % (commands directs) à 17 % (en y ajoutant les attentes qui semblent viser une installation). Avec les builds, de 10 % à 24 %. Le temps du modèle (réflexion et génération) pèse 44 % du total. Le seuil d'un tiers n'est atteint dans aucune des bornes.

Fait : la répartition est très inégale. Dans `ae49ee2f` (release), 1 367 s d'attente semblent viser des installations d'outils (cargo install, etc.) ; dans `a1cfb24f` (mises à jour de dépendances), deux `go install` ont duré 290 s et 78 s. Dans la majorité des agents, la mise en place est inférieure à 10 %.

Fait : 77 % des commands Bash durent moins de 5 s ; la médiane est de 0,7 s, le 90e centile de 16 s. Les dix commands les plus longues représentent 42 % du temps cumulé des commands Bash. Le temps passé dans les outils se concentre donc sure quelques commands (attentes, `cargo test`, `go install`).

Durées par catégorie de commande Bash (nombre, cumul, médiane) : init 32 appels, 133 s, 1 s ; install outils 32, 582 s, 4 s ; install deps 30, 225 s, 5 s ; build 71, 633 s, 5 s ; tests et checks 38, 1 079 s, 3 s.

#### T3 dix commands les plus longues par agent (famille générique, catégorie, secondes, arrière-plan)

**a0e546d1** (Spike format/lint adapters) : sleep [attente] 291 s; until [attente] 282 s; until [attente] 231 s; cargo fmt [tests_checks] 121 s; sleep [attente] 60 s; sleep [attente] 20 s; cargo clippy [tests_checks] 15 s; npm i [install_deps] 14 s; python3 [script_autre] 10 s; bun [script_autre] 8 s

**a146deb4** (Spike polyglot repository) : ls [lecture_exploration] 31 s; cargo clean [script_autre] 27 s; cat [lecture_exploration] 23 s; t(){ [script_autre] 19 s; turbo [build] 17 s; $P [script_autre] 16 s; moon run [build] 16 s; cargo build [build] 15 s; cargo clippy [tests_checks] 11 s; cargo build [build] 11 s

**a1cfb24f** (Spike dependency update providers) : +%s.%N [script_autre] 401 s; go install [install_outils] 290 s; for [script_autre] 186 s; go install [install_outils] 78 s; sleep [attente] 69 s; $D [tests_checks] 51 s; pgrep [attente] 43 s; npm install [install_deps] 34 s; npm install [install_deps] 23 s; .bin [script_autre] 11 s

**a3040cea** (Spike secrets and commit lint) : sleep [attente] 121 s; sed [lecture_exploration] 120 s; bash [script_autre] 115 s; sleep [attente] 110 s; bash [script_autre] 110 s; sleep [attente] 100 s; python3 [script_autre] 70 s; python3 [script_autre] 68 s; python3 [script_autre] 63 s; sed [lecture_exploration] 54 s

**a5580f9d** (Spike core engine prototype in Rust) : uptime [script_autre] 101 s; demo.sh [script_autre] 94 s; cargo build [build] 35 s; demo.sh [script_autre] 23 s; cargo check [build] 17 s; git init [init_worktree] 15 s; cargo build [build] 15 s; cargo build [build] 11 s; npm install [install_deps] 6 s; cargo fmt [tests_checks] 5 s

**a5fcf3f9** (Spike 13 verdicts and CI trust) : git clone [init_worktree] 8 s; git [script_autre] 3 s; git clone [init_worktree] 2 s; which [reseau] 1 s; git clone [init_worktree] 1 s; time [init_worktree] 0 s; git [script_autre] 0 s; ls [lecture_exploration] 0 s; git [script_autre] 0 s; sed [lecture_exploration] 0 s

**a6cfe337** (Prototype console UX designs) : cargo build [build] 24 s; cargo build [build] 12 s; git init [init_worktree] 10 s; cargo build [build] 10 s; npm i [install_deps] 10 s; cargo check [build] 10 s; python3 [script_autre] 8 s; cargo build [build] 7 s; python3 [script_autre] 7 s; python3 [script_autre] 6 s

**a74e1376** (Spike templates via Copier) : until [attente] 537 s; uname [script_autre] 56 s; copier copy [init_worktree] 14 s; scenario.sh [script_autre] 11 s; scenario.sh [script_autre] 7 s; scenario.sh [script_autre] 7 s; copier update [init_worktree] 6 s; cargo build [build] 6 s; $W [script_autre] 5 s; scenario.sh [script_autre] 5 s

**a975d20e** (Spike reuse inventory of old repo) : cargo test [tests_checks] 582 s; cargo clippy [tests_checks] 102 s; cargo clippy [tests_checks] 71 s; cargo test [tests_checks] 46 s; until [attente] 40 s; cargo build [build] 20 s; sleep [attente] 5 s; for [script_autre] 4 s; cargo test [tests_checks] 2 s; sleep [attente] 1 s

**aab13849** (Spike toolchain providers) : install.sh [ecriture] 62 s; for [script_autre] 39 s; and [script_autre] 34 s; python3 [script_autre] 33 s; mise install [install_outils] 29 s; for [script_autre] 26 s; install.sh [ecriture] 22 s; tail [lecture_exploration] 19 s; cat [lecture_exploration] 19 s; tail [lecture_exploration] 18 s

**aae6fff4** (Spike 14 shared workspace cache) : t [init_worktree] 22 s; t [tests_checks] 14 s; git clone [init_worktree] 13 s; t [init_worktree] 6 s; t [tests_checks] 6 s; t [tests_checks] 5 s; t [install_deps] 5 s; t [install_deps] 3 s; . [script_autre] 2 s; git clone [init_worktree] 1 s

**abefd423** (Catalogue actions × providers) : cat [lecture_exploration] 11 s; curl [reseau] 4 s; curl [reseau] 3 s; curl [reseau] 2 s; curl [reseau] 1 s; gh api [reseau] 0 s; cat [lecture_exploration] 0 s; sed [lecture_exploration] 0 s; cat [lecture_exploration] 0 s; head [lecture_exploration] 0 s

**ace42eb4** (Spike fingerprints and baselines) : sleep [attente] 60 s; python3 [script_autre] 24 s; python3 [script_autre] 14 s; cat [lecture_exploration] 13 s; python3 [script_autre] 12 s; python3 [script_autre] 12 s; python3 [script_autre] 11 s; python3 [script_autre] 8 s; bun [build] 7 s; cat [lecture_exploration] 6 s

**adbbc547** (Spike workflow and cache providers) : measure.sh [build] 120 s; sleep [attente] 100 s; $M [build] 22 s; measure.sh [build] 21 s; $M [build] 19 s; $M [build] 17 s; $M [build] 16 s; sleep [attente] 15 s; $M [build] 15 s; $M [build] 12 s

**ae49ee2f** (Spike release providers) : until [attente] 470 s; until [attente] 435 s; until [attente] 340 s; sleep [attente] 121 s; cargo install [install_outils] 37 s; du [lecture_exploration] 24 s; cargo install [install_outils] 20 s; npm i [install_deps] 19 s; npm i [install_deps] 19 s; npm i [install_deps] 9 s

**MAIN** (session principale (orchestrateur)) : curl [reseau] 3 s; rustup toolchain [install_outils] 2 s; and [script_autre] 0 s; git [script_autre] 0 s; cat [lecture_exploration] 0 s; for [script_autre] 0 s; tr [script_autre] 0 s; ls [lecture_exploration] 0 s; for [script_autre] 0 s; git log [lecture_exploration] 0 s

Les familles sont des noms génériques d'outil et de sous-commande. `+%s.%N`, `$M`, `t`, `for` et `$CBT` sont des commands que le classifieur n'a pas su nommer (variables, functions shell, boucles).

#### Travail fait en double entre agents

Fait : les clés ci-dessous sont des familles de commands normalisées (sans chemin) lancées par plusieurs agents. Elles sont lancées dans des dossiers de spikes différents : ce sont des recompilations de dépôts distincts, pas la relance de la même compilation dans le même dépôt. Le double emploi réel (même dépôt, mêmes entrées) n'est pas détectable sans clé de tâche (section 8).

#### T4 travail en double : même famille de commande normalisée lancée par plusieurs agents

| Clé normalisée | Agents distincts | Lancements | Durée cumulée (s, approx.) |
|---|---|---|---|
| cargo test | 4 | 8 | 647 |
| cargo clippy | 4 | 15 | 335 |
| npx moon | 2 | 28 | 276 |
| cargo build | 7 | 23 | 212 |
| npx turbo | 2 | 16 | 127 |
| cargo install "$PWD/rust" | 1 | 4 | 68 |
| curl github.com | 5 | 13 | 36 |
| cargo check | 2 | 4 | 31 |
| git clone | 4 | 8 | 27 |
| npm install 2> | 3 | 3 | 16 |
| npm install prettier@3.10.2 | 2 | 3 | 15 |
| curl api.github.com | 3 | 4 | 4 |
| curl registry.npmjs.org | 2 | 6 | 4 |
| curl turborepo.com | 1 | 4 | 4 |
| curl proxy.golang.org | 2 | 5 | 3 |
| curl crates.io | 2 | 2 | 3 |
| rustup toolchain list | 2 | 2 | 2 |

Lecture : `cargo build` a été lancé 23 fois par 7 agents (212 s cumulées), `cargo clippy` 15 fois par 4 agents (335 s), `cargo test` 8 fois par 4 agents (647 s, dont un seul lancement de 582 s). Les téléchargements `curl` vers github.com viennent de 5 agents. `npm install prettier@3.10.2` a été lancé par 2 agents. Déduction : une partie de ce travail aurait été évitée par un cache d'artefacts ou d'outils partagé, mais ces transcriptions ne disent pas si les entrées étaient identiques. Non mesuré.

## 5. Résultats sure les journaux de missions

Sources : `codebase/work/archive/flow-log.md` (68 lignes), `minifactory/work/flow-log.md` (10 lignes), `ward/work/flow-log.md` et `bench/work/flow-log.md` (tableaux vides : 0 ligne). Extraction par `scripts/mission_logs.py` ; brute dans `out/missions.txt`.

Les colonnes sont : mission, voie (lane), sessions, minutes, constants bloquants, tours, notes. Il n'y a ni jeton ni coût dans ces journaux. Les `report.md` (63 dans `codebase`, 10 dans `minifactory`, 17 dans `ward`, 5 dans `bench`, ceux de `factory/.jig`) ne donnent pas de durée ni de coût par mission : les rares occurrences de « minutes » ou de « tokens » concernent des tests, des délais de verrou ou des jetons de session.

| Dépôt | Missions au journal | Lignes avec minutes détaillées (codeur, reviewer, correction) | Lignes avec un seul total | Some des minutes |
|---|---|---|---|---|
| codebase (archive) | 68 | 29 | 36 | détaillées : codeur 817, review 433, correction 135 ; totaux seuls : 2 454 |
| minifactory | 10 | 0 | 10 | 854 |
| ward | 0 | - | - | - |
| bench | 0 | - | - | - |

Faits tirés de `codebase` (les 29 lignes détaillées) : le temps de review et de correction représente 41 % du temps de codeur, de review et de correction ((433 + 135) / (817 + 433 + 135)). Les médianes : 25 min de codeur. Nombre moyen de tours de correction : 0,97 par mission, maximum 5. Voies : 27 `light`, 18 `full`, 22 `none` (depuis le 2026-12-05, DEC-0065), 1 autre. 14 lignes sure 68 mentionnent la CI dans leurs minutes ou leurs notes ; une ligne mentionne un arrêt sure limit de débit du compte.

Fait : minifactory, 10 missions, 854 min au total (moyenne arithmétique 85 min), tours moyens 1,5, maximum 4.

Limites de lecture : les minutes ne sont pas homogènes (« du lancement du codeur à la fusion » dans certain journaux, « temps de session » dans d'autres). Le journal ne sépare ni l'installation, ni le build, ni l'attente de la CI : la répartition par phase n'existe pas dans ces sources. Ce que le journal chiffre bien est la part de review et de correction, pas cell de la mise en place.

## 6. Double emploi local et CI

### 6.1 Étapes par dépôt

Légende : L = lancé en local (hook ou commande demandée par les instructions de l'agent), C = lancé en CI, L+C = les deux.

| Dépôt | Étape | Local | CI |
|---|---|---|---|
| ward | `cargo fmt`, `cargo clippy`, tests | L (instruction, par crate ; pas de hook) | C : `cargo fmt --check`, `clippy --workspace`, `cargo test --workspace`, chacun dans son job, avec cache cargo : L+C |
| ward | `cargo deny check` | non demandé | C seul |
| minifactory | `cargo fmt`, `clippy`, tests | L (instruction, pas de hook) | C : `rustup toolchain install`, fmt, clippy, `cargo test --workspace` : L+C ; second workflow `codebase check --strict` : C seul |
| codebase | `cargo fmt`, `clippy`, `nextest -p`, `python3 .nanofactory/check.py` | L (instruction, pas de hook) | C : fmt, clippy `--workspace`, `nextest --workspace`, `codebase check`, `check --strict --delegates`, tests distants, matrice d'OS, `checks-report` (`cargo build -p codebase`), `action`, `action-remote`, `work` (nanofactory check) : L+C pour fmt, clippy, tests, work ; le reste C seul. Workflows planifiés : `corpus`, `nightly`, `tools-real` |
| linear (reeplika) | lint et format des fichiers indexés | L (pre-commit) | C : lint, format |
| linear | `bun run check:push` : types, lint, format, vérifications de code généré, knip, règles d'import, tests des seuls fichiers touchés | L (pre-push) | C : tous ces contrôles avec `vitest run` complete : L+C |
| linear | build, budget du bundle | L (`bun run check`, à la fin) | C : `bun run build && bun run size` : L+C ; le titre de PR (commitlint) est C seul |
| notion (reeplika) | `bun run check` : static, test, build | L (pre-push) | C : 4 jobs (`static`, `test-ui`, `test-backend`, `build`), chacun avec `bun install --frozen-lockfile` : L+C intégral ; gitleaks dans un workflow `Secrets` : C seul |
| stackforge | `bun run check` : types, lint, format, tests, knip, règles d'import, autotest | L (pre-push, sous verrou machine, sauté si le push ne touche que la documentation) | C : un job `check` qui refait ces contrôles (+ commitlint de PR) : L+C |
| stackforge | `licenses`, `effects` | L seul (absents du `ci.yml`) | non lancé en CI |
| stackforge | `packages:build`, `packages:smoke` | non dans `check` | C seul |
| template, nanofactory | `./scripts/check` (lint, test, build) | L (pre-commit, `pre-commit install`) | C : les mêmes scripts, plus CodeQL, Scorecard, secrets, dépendances, titre de PR : L+C pour le script |
| bench, factory | - | `factory` : `checks.toml` exécuté par Jig dans un worktree neuf (initialisation à chaque passage par construction) ; `bench` : rien trouvé | pas de `.github` : pas de CI |

Fait : les 8 dépôts qui ont une CI (`codebase`, `linear`, `minifactory`, `nanofactory`, `notion`, `stackforge`, `template`, `ward`) y refont l'essentiel de ce que le check local exécute. Pour `ward`, `minifactory` et `codebase`, le check local est une consigne écrite dans les instructions des agents, pas un hook. Le cas de `notion` est le plus net : le pre-push lance `bun run check` en entier et la CI en relance les quatre parties.

### 6.2 Durées réelles de CI

Source : `gh api` en GET, accepté (lecture de `actions/runs` et `actions/runs/<id>/jobs` pour `forgeronsh/*` et `reeplika/*`). Échantillon : les runs terminés les plus récents (jusqu'à 15 par dépôt, push et pull request), soit 91 runs. `bench` et `factory` : 0 run. Les étapes sont rangées par la même idée que la taxonomie, d'après leur nom (heuristique : les étapes à nom libre sont classées par mots-clés).

| Dépôt | Runs | Temps de jobs cumulé (s) | Init/setup/cache | Install outils | Install deps | Build | Tests et checks | Autre | Médiane durée (réelle) d'un run (s) |
|---|---|---|---|---|---|---|---|---|---|
| forgeronsh/codebase | 6 | 2165 | 11 % | 7 % | 0 % | 3 % | 72 % | 2 % | 338 |
| forgeronsh/ward | 14 | 1216 | 29 % | 0 % | 0 % | 0 % | 54 % | 1 % | 30 |
| forgeronsh/minifactory | 13 | 2258 | 6 % | 4 % | 0 % | 0 % | 88 % | 1 % | 7 |
| forgeronsh/stackforge | 11 | 6120 | 9 % | 0 % | 0 % | 0 % | 89 % | 1 % | 664 |
| forgeronsh/template | 14 | 2175 | 41 % | 0 % | 8 % | 0 % | 10 % | 36 % | 49 |
| forgeronsh/nanofactory | 12 | 772 | 55 % | 0 % | 1 % | 0 % | 9 % | 25 % | 43 |
| forgeronsh/bench | 0 | - | - | - | - | - | - | - | - |
| forgeronsh/factory | 0 | - | - | - | - | - | - | - | - |
| reeplika/linear | 10 | 3833 | 12 % | 0 % | 0 % | 8 % | 79 % | 0 % | 493 |
| reeplika/notion | 11 | 978 | 55 % | 0 % | 2 % | 2 % | 33 % | 0 % | 21 |
| **Tous** | 91 | 19517 | 18 % | 1 % | 1 % | 2 % | 68 % | 6 % | - |

Fait : sure l'ensemble de l'échantillon, 18 % du temps de jobs est de l'initialisation (checkout, installation de l'environment, cache), 1 % de l'installation d'outils, 1 % de l'installation de dépendances, 2 % de build, 68 % de tests et vérifications. Dans les dépôts rapides (`notion`, `nanofactory`, `template`), l'initialisation pèse 41 % à 55 % du temps de job, parce que les jobs sont courts (médiane 21 à 49 s par run). Dans les dépôts lourds (`stackforge`, `linear`, `codebase`), elle pèse 9 % à 12 %.

Fait : durées du job principal (médiane, nombre de runs) : `stackforge` `check` 955 s (7), `linear` `check` 539 s (7), `codebase` `check` 326 s (5), `ward` `test` 30 s (14), `clippy` 21 s, `deny` 16 s, `fmt` 14 s, `notion` `static` 63 s, `test-ui` 50 s, `test-backend` 34 s, `build` 28 s.

Chiffre du double emploi, calculé sure ces runs : le temps de tests et vérifications qui refait un contrôle aussi lancé en local (hook pre-push ou commande exigée avant transmission) est de 5 444 s pour `stackforge`, 3 020 s pour `linear`, 324 s pour `notion`, 651 s pour `ward`, 1 987 s pour `minifactory`, 1 555 s pour `codebase` (some sure les runs échantillonnés ; le détail par run n'est pas conservé). Déduction : ces secondes sont du temps de CI, pas du temps de l'agent. Elles retardent la fusion, mais ne bloquent l'agent que s'il attend le résultat. Le temps local redoublé n'est pas mesuré ici, faute de journal de commands locales par dépôt.

## 7. Limites et biais

1. Les transcriptions sont cells d'agents de spikes (comparison d'outils, installation de candidates, measures), pas de missions de code. Leur mise en place est probablement plus lourde que cell d'un codeur sure un dépôt déjà installé, et leur « attente » plus longue. Pas représentatif.
2. Machine de 4 cœurs partagés entre jusqu'à 15 agents : les durées de build et d'installation sont gonflées par la contention.
3. 4 sous-agents n'avaient pas fini au moment de la measure (`a5fcf3f9`, `a975d20e`, `aae6fff4`, `ace42eb4` : `finished` absent de leur fichier méta) ; leurs durées sont partielles (`a5fcf3f9` n'a que 2 minutes, `aae6fff4` 2). Mon propre agent est exclu.
4. Les commands lancées en arrière-plan ou attendues par `sleep`/`until` cachent le vrai travail : l'attente est une borne, pas une measure (table T2b). Les intervals de plus de 120 s du modèle mélangent génération longue et pause. La session principale contient des attentes humaines.
5. Le classifieur est un jeu de motifs : une commande composée prend une seule catégorie. Les scripts de measure maison (`measure.sh`, `bench.sh`) tombent dans `script_autre` ou, selon leur contenu, dans `build` ou `tests_checks` : leur ventilation interne n'est pas connue.
6. Le temps de téléchargement n'est pas séparé du build ou de l'installation quand il est fait par la commande elle-même (`cargo build` télécharge les crates).
7. Journaux : unités de minutes hétérogènes (lancement-fusion ou temps de session), 36 lignes sure 68 avec un seul total, et ni jetons ni coûts. `ward` et `bench` n'ont aucune ligne.
8. CI : échantillon de runs récents (91), mélange de pushs et de pull requests, réussites et échecs, avec des runs de quelques secondes (par example, une exécution de `minifactory` qui ne dure que 7 s). Les durées de file d'attente des jobs ne sont pas comptées dans les parts. Le classement des étapes à nom libre est heuristique.
9. Aucune de ces sources ne couvre une mission complète avec codeur, reviewer et CI en même temps : on ne peut pas additionner les trois sans hypothèse.

## 8. Instrumentation proposée pour Codebase

Ce qui existe déjà (source : `codebase/docs/observe.md`, `docs/run.md`, `crates/codebase-observe/`, lus le 2026-12-10) :

- `codebase run --json` écrit un document `codebase-run/1` : par tâche, `id`, `state`, `attempts`, `duration_ms`, `waited_ms`, `cache.status` (`hit` : état `ok` avec 0 tentative), par étape de workflow `duration_ms`. Seuls `duration_ms`, `waited_ms` et le titre variant d'un run à l'autre.
- `codebase-observe` ne measure aucun temps : il détecte les fichiers écrits hors des sorties déclarées d'une tâche (`codebase-observe/1`, avec `snapshot_ms`, `diff_ms`, `peak_rss_bytes` pour son propre coût).
- `design/11` prévoit des logs `tracing` avec `--log-format json` (non vérifié dans le code).
- Il n'existe, à ma lecture, ni événement de phase hors tâches (installation d'outils, initialisation du worktree), ni identité d'agent ou de worktree dans le document, ni agrégation entre agents et CI.

Proposition (déduction à partir des sources ci-dessus) :

1. Un événement par phase, un enregistrement JSONL par ligne, schéma versionné `codebase-timing/1`. Champs : `ts_start`, `duration_ms`, `phase` (`worktree_init`, `tool_install`, `deps_install`, `task`, `cache_restore`, `cache_save`, `wait`), `task_key` (clé de contenu de la tâche, la même que cell du cache), `task_id`, `cache` (`hit`, `miss`, `none`), `tool` et `version` pour une installation, `outcome`, et le contexte : `worktree` (empreinte du chemin), `agent` (rôle : codeur, reviewer, CI, humain), `mission`, `run_id`, `host` (local ou CI), `cpu_count`.
2. Les phases d'installation et d'initialisation sont émises par Codebase là où il les orchestre (installation d'outils via ses fournisseurs, `copier`, création de worktree) ; les tâches reprennent `duration_ms` et `cache` de `codebase-run/1`, sans nouveau chrono.
3. Format : JSONL local append-only dans le magasin de Codebase (`$CODEBASE_HOME`), parce que la collective doit marcher sans réseau. Option : export OpenTelemetry (OTLP) en trace, une span par phase, `task_key`, `cache` et `agent` en attributes, pour la CI et les tableaux de bord. JSONL d'abord ; OTLP comme sortie dérivée, pas comme source.
4. Agrégation entre agents et CI : même schéma des deux côtés, la CI téléverse son JSONL en artefact (ou l'ajoute au `--report-md` existent), un agrégateur (`codebase status` ou une commande dédiée) joint par `task_key` et `mission`. Cette jointure par clé de tâche permet de compter le double emploi : la même `task_key` exécutée deux fois (`cache: miss` des deux côtés) est un travail en double mesuré, pas supposé.
5. Les temps de réflexion du modèle et de review ne sont pas des phases de Codebase : ils se lisent dans les transcriptions et les journaux de missions. Il faut y aligner l'identifiant `mission` et `agent`, et ajouter aux journaux de missions les colonnes jetons et coût.
6. Vie privée : durées, clés, noms de phases et d'outils uniquement ; ni arguments de commande, ni contenu, ni chemin absolu.

Coût estimé : non chiffré. Le point d'accroche est le même que `--json` ; les événements hors tâches demandent de passer par les adaptateurs d'installation.

## 9. Verdict sure l'hypothèse « un tiers du temps »

Verdict : non mesurable avec ces données, et sure les morceaux mesurés elle n'est pas confirmée.

- Transcriptions (15 agents de spikes, non représentatifs) : init + installation d'outils + installation de dépendances = 6 % du temps (commands directs) à 17 % (avec les attentes qui semblent viser une installation) ; 24 % au plus en ajoutant les builds. L'hypothèse d'un tiers n'est atteinte dans aucune borne, mais la borne haute vient d'une heuristique, et ces agents installment des outils par construction.
- Journaux de missions : aucune répartition par phase. Le seul chiffre exploitable est la part de review et de correction : 41 % du temps (codeur, review, correction) sure 29 missions de `codebase` à minutes détaillées. Ce n'est pas la mise en place, et c'est un autre découpage que celui de l'hypothèse.
- CI (91 runs) : l'initialisation pèse 18 % du temps de job, l'installation d'outils et de dépendances ensemble 2 %. Le temps de tests et de vérifications, de 68 %, est, dans les six dépôts où un check local existe (`codebase`, `ward`, `minifactory`, `stackforge`, `linear`, `notion`), un contrôle aussi lancé en local. C'est du double emploi au sens de l'hypothèse, mais mesuré côté CI, pas côté agent.
- Le travail en double entre agents (recompilations, mêmes téléchargements) existe : 23 `cargo build` par 7 agents, 15 `cargo clippy` par 4 agents. Mais les transcriptions ne permettent pas de dire si les entrées étaient identiques : il n'y a pas de clé de tâche.

Ce qu'il faudrait mesurer, pour trancher :
1. Des missions réelles (codeur, reviewer) avec le schéma `codebase-timing/1` de la section 8 : durée par phase, `cache hit` ou `miss`, `task_key`, agent, worktree, mission.
2. La durée d'un worktree neuf jusqu'à la première tâche utile (init, outils, dépendances) sure un dépôt réel, à froid et à chaud, sure une machine non partagée.
3. Pour le double emploi : le nombre d'exécutions de la même `task_key` entre local et CI, et entre agents d'une même mission.
4. Dans les journaux de missions : jetons et coût, et une colonne séparant codeur, reviewer, CI et attente.
