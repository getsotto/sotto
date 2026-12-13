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

## Script project tasks

Use `sotto task ls --json` to discover declarations. It returns an array ordered by task name. Each item contains `name`, `description` and `environments`. Discovery works without opening the vault or approval store.

Run `sotto task check <task> --env <environment> --json` to check the declaration, executable and current local approval before attempting execution. It does not open the vault or inspect unlock state. A `ready` result means the approval checks passed. Execution rechecks them and can still fail if the vault is locked or the project changes.

Run `sotto task run <task> --env <environment> --json` for the execution outcome. Both commands emit an object with `task`, `environment`, `status`, `reason` and `exit_code`. Check the process status as well. Argument parser errors can occur before a JSON result is available. The child exit code, when available, appears in `exit_code`. Child output is discarded.

Use `reason` for automated decisions. For example, `approval_required` needs local approval, `environment_not_allowed` means the task declaration disallows that environment, and `locked` means the developer needs to unlock the vault separately.

Through MCP, pass the optional boolean `include_reason: true` to `run_task` to receive a `reason` field on a result whose status is `error`. Existing callers can omit the argument and receive the existing result shape. Task execution outcomes such as `failed` and `timed_out` already have distinct status values.
