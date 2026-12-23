# Compatibilité de Sotto

Cette page indique la version de la CLI, les versions requises par les intégrations maintenues par Sotto et les résultats des essais sur chaque plateforme. Certaines plateformes annoncées n’ont pas fait l’objet de tests avec la véritable CLI. La colonne des résultats précise ce qui a été testé et renvoie, dans la mesure du possible, au compte rendu correspondant.

## Version de référence de la CLI

Sotto v0.16.0 (non publiée) permet de vérifier les fichiers dotenv avec des jetons machine. Consultez les [notes de version](release-notes/0.16.0.md).

Sotto v0.15.0 ajoute des politiques pour les tâches de projet et des inventaires de sessions. Mettez à jour tous les runners avant de vous fier à la politique du projet. Consultez les [instructions de mise à jour](release-notes/0.15.0.md).

Lors de la qualification d’Access, la dernière version publiée de la CLI était la [v0.11.1](https://github.com/getsotto/sotto/releases/tag/v0.11.1), sortie le 25 novembre 2026. Elle inclut les commandes MCP locales introduites dans la [PR nº 624](https://github.com/getsotto/sotto/pull/624).

Le processus de publication produit des paquets pour macOS sur Apple Silicon et Intel, Linux sur x86_64 et ARM64, et Windows sur x86_64. Le [workflow de publication de la CLI](.github/workflows/release.yml) définit la matrice de compilation et de test. La compilation pour une plateforme ne suffit pas à vérifier toutes les interactions avec l’utilisateur ou avec le trousseau de clés du système.

## API HTTP de Sotto

La CLI et l’application web demandent la version majeure 1 au moyen de l’en-tête `Sotto-API-Version: 1`. Les versions de l’API sont indépendantes des numéros de version de Sotto. Les requêtes sans cet en-tête utilisent par défaut la version 1 afin que les clients existants puissent conserver les mêmes URL.

Pour vérifier un déploiement, consultez les en-têtes de la réponse à `GET /server/info`.

```sh
curl -i -H 'Sotto-API-Version: 1' "$SOTTO_SERVER/server/info"
```

Les serveurs qui gèrent les versions renvoient `Sotto-API-Version: 1` et incluent `Sotto-API-Version` dans `Vary`. Les serveurs plus anciens peuvent ignorer l’en-tête de la requête et omettre celui de la réponse. Configurez les proxys inverses pour transmettre les deux en-têtes et les caches partagés pour respecter `Vary`.

Seule la valeur `1` est acceptée, une seule fois. Si la valeur est vide, répétée, fournie sous forme de liste séparée par des virgules ou non prise en charge, le serveur répond avec le code HTTP 400 et `X-Sotto-Error-Code: bad_request` avant d’exécuter l’opération. Les clients doivent ignorer les champs inconnus de la réponse. Toute rupture de compatibilité exige une nouvelle version majeure et doit conserver la version 1 par défaut pour les requêtes sans version explicite.

Les contrôles de disponibilité, les routes d’administration, les redirections de connexion et de retour de GitHub, les webhooks des fournisseurs, la télémétrie et Sotto Access ont leurs propres contrats.

## Sotto Access

La première révision de la branche principale qui inclut le contrat serveur complet en version 1 et la navigation web est `1cce26194223f004f3fec5441ef3bf1669cee1eb`. La version 0.12.0 proposée utilise le même schéma. Les révisions exactes utilisées pour la répétition de la publication figurent ci-dessous.

|Composant|Référence utilisée pour la qualification|
|---------|----------------------------------------|
|Serveur Sotto, Caddyfile, application web et OpenAPI|[Code source de la version candidate 0.12.0](https://github.com/getsotto/sotto/tree/2fe07addec009aea8c1412d754073cb93d13c143)|
|Client Access pour Spring et essai de restauration|[Code source d’Access](https://github.com/getsotto/sotto-access/tree/888d6dca3779fbd45069e506f64ee885d28a617b)|
|Schéma de référence|[Spécification OpenAPI de la version 1](https://github.com/getsotto/sotto/blob/2fe07addec009aea8c1412d754073cb93d13c143/contracts/access/v1.openapi.yaml), SHA256 `e2b65d53b324ec1e32464d12d726676cbf0cd46b1a29486dcd105d7341485327`|

Lors de l’essai de mise à niveau avec Access désactivé, la version v0.11.1 a été démarrée, une session a été créée et un droit d’accès direct à un environnement a été accordé. La version candidate a ensuite été démarrée avec la même base PostgreSQL 16. Après les migrations 77 à 79, la session et le droit existants fonctionnaient toujours. Une nouvelle connexion et l’octroi d’un autre droit direct ont également abouti. Avec Access activé, l’essai a débuté à la première révision où l’intégration était complète. La base, les URL et les clés ont été conservées. Après la mise à niveau, le reçu de connexion d’origine et l’identifiant d’accès à portée limitée ont été vérifiés via Caddy. [Reproduire les mises à niveau du serveur](scripts/access-protocol-fixture.md#rehearse-a-server-upgrade)

Pour répéter les vérifications Spring, préparez une copie de travail distincte de chaque révision ci-dessus. Dans celle d’Access, inscrivez dans `contracts/sotto/revision` le commit de la version candidate de Sotto à tester. Avant de démarrer le serveur, l’outil de test d’Access vérifie la révision du code et compare les deux fichiers de schéma. Exécutez ses vérifications `--connections`, `--catalogue` et `--restore` avec la copie de travail de Sotto et Caddy. Le catalogue teste la connexion dans le navigateur et la navigation parmi les demandes. Le test de restauration vérifie une archive de la base de données, le changement de propriétaire et la suppression définitive. Un scénario Playwright distinct teste la désignation d’un réviseur et le partage direct dans des sessions de navigateur différentes. [Vérifications du protocole avec Spring](https://github.com/getsotto/sotto-access/blob/888d6dca3779fbd45069e506f64ee885d28a617b/docs/protocol-gate.md)

Pour exécuter séparément le test de connexion `--application` à cette révision d’Access, préparez une base Access temporaire, exportez les variables `SPRING_DATASOURCE_URL`, `SPRING_DATASOURCE_USERNAME` et `SPRING_DATASOURCE_PASSWORD` correspondantes, puis exécutez la commande suivante depuis la copie de travail d’Access. Les tests désactivent la configuration automatique de la base, mais le service de conservation des données a besoin de JDBC lorsque l’émetteur est configuré. La configuration explicite de la source de données a permis d’exécuter les quatre tests de connexion avec la version candidate. [Configurer la base de test](https://github.com/getsotto/sotto-access/blob/888d6dca3779fbd45069e506f64ee885d28a617b/docs/database.md)

```sh
SPRING_MAIN_SOURCES=org.springframework.boot.jdbc.autoconfigure.DataSourceAutoConfiguration \
  scripts/run-protocol-gate --application "$sotto_checkout" "$caddy"
```

Les sauvegardes des installations auto-hébergées d’Access offrent une fenêtre de récupération de 30 jours. Si Sotto doit lui aussi être restauré, rejouez le journal cumulatif des suppressions le plus récent avant d’accepter du trafic. [Prérequis de récupération de Sotto](deploy/ACCESS-ISSUER.md#check-connection-and-purge-status)

### Vérifier les versions publiées de Sotto et d’Access

Après la publication de la version approuvée de Sotto, identifiez le commit auquel correspond le tag `v0.12.0`. Comparez le fichier `contracts/access/v1.openapi.yaml` de ce tag avec le fichier signé de la publication et avec la copie d’Access. Relevez les empreintes des manifestes des images `ghcr.io/getsotto/sotto-server:v0.12.0` et `ghcr.io/getsotto/sotto-web:v0.12.0`. Les workflows déclenchés par le tag construisent la CLI, le contrat et les images à partir de la même révision. Utilisez ces empreintes et le commit du tag comme références fixes pour qualifier l’image Access, publiée séparément. [Vérification des versions publiées](SECURITY.md#verifying-releases) · [Workflow de construction des images](.github/workflows/images.yml)

## Modes d’intégration

Les intégrations ci-dessous ont été examinées le 1er novembre 2026.

|Intégration|Versions de la CLI|Périmètre annoncé|Résultats des tests et limites|
|-----------|------------------|-----------------|------------------------------|
|[Dépôt de formules Homebrew](https://github.com/getsotto/homebrew-tap)|La formule distribue actuellement la v0.9.0. Les utilisateurs reçoivent la version qui a été examinée pour cette formule.|macOS 15 ou ultérieur. Apple Silicon est la plateforme prioritaire. Sur Intel, la prise en charge se fait dans la mesure du possible et relève du niveau 3 de Homebrew.|Les tests de la formule et du paquet couvrent macOS 15 et 26 sur Apple Silicon et Intel. Le dépôt de formules reste en avant-première. Avant le lancement, il reste à vérifier la création d’une PR par le workflow, la création contrôlée d’une PR de mise à jour par le robot et le fonctionnement de l’identité dans un test isolé sur Apple Silicon. L’exécution planifiée de l’outil de mise à jour et le test élémentaire de l’identité sur Intel restent eux aussi à vérifier. Consultez le [bilan de préparation au lancement](https://github.com/getsotto/homebrew-tap/blob/main/releases/READINESS.md).|
|[Extension VS Code](https://github.com/getsotto/sotto-vscode)|Nécessite la CLI Sotto 0.9.0 ou ultérieure.|VS Code pour ordinateur de bureau à partir de la version 1.85 sur macOS, Windows et Linux. Remote SSH, WSL, les conteneurs de développement et VS Code pour le web ne sont pas pris en charge.|Les tests de l’extension réussissent dans des environnements hébergés sur les trois systèmes de bureau avec une CLI de test et VS Code 1.142.0. Sur macOS, un essai avec la véritable CLI s’est arrêté, comme prévu, sur une erreur d’identité manquante avant l’accès au trousseau. L’invite de déverrouillage réelle, l’écho du terminal, la version minimale annoncée de VS Code et le comportement de la véritable CLI sous Windows et Linux restent à vérifier. L’extension est disponible en avant-première pour un usage local et n’a pas encore été publiée sur le Marketplace. Consultez le [compte rendu des tests par plateforme](https://github.com/getsotto/sotto-vscode/blob/main/spike/RESULTS.md).|
|[Action GitHub](https://github.com/getsotto/sotto-action)|L’auteur du workflow doit choisir une version publiée précise de la CLI au format `vX.Y.Z`. L’action ne sélectionne pas automatiquement la dernière version et ne la suit pas au fil des publications. Sa CI utilise actuellement la CLI v0.15.0. La v0.4.0 a été la première version à couvrir toutes les cibles.|Linux sur x86_64 et ARM64, macOS sur x86_64 et ARM64, et Windows sur x86_64.|Le workflow de test de l’action vérifie les procédures d’installation sur les plateformes de la matrice de publication et les cas d’échec sous Linux et Windows. Le 20 décembre 2026, [la PR #60 de Action](https://github.com/getsotto/sotto-action/pull/60) a vérifié la CLI v0.15.0 à la fois via `PATH` et via la sortie `binary-path` renvoyée sur les cinq cibles, y compris PowerShell natif sous Windows ([exécution 50605023785](https://github.com/getsotto/sotto-action/actions/runs/50605023785)). Setup vérifie et installe uniquement le binaire, si bien que la récupération et le déchiffrement ont lieu dans l’étape ultérieure `sotto run` ou `sotto export`. Ces essais couvrent l’installation de la version choisie. Ils ne vérifient pas toutes les fonctionnalités de la CLI sur chaque plateforme. Consultez le [workflow de test de l’action](https://github.com/getsotto/sotto-action/blob/main/.github/workflows/test.yml) et la [documentation des plateformes](https://github.com/getsotto/sotto-action#inputs-and-outputs).|
|[Dépôt d’exemples](https://github.com/getsotto/sotto-example)|Le parcours d’utilisation locale de Sotto sous Linux fixe la version de la CLI à v0.9.0 pour les essais. Cette version ne constitue pas un minimum requis.|Des exemples dans neuf langages sont vérifiés sous Linux, macOS et Windows.|Les tests des exemples s’exécutent sur les trois systèmes. Le parcours de bout en bout avec la CLI locale (`status`, `init`, `env`, `set`, `ls`, `run`, `import` et `lock`/`unlock`) s’exécute sous Ubuntu avec un trousseau GNOME temporaire. Il ne valide pas le comportement de la CLI locale ni celui du trousseau sous macOS ou Windows. Consultez le [workflow des exemples](https://github.com/getsotto/sotto-example/blob/main/.github/workflows/check-examples.yml).|
|MCP local|Nécessite une version de la CLI qui inclut `sotto mcp`, disponible dans la v0.11.1.|MCP local sur les flux d’entrée et de sortie standard. Aucun hôte graphique d’agents particulier n’est certifié. La liste des cibles de la CLI ne suffit pas à établir la prise en charge de MCP sur chacune d’elles.|Un essai manuel avec un client utilisant les flux standard a été réalisé sous macOS 26.5.2 arm64 avec des secrets synthétiques et la révision `153d85ab`. Il a couvert le déverrouillage séparé, l’expiration de la session, l’injection de secrets et l’exclusion de la sortie du processus enfant du résultat MCP. Les tests élémentaires de MCP sous Linux et Windows et les tests avec des hôtes graphiques n’ont pas été exécutés. Consultez le [guide des tâches pour agents](AGENT-WORKFLOWS.fr.md) pour connaître les interactions prises en charge et les limites de sécurité.|

## Tenir cette page à jour

Mettez cette page à jour à chaque publication de la CLI et lorsqu’une intégration change de version minimale de la CLI, de plateformes annoncées ou de résultats de test par plateforme. Appuyez chaque affirmation sur les tests propres à l’intégration ou sur un compte rendu d’essai manuel. Lorsqu’une fonctionnalité n’existe que dans le code de `main`, indiquez qu’elle reste à publier jusqu’à sa disponibilité dans une version de la CLI.

Cette page présente les résultats des tests de compatibilité. Elle ne constitue pas une certification de sécurité. Sotto n’a pas encore atteint la version 1.0 ni fait l’objet d’un audit cryptographique indépendant. Consultez la [politique de sécurité](SECURITY.md) avant de décider s’il convient à votre usage.
