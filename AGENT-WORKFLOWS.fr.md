# Utiliser les tâches du projet avec un agent local

Sotto permet à un agent de programmation local d’accéder aux tâches déclarées par le projet via un serveur MCP qui communique sur l’entrée et la sortie standard. L’agent peut consulter les noms des tâches et demander l’exécution d’une tâche approuvée. Il ne peut fournir ni commande, ni arguments, ni noms ou valeurs de secrets. Ce guide décrit le fonctionnement actuel de la CLI. Si une commande manque, consultez `sotto --help` pour vérifier quelles commandes votre version de Sotto prend en charge.

Try the [disposable reference project](examples/agent-onboarding/README.md) with synthetic data in a separate OS user or disposable VM before connecting a project with real credentials. Sotto shares OS keychain credentials across data directories within the same credential store. The reusable [Sotto agent skill](skills/sotto-agent-tasks/SKILL.md) guides task discovery and execution.

Pour évaluer du texte dans un environnement isolé, consultez le [courtier de modèles local](MODEL-BROKER.md).

## Limites de sécurité

Approuver une tâche, c’est autoriser le code actuel du projet à s’exécuter avec les secrets en clair d’un environnement Sotto précis. La tâche peut lire ces secrets, les transmettre, les afficher, les transformer ou les divulguer par d’autres moyens. Sotto n’isole pas les tâches dans un bac à sable. N’approuvez une tâche que si vous faites confiance à la copie de travail du projet, à son code et à ses dépendances.

Sotto conserve les approbations dans les données locales de l’utilisateur, en dehors de la copie de travail du projet. Chaque approbation porte sur un projet, une déclaration de tâche, le chemin de l’exécutable et un environnement précis. Si vous modifiez un champ qui influe sur l’exécution ou si le chemin de l’exécutable change, vous devez approuver la tâche à nouveau. Le fichier de tâches du dépôt indique quelles tâches l’agent peut demander. Sa seule présence ne donne pas accès aux secrets.

Le processus qui exécute la tâche reçoit les secrets de l’environnement choisi sous forme de variables d’environnement. Sotto ignore la sortie standard et la sortie d’erreur de la tâche et produit son propre compte rendu. Ce mécanisme ne masque pas les secrets : le code du projet peut toujours les divulguer par d’autres moyens. Ne consignez jamais de valeurs secrètes dans le fichier de tâches ni dans la base de données des approbations.

## Déclarer une tâche

Si le répertoire ne contient pas encore de projet Sotto, exécutez d’abord `sotto init`. Créez le fichier `sotto.tasks.toml` à la racine du projet. Dans cet exemple, la tâche permet d’exécuter le script `npm test` existant du projet dans l’environnement `dev`.

```toml
version = 1

[[task]]
name = "test"
description = "Run the project test suite"
executable = "npm"
args = ["test"]
environments = ["dev"]
timeout_seconds = 600
```

Le fichier utilise le format TOML et contient `version = 1` ainsi qu’une ou plusieurs entrées `[[task]]`. Chaque tâche possède un nom unique en minuscules, une description, un exécutable fixe, une liste ordonnée d’arguments (`args`) et au moins un environnement autorisé (`environments`). Le champ facultatif `working_directory` accepte un chemin absolu ou relatif à la racine du projet Sotto. Par défaut, la tâche s’exécute à la racine du projet. Le champ facultatif `timeout_seconds` accepte une valeur comprise entre 1 et 3600. Si vous l’omettez, la tâche peut durer jusqu’à 600 secondes. La validation rejette les champs inconnus et les déclarations incorrectes. Veillez à ce que les commandes et les arguments soient visibles lors de la revue de code. Ne placez aucun secret dans ce fichier.

La version 1 transmet tous les secrets et hérite de l’environnement du processus parent. Pour limiter l’accès, utilisez `version = 2` et ajoutez une table `[task.permissions]` à chaque tâche. Indiquez les noms réels des secrets, jamais leurs valeurs. Ces noms sont visibles dans le dépôt. Utilisez `secrets = []` pour ne transmettre aucun secret. Les secrets manquants ou inutilisables bloquent l’exécution. Le coffre doit rester déverrouillé.

```toml
[task.permissions]
secrets = ["TEST_DATABASE_URL"]
inherit_environment = false
```

La version 2 efface par défaut les variables héritées. Vérifiez le fonctionnement sans vos paramètres habituels de `PATH` et de répertoire personnel. Utilisez `inherit_environment = true` uniquement si la tâche peut recevoir les autres variables du parent, qui peuvent contenir des identifiants. Sotto retire ses propres variables d’authentification dans les deux versions. Vérifiez et approuvez à nouveau après toute modification des autorisations.

Validez la déclaration avant de l’approuver.

```sh
sotto task validate
```

Affichez la liste des tâches déclarées dans le projet.

```sh
sotto task ls
sotto task ls --json
```

Le tableau JSON est trié par nom de tâche. Chaque élément contient le nom de la tâche (`name`), sa description (`description`) et les environnements autorisés (`environments`) dans leur ordre de déclaration. Consultez [Scripts en ligne de commande](CLI-SCRIPTING.fr.md#task-discovery-json) pour voir la commande et un exemple de sortie.

## Approuver et exécuter une tâche en ligne de commande

Dans la version 2, définissez `approval` dans `[task.permissions]`. La valeur par défaut `persistent` conserve le comportement de la version 1. Avec `once`, les vérifications et les échecs de préparation des secrets préservent l’approbation. Une seule exécution la consomme avant le lancement, même si le processus ne démarre pas. Avec `session`, déverrouillez le coffre avant d’approuver. Le verrouillage du coffre ou l’expiration de la session met fin à celle-ci et invalide ses approbations. Relancer `sotto unlock` pendant une session valide ne modifie ni son échéance ni ses approbations. Si votre session utilise l’ancien format, exécutez `sotto lock` puis `sotto unlock` avant d’approuver. Les entrées expirées peuvent rester visibles.

Avec `always-ask`, exécutez la tâche dans un terminal interactif avec `sotto task run` sans `--json`. Vérifiez la commande à chaque fois. Ce mode ne conserve aucune approbation et bloque MCP et les exécutions non interactives. L’exemple suivant concerne les autres modes.

Si une requête MCP est limitée par `sotto mcp --session <id>` et nécessite une approbation interactive, utilisez le même ID pour le relais. Exécutez `sotto task run <task> --env <environment> --session <id>` dans un terminal interactif, sans `--json`. N’omettez jamais l’ID. Si le résultat est `approval_unavailable`, vérifiez l’approbation de la tâche et la session avant de réessayer avec ce même ID.

L’approbation se fait localement, dans un terminal interactif. Sotto affiche l’identité du projet, le chemin de l’exécutable, chaque argument, le répertoire de travail, l’environnement et la durée maximale d’exécution, puis vous demande confirmation. Vérifiez ces informations et lisez l’avertissement de sécurité avant d’accepter.

```sh
sotto unlock
sotto task approve test --env dev
```

Exécutez la tâche dans la même session. Si elle a pris fin, déverrouillez à nouveau le coffre et renouvelez toute approbation de session avant de lancer la tâche.

```sh
sotto task run test --env dev
```

L’environnement choisi doit figurer dans la déclaration de la tâche. La CLI affiche un état et un résumé produits par Sotto et ne transmet pas la sortie du processus enfant. Elle signale un échec si le code de sortie est différent de zéro, si la tâche dépasse la durée maximale, si elle est annulée ou si elle ne démarre pas.

Depuis le répertoire du projet, vous pouvez consulter et révoquer les approbations locales.

```sh
sotto task approvals
sotto task approvals --env dev
sotto task approvals --json
sotto task approvals --json --env staging
sotto task revoke test --env dev
```

L’option `--json` affiche un tableau des approbations enregistrées avec les champs `task` et `environment`. En l’absence de correspondance, elle affiche `[]`. Sans `--env`, la liste couvre tous les environnements enregistrés pour ce projet, y compris ceux qui ne sont pas configurés par défaut. La sortie standard contient uniquement du JSON. Les diagnostics sont écrits sur la sortie d’erreur. Les enregistrements se rapportent à l’identifiant du projet et au chemin canonique de sa racine. Ils sont triés par nom de tâche, puis par environnement. La présence d’une approbation dans la liste ne garantit pas que la tâche puisse s’exécuter à cet instant.

Dans cet exemple, le projet compte trois approbations enregistrées réparties entre deux environnements.

```sh
sotto task approvals --json
```

```json
[
  {"environment": "production", "task": "deploy"},
  {"environment": "staging", "task": "deploy"},
  {"environment": "staging", "task": "deploy-preview"}
]
```

En filtrant sur l’environnement de préproduction, on obtient les deux tâches approuvées pour cet environnement.

```sh
sotto task approvals --json --env staging
```

```json
[
  {"environment": "staging", "task": "deploy"},
  {"environment": "staging", "task": "deploy-preview"}
]
```

Révoquer une approbation empêche toute nouvelle exécution de la tâche dans cet environnement depuis la CLI ou via MCP, jusqu’à une nouvelle approbation. Modifier la déclaration de la tâche ou changer l’exécutable qu’elle désigne invalide également l’ancienne approbation.

## Connecter un hôte MCP

Check that `sotto task --help` and `sotto mcp --help` work in a terminal. Use the absolute path to the Sotto binary, the absolute project root and local stdio. The server must run on the machine that holds the Sotto store. When testing the disposable example, give the server the same absolute `SOTTO_DATA_DIR` as the setup terminal. With a normal default store, omit the `SOTTO_DATA_DIR` override.

Keep configuration local and review it before granting host or workspace trust. Host trust and host tool confirmations are separate from Sotto's task approvals. Use ordinary host permission settings and keep passwords, tokens and secret values out of the config.

### Codex CLI

Put this entry in the project’s `.codex/config.toml` after reviewing the project and trusting it in Codex. Replace the three paths with your own. Start or restart Codex in the project root and use `/mcp` to check the connection.

```toml
[mcp_servers.sotto]
command = "/absolute/path/to/sotto"
args = ["mcp"]
cwd = "/absolute/path/to/project"

[mcp_servers.sotto.env]
SOTTO_DATA_DIR = "/absolute/path/to/disposable-data"
```

See the [Codex configuration reference](https://developers.openai.com/codex/config-reference) for the stdio fields and the [Codex MCP guide](https://developers.openai.com/codex/mcp) for configuration and discovery.

### Claude Code

From the project root, add a local-scoped server and restart the session there. Local scope uses the project directory as the server's working directory. Use `/mcp` in the session to check the connection.

```sh
claude mcp add --scope local --transport stdio sotto --env "SOTTO_DATA_DIR=/absolute/path/to/disposable-data" -- "/absolute/path/to/sotto" mcp
```

For the default store, omit the `--env` option and its argument. To remove the demo entry, run `claude mcp remove sotto --scope local` from the demo project. See the [Claude Code MCP guide](https://code.claude.com/docs/en/mcp).

### VS Code

Open the Sotto project root as a local, single-folder workspace. Add the entry to `.vscode/mcp.json`, replacing the executable and data paths. Use **MCP: List Servers** to start or restart the server and check its status.

```json
{
  "servers": {
    "sotto": {
      "type": "stdio",
      "command": "/absolute/path/to/sotto",
      "args": ["mcp"],
      "cwd": "${workspaceFolder}",
      "env": {
        "SOTTO_DATA_DIR": "/absolute/path/to/disposable-data"
      }
    }
  }
}
```

For the default store, omit the `env` object. In JSON, escape Windows backslashes as `\\`, or use forward slashes in paths. See the [VS Code MCP configuration reference](https://code.visualstudio.com/docs/agents/reference/mcp-configuration) and [server management guide](https://code.visualstudio.com/docs/agents/run/manage-mcp-servers).

### Check discovery and use the skill

Demandez à l’agent de lister les tâches Sotto. Avant de demander une tâche approuvée, exécutez `sotto unlock` dans un autre terminal avec le même stockage local. Le serveur ne lit aucun mot de passe dans le flux d’entrée MCP. La liste reste accessible lorsque la session est verrouillée. Si la session est verrouillée ou a expiré, l’exécution échoue et indique comment la déverrouiller.

To use the [skill](skills/sotto-agent-tasks/SKILL.md), copy its directory into `.agents/skills/` at the Codex project root or `.claude/skills/` at the Claude Code project root and start a fresh session. With another host, load `SKILL.md` as task instructions if the host supports that. The skill assumes MCP is already connected. For example, ask it to list the tasks, then ask it to run `check-fixture` in `dev` if you are working through the synthetic example.

Sotto propose deux outils.

- `list_tasks` renvoie les noms des tâches déclarées, leur description et leurs environnements autorisés. Cet outil ne révèle ni l’état des approbations, ni les noms ou les valeurs des secrets.
- `run_task` accepte une tâche déclarée (`task`) et un environnement autorisé (`environment`). Il n’accepte ni commande, ni arguments, ni valeurs secrètes. En cas de succès, la réponse contient les champs `task`, `environment`, `status`, `exit_code` et un résumé produit par Sotto dans le champ `summary`. La sortie du processus enfant est ignorée. Si le schéma propose le booléen facultatif `include_reason`, passez `true` pour recevoir un code stable dans `reason` en cas de `status: "error"`. Par exemple, `approval_required` indique que la tâche nécessite une approbation locale ou une confirmation interactive. `environment_not_allowed` indique que la déclaration de la tâche n’autorise pas cet environnement. Sans cette option, les champs de réponse restent inchangés.

Le serveur utilise l’entrée et la sortie standard pour les messages du protocole MCP. Évitez de le démarrer au moyen d’un lanceur qui écrit ses propres messages sur la sortie standard. Pour arrêter le serveur, appuyez sur Ctrl+C ou arrêtez l’hôte. Sotto annule les tâches en cours et attend leur arrêt avant de quitter.

## Dépannage

- **Projet Sotto introuvable.** Exécutez la commande depuis le répertoire du projet ou l’un de ses sous-répertoires. Vérifiez que `sotto init` a créé la configuration du projet.
- **Fichier de tâches absent ou incorrect.** Créez ou corrigez `sotto.tasks.toml`, puis exécutez `sotto task validate` ou `sotto task ls`. Sotto rejette les champs inconnus, les noms en double et les versions de fichier non prises en charge.
- **Consulter les déclarations et les approbations.** La commande `sotto task ls` affiche les tâches déclarées dans `sotto.tasks.toml`. La commande `sotto task approvals` indique lesquelles ont été approuvées localement par le développeur et pour quels environnements.
- **Environnement non autorisé.** Ajoutez l’environnement à la liste `environments` de la tâche, vérifiez la modification et approuvez à nouveau la tâche pour cet environnement.
- **Aucune approbation en cours de validité.** En mode `always-ask`, utilisez `sotto task run` sans `--json` dans un terminal interactif. Pour les autres modes, vérifiez la commande affichée et exécutez `sotto task approve <name> --env <environment>` dans un terminal interactif. Si la déclaration ou le chemin de l’exécutable change, une nouvelle approbation est nécessaire.
- **Coffre verrouillé ou session expirée.** Exécutez `sotto unlock` dans un autre terminal et réessayez. MCP ne peut pas demander le mot de passe sur le canal du protocole.
- **Aucun terminal pour la commande d’approbation.** Exécutez la commande directement dans un terminal interactif. Sotto ne crée pas d’approbation à partir d’une commande non interactive ou d’une requête MCP.
- **Durée maximale dépassée.** La limite par défaut est de 600 secondes et peut aller jusqu’à 3600 secondes. Si la tâche nécessite une autre limite, modifiez `timeout_seconds` dans sa déclaration, vérifiez la modification et approuvez-la à nouveau.
- **L’hôte MCP ne trouve pas le projet ou l’exécutable.** Utilisez la racine du projet comme répertoire de travail de l’hôte. Si vous indiquez uniquement un nom d’exécutable, par exemple `npm`, vérifiez que l’hôte peut le trouver dans son `PATH`.

La CLI et son exécuteur de tâches prennent en charge les plateformes indiquées pour la version actuelle de Sotto. Sous Unix, l’exécuteur arrête le groupe de processus. Sous Windows, il arrête le processus enfant direct et attend sa fin. Les autres descendants peuvent continuer à fonctionner.
