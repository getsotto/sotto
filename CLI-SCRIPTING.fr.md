# Utiliser la CLI dans des scripts et interpréter les codes de sortie

Cette référence décrit le comportement actuel de la CLI. La fonction [`Error::exit_code`](crates/cli/src/error.rs) associe chaque erreur de Sotto à un code de sortie. L’analyse des arguments et l’exécution des processus sont gérées dans [`main.rs`](crates/cli/src/main.rs).

## Codes de sortie de Sotto

Pour les commandes que Sotto exécute lui-même, le code de sortie du processus permet de distinguer de grandes catégories d’erreurs. Plusieurs causes peuvent produire le même code. Consultez le diagnostic pour identifier la cause précise.

|Code|Signification|
|----|-------------|
|0|La commande s’est terminée sans erreur. Cela comprend l’affichage de l’aide ou de la version et l’annulation de certaines invites interactives. Les données peuvent donc être restées inchangées.|
|1|Une saisie ou la configuration est invalide, l’identité a déjà été initialisée ou l’opération a été refusée en raison d’un quota ou d’une restriction d’accès à une fonctionnalité.|
|2|La commande est mal utilisée ou il manque un argument obligatoire. Dans une session non interactive, lancer `sotto` sans argument renvoie aussi 2 et affiche l’aide sur la sortie d’erreur standard (stderr).|
|3|Le fichier de configuration du projet (`sotto.toml`) est introuvable, ou le projet, l’environnement ou le secret demandé est introuvable.|
|4|Le coffre est verrouillé, aucune identité n’a été configurée ou une opération cryptographique a échoué.|
|5|Erreur de stockage, d’entrée/sortie, de trousseau du système, de réseau, de transport ou de serveur. Ce code peut aussi signaler une action interdite, une ancienne réponse de connexion incompatible avec la CLI ou l’indisponibilité d’une fonctionnalité facultative du serveur.|
|6|Des modifications concurrentes ont provoqué un conflit.|
|7|L’opération exige de remplir les conditions d’accès à Sotto Cloud ou le serveur a limité la fréquence des requêtes.|

Les erreurs d’utilisation détectées lors de l’analyse des arguments renvoient normalement 2. Une demande explicite avec `--help` ou `--version` renvoie 0. Dans un script où la saisie interactive est indisponible, vous devez fournir les arguments que la commande vous inviterait normalement à choisir.

Le gestionnaire principal de la CLI écrit les erreurs d’exécution sur stderr sous la forme `error: <diagnostic>`. L’analyseur d’arguments écrit aussi les erreurs d’utilisation sur stderr. Une demande explicite d’aide ou de version écrit le résultat sur la sortie standard (stdout). Des avertissements et des messages de progression peuvent apparaître sur stderr même si la commande réussit.

Conservez les diagnostics pour identifier les erreurs qui partagent un même code. Leur formulation peut évoluer : évitez de fonder la logique d’un script sur le texte du message. Si une commande propose `--json`, utilisez cette option pour obtenir la sortie structurée documentée et vérifiez aussi le code de sortie du processus.

## Enregistrer immédiatement le code de sortie

Cet exemple pour un shell POSIX liste les métadonnées des environnements et ignore stdout. Il ne demande aucune valeur de secret et n’active pas la sortie en clair. Il suppose qu’un projet Sotto existe déjà et que vous disposez de l’accès local habituellement requis par la commande.

```sh
if sotto env ls --json >/dev/null; then
    status=0
else
    status=$?
fi

case "$status" in
    0) printf '%s\n' 'Environment list is available.' ;;
    2) printf '%s\n' 'Check command usage and required arguments.' >&2 ;;
    3) printf '%s\n' 'Check the project directory and selected resources.' >&2 ;;
    4) printf '%s\n' 'Check identity/unlock state and the diagnostic.' >&2 ;;
    5|7) printf '%s\n' 'Inspect the diagnostic before choosing recovery.' >&2 ;;
    *) printf 'Sotto exited with status %s.\n' "$status" >&2 ;;
esac

exit "$status"
```

Enregistrez `$?` avant de lancer une autre commande, car celle-ci en remplacera la valeur. La forme `if` permet aussi de traiter un échec lorsque le script utilise `set -e`. Évitez `if ! sotto ...; then status=$?; fi` : dans cette branche, `$?` contient le résultat de la négation et le code de sortie de la commande d’origine est perdu.

Un code de sortie de 5 ou de 7 ne suffit pas à justifier une nouvelle tentative automatique. Le code 5 couvre les erreurs de permissions et de stockage local ainsi que les erreurs de transport. Le code 7 peut aussi indiquer que les conditions d’accès au service ne sont pas remplies. Décidez de la suite en fonction de l’opération et du diagnostic. Si de nouvelles tentatives sont appropriées, définissez-en explicitement les règles.

## Analyser le JSON après avoir vérifié le code de sortie de Sotto

`sotto env ls --json` écrit un tableau de métadonnées des environnements sur la sortie standard. Chaque entrée contient un champ texte `name` et un champ booléen `active`. Une liste vide est représentée par `[]`. La liste ne contient aucune valeur secrète.

Ce script shell POSIX utilise `jq` pour afficher les noms des environnements. Il laisse visible la sortie d’erreur standard de Sotto et ne lance l’analyseur que si Sotto réussit.

```sh
if metadata=$(sotto env ls --json); then
    printf '%s\n' "$metadata" | jq -r '.[].name'
else
    status=$?
    printf 'sotto env ls failed (exit %s).\n' "$status" >&2 || :
    exit "$status"
fi
```

- **Exemple simulé de réussite (code de sortie 0).** Sotto renvoie `[{"active":true,"name":"dev"},{"active":false,"name":"staging"}]`. Le script affiche `dev` et `staging` sur deux lignes distinctes.
- **Exemple simulé d’échec (code de sortie 3).** Sotto signale l’absence de configuration du projet sur la sortie d’erreur standard. Le script affiche `sotto env ls failed (exit 3).` sur la sortie d’erreur standard et se termine avec le code 3 sans appeler `jq`.

Dans un shell POSIX, un pipeline reliant directement Sotto à `jq` renvoie le code de sortie de la dernière commande. Vérifier d’abord le code de sortie de l’affectation permet de conserver le code d’échec de Sotto. Si Sotto réussit, le code de sortie de l’analyseur devient celui du script.

## Sortie du terminal sans mise en forme

Utilisez `sotto --plain env ls` pour désactiver les couleurs et les éléments décoratifs pour une seule commande. Pour appliquer ce réglage à toutes les commandes Sotto dans un shell, attribuez une valeur non vide à `NO_COLOR` avec `export NO_COLOR=1`. La mise en forme est également désactivée automatiquement lorsque la sortie standard passe par un tube. Consultez les [thèmes de sortie](README.md#output-themes) pour en savoir plus sur la mise en forme.

## `sotto run` et le programme lancé

La commande `sotto run -- <command> [args...]` prépare l’environnement contenant les secrets, puis lance le programme demandé. Les erreurs de configuration, de déverrouillage, de préparation de l’environnement ou de lancement suivent la correspondance de Sotto décrite ci-dessus. Par exemple, une erreur d’entrée/sortie au lancement du programme renvoie 5.

Une fois le programme lancé, c’est sa façon de se terminer qui détermine le résultat :

- **Unix :** Sotto remplace son propre processus par le programme à l’aide de `exec`. Le code de sortie et le comportement du programme face aux signaux sont ainsi conservés. Si `exec` échoue, Sotto signale l’erreur de lancement. Lorsqu’un signal met fin au programme, sa représentation numérique dépend du shell ou de l’API de gestion des processus qui observe la fin du processus.
- **Autres plateformes :** Sotto lance le programme, attend qu’il se termine et renvoie son code de sortie numérique. Si l’API de gestion des processus ne fournit aucun code numérique, l’implémentation actuelle renvoie 1. Une erreur d’entrée/sortie lors de la création du processus ou de l’attente de sa fin est signalée comme une erreur de Sotto.

Par exemple, dans un projet configuré auquel vous avez accès, sur un système disposant de `sh` :

```sh
sotto run -- sh -c 'exit 42'
```

Si le lancement réussit, 42 est le code de sortie du programme. Il ne correspond à aucune catégorie d’erreur de Sotto. Un programme peut aussi renvoyer un code entre 1 et 7 pour ses propres raisons. Le nombre seul ne permet pas de savoir si Sotto a échoué avant le lancement ou si le programme a renvoyé ce code. Tenez-en compte lorsque vous traitez les erreurs dans vos scripts de compilation et vos tâches de CI.

## Scriptifier les tâches du projet

Après avoir récupéré une copie de travail du projet Sotto et installé l’interface en ligne de commande, validez le manifeste dans votre pipeline d’intégration continue depuis la racine du projet.

```sh
sotto task validate
```

La validation échoue si la syntaxe TOML est incorrecte, si la version n’est pas prise en charge, si des champs sont inconnus, si des valeurs sont manquantes ou invalides, si des noms de tâches ou d’environnements sont en double, ou si des règles ne sont pas respectées. Si le manifeste est valide, la commande se termine avec le code 0. La vérification n’ouvre ni le coffre-fort ni le magasin des approbations.

<a id="task-discovery-json"></a>

Exécutez `sotto task ls --json` pour lister les tâches déclarées. La commande renvoie un tableau trié par nom de tâche. Chaque élément contient `name` (le nom de la tâche), `description` (ce qu’elle fait) et `environments` (les environnements autorisés, dans leur ordre de déclaration). La commande n’ouvre ni le coffre-fort ni le magasin des approbations.

```console
$ sotto task ls --json
[{"description":"Build the documentation","environments":["dev","staging"],"name":"build-docs"},{"description":"Run the test suite","environments":["dev"],"name":"test"}]
```

### Vérifier si une tâche peut s’exécuter

La commande `sotto task check` vérifie la déclaration, l’exécutable et l’approbation locale. Elle n’ouvre pas le coffre-fort et ne consomme aucune approbation. Seules les approbations en mode `session` nécessitent l’identifiant de déverrouillage actuel. Même avec un résultat `ready`, aucun processus enfant ne démarre, donc `exit_code` vaut null. L’exécution répète les vérifications et peut encore échouer si le coffre-fort est verrouillé ou si le projet a changé.

**Approbation en cours de validité pour `test` dans `dev` · statut du processus 0**

```console
$ sotto task check test --env dev --json
{"environment":"dev","exit_code":null,"reason":null,"status":"ready","task":"test"}
```

**Tâche `missing` non déclarée · statut du processus 3**

```console
$ sotto task check missing --env dev --json
{"environment":"dev","exit_code":null,"reason":"task_not_found","status":"blocked","task":"missing"}
```

**`prod` exclu par la déclaration de la tâche · statut du processus 1**

```console
$ sotto task check test --env prod --json
{"environment":"prod","exit_code":null,"reason":"environment_not_allowed","status":"blocked","task":"test"}
```

**Option obligatoire `--env` omise · statut du processus 2**

```console
$ sotto task check test --json
{"environment":null,"exit_code":null,"reason":"environment_required","status":"blocked","task":"test"}
```

Avant de réessayer, repérez la tâche dans `sotto task ls --json` et choisissez l’un de ses environnements dans `environments`.

**Approbation en mode `always-ask` pour `test` dans `dev` · statut du processus 1**

```console
$ sotto task check test --env dev --json
{"environment":"dev","exit_code":null,"reason":"approval_required","status":"blocked","task":"test"}
```

Si vous obtenez `approval_required`, vérifiez le mode d’approbation avec `sotto task show test`. Une approbation locale manquante peut produire la même réponse que `always-ask`.

Avec `always-ask`, `sotto task run test --env dev --json` donne le même résultat sans demander de confirmation. `sotto task approve` refuse les tâches en mode `always-ask`. Les autres modes exigent une approbation locale en cours de validité.

Arrêtez l’automatisation au moment de passer le relais. Une personne exécute la commande ci-dessous dans un terminal local interactif, sans `--json`, examine la demande et décide de l’approuver ou non. Utilisez cette première commande uniquement pour une requête sans identifiant de session.

```sh
sotto task run test --env dev
```

Pour une requête limitée par `sotto mcp --session <id>`, conservez le même identifiant de session. Attribuez cet identifiant à `session_id` dans le terminal local avant d’exécuter cette commande.

```sh
sotto task run test --env dev --session "$session_id"
```

Si le résultat est `approval_unavailable`, vérifiez l’approbation de la tâche et la session avant de réessayer avec le même identifiant.

### Lire les résultats JSON des tâches

Exécutez `sotto task run <task> --env <environment> --json` pour obtenir le résultat de l’exécution. Les deux commandes en mode JSON exigent `--env` et renvoient les cinq champs présentés ci-dessus. Vérifiez le statut du processus Sotto et utilisez `reason` pour les décisions automatisées. La raison `locked` indique que la personne chargée du développement doit déverrouiller le coffre-fort séparément. Les diagnostics sont écrits sur la sortie d’erreur. Des erreurs d’analyse des arguments peuvent survenir avant qu’un résultat JSON soit disponible.

Le champ JSON `exit_code` indique le code de sortie du programme enfant lorsqu’il est disponible. En mode JSON, la sortie du processus enfant est ignorée.

### Interpréter les résultats d’exécution des tâches

Après les vérifications préalables, consultez `status` pour savoir ce qui s’est passé. Par exemple, cette tâche `verify` approuvée a dépassé le délai d’une seconde qui lui était imparti. Sotto s’est terminé avec le code de sortie 1.

```console
$ sotto task run verify --env dev --json
{"environment":"dev","exit_code":null,"reason":"timed_out","status":"timed_out","task":"verify"}
```

Dans un deuxième scénario de test, l’exécutable approuvé était présent, mais son interpréteur était absent. Sotto n’a pas pu démarrer le processus enfant et s’est de nouveau terminé avec le code de sortie 1.

```console
$ sotto task run verify --env dev --json
{"environment":"dev","exit_code":null,"reason":"could_not_start","status":"could_not_start","task":"verify"}
```

Si le processus enfant se termine avec le code de sortie 17, le résultat contient `status: failed` et `exit_code: 17`. Le processus Sotto se termine tout de même avec le code de sortie 1. Avec `wait_failed`, le processus enfant a démarré, mais Sotto n’a pas pu déterminer comment il s’est terminé. Vérifiez les éventuels effets de bord avant de réessayer. La CLI indique `wait_failed` dans les champs `status` et `reason`, avec la valeur nulle dans `exit_code`.

Appuyer sur Ctrl+C pendant une exécution en ligne de commande peut donner le statut `cancelled`. Cela signifie que le moteur d’exécution a reçu une demande d’annulation. La CLI se termine avec le code de sortie 1 et indique `cancelled` dans les champs `status` et `reason`, avec la valeur nulle dans `exit_code`.

MCP n’envoie pas de réponse lorsqu’il annule une requête en cours. Si le moteur d’exécution a enregistré l’annulation, `sotto task history --source mcp --json` l’affiche. Voici quelques champs issus d’une exécution de test.

```json
{"task_name":"slow","environment":"dev","source":"mcp","status":"cancelled","exit_code":null}
```

Si l’attente de la fin du processus échoue, MCP renvoie `isError: true` et un objet `structuredContent` contenant `status: wait_failed`, une valeur nulle pour `exit_code` et un résumé. Si le résultat est enregistré dans l’historique des tâches, il y figure également sous le statut `wait_failed`.

Avec MCP, transmettez le booléen facultatif `include_reason: true` à `run_task` pour recevoir un champ `reason` dans un résultat dont le statut est `error`. Les appels existants peuvent omettre cet argument et continuer à recevoir le format de résultat actuel. Les résultats d’exécution tels que `failed` et `timed_out` ont déjà des valeurs de statut distinctes.

### Consulter l’historique des tâches

Exécutez `sotto task history --json` dans une copie de travail du projet pour consulter les dernières exécutions locales. Dans cet exemple, les deux exécutions synthétiques se sont terminées à la même milliseconde.

```json
[
  {
    "id": 2,
    "finished_at_ms": 1704067200123,
    "task_name": "build",
    "environment": "dev",
    "status": "timed_out",
    "exit_code": null,
    "duration_ms": 1000,
    "source": "cli",
    "session_id": null
  },
  {
    "id": 1,
    "finished_at_ms": 1704067200123,
    "task_name": "test",
    "environment": "dev",
    "status": "completed",
    "exit_code": 0,
    "duration_ms": 100,
    "source": "mcp",
    "session_id": "123e4567-e89b-42d3-a456-426614174000"
  }
]
```

`finished_at_ms` indique le nombre de millisecondes écoulées depuis l’époque Unix. Les exécutions sont triées par date de fin, de la plus récente à la plus ancienne. Si les horodatages sont identiques, l’enregistrement dont l’`id` est le plus élevé apparaît en premier. `duration_ms` indique le temps écoulé en millisecondes. Une valeur nulle pour `exit_code` signifie qu’aucun code de sortie du processus enfant n’était disponible. Consultez `status` pour connaître le résultat.

```sh
sotto task history test --json
sotto task history --source cli --json
sotto task history --source mcp --json
sotto task history --limit 5 --json
```

La première commande sélectionne la tâche nommée `test`. Les deux suivantes sélectionnent respectivement les exécutions lancées depuis la CLI et via MCP. Les enregistrements plus anciens dont le champ `source` est nul ne correspondent à aucun des deux filtres. `session_id` identifie la session épinglée. Ce champ est nul pour les exécutions sans session épinglée et les enregistrements plus anciens dépourvus de métadonnées de session.

Les filtres s’appliquent avant la limite. Par défaut, la commande renvoie jusqu’à 20 exécutions. `--limit` accepte les valeurs de 1 à 1 000. Si six exécutions correspondent aux filtres, la dernière commande renvoie les cinq plus récentes et omet la plus ancienne. En l’absence de correspondance, la sortie JSON est `[]`.

## Générer un modèle pour un service

Supposons que l’environnement de préproduction contienne `WEB_PORT`, `WEB_ORIGIN` et `WORKER_QUEUE`. Dans un projet déverrouillé, utilisez un nouveau fichier pour le service web, car le shell vide un fichier existant même si Sotto échoue.

```sh
sotto env template --env staging --prefix WEB_ > .env.web.example
```

Sotto écrit les noms correspondants par ordre alphabétique sans lire leurs valeurs.

```dotenv
WEB_ORIGIN=
WEB_PORT=
```

Le préfixe est interprété littéralement et la casse est prise en compte. Seuls les noms correspondants doivent être des clés dotenv valides. Un préfixe vide provoque une erreur. Si aucun nom ne correspond au préfixe, la commande réussit et produit un fichier vide. Si votre service exige au moins un nom, vérifiez le code de sortie et la taille du fichier avant d’utiliser le modèle.

## Vérifier un modèle avec un token machine

`sotto check` compare un modèle dotenv avec votre environnement local. Sur un runner de CI ou de déploiement qui ne dispose que d'un token machine, ajoutez `--machine` pour comparer le modèle avec l'environnement du token :

```sh
sotto check --machine .env.example --json
sotto check --machine --stdin --json < .env.example
```

Définissez à la fois `SOTTO_TOKEN` et `SOTTO_SERVER`. Une connexion enregistrée et le serveur hébergé par défaut ne sont jamais utilisés. Le token fixe l'environnement, donc `--env` est refusé. Sans `--machine`, `sotto check` vérifie l'environnement local, même lorsque `SOTTO_TOKEN` est défini. Les versions jusqu'à la 0.15.0 incluse n'ont pas `--machine`.

Dans GitHub Actions, [Sotto Check](https://github.com/getsotto/sotto-action/tree/v1.2.0/check) v1.2.0 utilise la CLI v0.16.0. Une comparaison valide fournit uniquement `missing-count`. Un nombre positif fait échouer l’étape. En cas d’erreur opérationnelle, l’étape échoue sans fournir de nombre.

Lisez le rapport sur stdout en même temps que le code de sortie :

|Sortie standard|Code de sortie|Signification|
|---------------|--------------|-------------|
|`{"missing":[]}`|0|Tous les noms requis sont présents.|
|`{"missing":["API_KEY"]}`|1|Les noms indiqués sont absents.|
|Vide|Différent de 0|La comparaison n'a pas eu lieu.|

Un token refusé ou un modèle mal formé se termine également par 1. Ne concluez à une configuration manquante que si stdout contient un rapport. Le diagnostic va sur stderr.

Seuls les noms sont comparés. Les valeurs des secrets ne sont pas déchiffrées, les entrées supplémentaires sont ignorées et une vérification réussie ne dit rien sur l'exactitude ou l'actualité d'une valeur. Un token proche de l'expiration affiche un avertissement sur stderr sans changer le code de sortie.

## Read Sotto Access workflow records

Specify the Sotto organisation ID on every Access command. The CLI discovers the registered Access origin from your configured Sotto issuer. Use `--server https://sotto.example.org` after `sotto access` to select a different issuer. Each invocation opens browser consent for a short-lived read-only token. The token stays in memory for that invocation. These commands do not require a local vault.

```sh
sotto access --org team-a environments
sotto access --org team-a my-requests --json
sotto access --org team-b my-requests --completed
sotto access --org team-b reviews --awaiting-grant
sotto access --org team-a show 8b0af01f-a026-46cf-a6c1-38353bd93fb0
```

With `--json`, lists return `items` and `nextCursor`. Environment fields are `id` and `label`. My requests includes `id`, `label`, `environment`, `state` and `submittedAt`. Reviews includes `id`, `label`, `requester`, `submittedAt` and nullable `approvedAt` in each item, plus the page-level `reviewAllowed` flag. `show` returns `id`, `organisation`, `environment`, `label`, `state` and `link`. Reasons and decline notes are excluded from CLI output. Copy a non-null cursor into the same list command with `--cursor`, even when `items` is empty.

Exit status 0 denotes success, including an empty page. Invalid input such as a non-HTTPS issuer origin uses 1. Command syntax errors use 2, and a missing or inaccessible request uses 3. Transport failure, expired authorisation, permission denial or an unsupported deployment use 5. Rate limiting uses 7. Diagnostics go to stderr. If the browser does not open, open the local consent file listed on stderr while the CLI is waiting. If discovery is unavailable, open Sotto in your browser and launch Access from the organisation page where configured. If the API version is unavailable, the CLI prints the registered Access catalogue link.

## Take Sotto Access workflow actions interactively

Use the exact environment ID from `sotto access --org team-a environments` to submit a request. Use the request ID from `my-requests` or `reviews` to withdraw, approve or decline. Action commands require a terminal and a deployment that enables workflow actions. The CLI reads the current record with read consent and asks you to confirm the organisation, environment, request and action. Confirming opens separate browser consent for write access. Enter any reason or decline note at the terminal prompt.

```bash
sotto access --org team-a request <environment-id>
sotto access --org team-a withdraw <request-id>
sotto access --org team-a approve <request-id>
sotto access --org team-a decline <request-id>
```

Approval records the decision. An environment key holder grants access separately in Sotto. If Access reports that the request changed, refresh it before deciding again. If a response is lost, the CLI retries with the same operation identifier and payload. If the result remains uncertain or the CLI is interrupted, check the request history or My requests in Access before trying again.
