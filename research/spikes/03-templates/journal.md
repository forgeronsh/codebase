# Journal des essais (03-templates), 2026-12-10

Machine : Linux 6.18 x86_64, 4 coeurs Xeon 2,3 GHz, partagee (les temps variant d'un facteur 2 selon la charge).
Outils : Copier 9.14.0 (`uv tool install copier==9.14.0`), Python 3.13.18, uv, git. Ancien motor : `codebase 0.0.0`,
build release de /home/user/codebase (rustc 1.93.0, `-j2`, 11 min, CARGO_TARGET_DIR dans ce dossier, supprime ensuite).

1. Template v1.0.0 : 4 questions (project_name avec validator, licence choix, language choix, with_ci bool).
   Exclusions via `_exclude` Jinja. Tache post-generation (`_tasks`). v1.1.0 : SECURITY.md (nouveau),
   CONTRIBUTING.md et README.md modifies, question security_contact avec default Jinja.
2. Piege : `_exclude` s'evalue sure le chemin de DESTINATION (`Cargo.toml`), pas sure la source (`Cargo.toml.jinja`) : mon premier essai
   n'excluait rien.
3. Sans `--trust`, un template qui a des `_tasks` est refuse (exit 0 en CLI, message seulement, pipe masque le code : non verifie isolement).
4. `--defaults` sans response a une question sans default : traceback Python `ValueError: Question "x" is required`, exit 1.
   Response invalid (validator) ou hors `choices` : traceback `ValueError`. Pas de sortie machine.
5. `-a .codebase/copier-cache.yml` : le fichier est ecrit a la racine (`copier-cache.yml`), le dossier est perdu
   (le nom rendu `{{ _copier_conf.answers_file }}.jinja` est aplati). L'update echoue ensuite :
   "cannot obtain old template references from `.codebase/copier-cache.yml`". Un template qui code en dur
   `.codebase/copier-answers.yml.jinja` + `_answers_file: .codebase/copier-answers.yml` fonctionne.
6. `_src_path` est ecrit tel que donne : un chemin relatif reste relatif (a eviter). `_commit` = sortie de `git describe --tags`, pas un sha.
7. Update CLI : repo sale refuse ("Destination repository is dirty"). Conflict inline : marqueurs
   `<<<<<<< before updating` / `=======` / `>>>>>>> after updating`, sans section base. Exit 0 meme avec conflicts. Fichiers `UU` dans git.
   `--conflict rej` : `.rej` contient le patch de la modification LOCALE non appliquee (la version du template est dans le fichier). Exit 0.
8. Fichier supprime localement par l'utilisateur : non recree a l'update meme si le template l'a modifie.
9. Changer une response (licence, language rust -> ts) dans notre template.toml, puis update : applique (LICENSE reecrit,
   Cargo.toml et src/main.rs supprimes car intacts, package.json cree).
10. Update vers la meme version : no-op propre (`files: []`).
11. Chronometrages : voir outputs/bench-result.txt (bench.sh, 5 passages). Passage a vide, machine calme, avant le build :
    copy 0,42-0,55 s, update 1,1-1,6 s, `copier --version` 0,33 s. Machine chargee : voir tableau du rapport.
12. Ancien motor : `new --policy path:... --shape simple --defaults` 64 ms (23 fichiers, source locale). Avec source git
    `git:file://...@v1` : 113-168 ms. Update `--to base@v2 --to ts@v1` : 0,25-0,34 s, 1 conflict, exit 1.
    Piege : sans `--to ts@...`, erreur CBK-0407 car mes tags `v1`/`v2` ne sont pas des releases X.Y.Z.
    Le dossier `conflicts/` du handoff est reste vide dans cet essai (cause non investiguee).
    Politique de test : copie de layers/ et shapes/ dans policy-old-engine/ (git local, tags v1, v2), l'original n'est pas touche.
