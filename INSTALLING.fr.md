# Choisir la version de la CLI et le dossier d’installation

Le [script d’installation shell](install.sh) et le [script d’installation PowerShell](install.ps1) acceptent deux variables d’environnement :

- `SOTTO_VERSION` : indiquez l’étiquette exacte de la version, avec le préfixe `v`. Si la variable est vide ou n’est pas définie, le script installe la dernière version publiée. Les étiquettes figurent sur la [page des versions](https://github.com/getsotto/sotto/releases).
- `SOTTO_INSTALL_DIR` : indiquez le dossier où placer l’exécutable. Si la variable est vide ou n’est pas définie, le script utilise `~/.local/bin` sous macOS et Linux ou `%LOCALAPPDATA%\sotto\bin` sous Windows.

L’étiquette `v0.9.0` sert d’exemple et peut désigner une version plus ancienne que la dernière version publiée. Si le dossier choisi contient déjà Sotto, l’installation remplace l’exécutable de ce dossier. Vous pouvez conserver d’autres installations sur la même machine.

## macOS et Linux

Passez les variables à `sh`, à droite de la barre verticale :

```sh
curl -fsSL https://raw.githubusercontent.com/getsotto/sotto/main/install.sh |
  SOTTO_VERSION="v0.9.0" SOTTO_INSTALL_DIR="$HOME/Sotto CLI/bin" sh
"$HOME/Sotto CLI/bin/sotto" --version
command -v sotto
```

Ces affectations ne s’appliquent qu’au processus d’installation. Vous n’avez donc aucune variable à effacer ensuite. Si vous les affectez à `curl`, leurs valeurs ne seront pas transmises à `sh`.

## Windows PowerShell

Définissez les variables avant de lancer le script d’installation. Cet exemple enregistre leurs valeurs initiales et les restaure à la fin, même si l’installation échoue :

```powershell
$previousVersion = $env:SOTTO_VERSION
$previousInstallDir = $env:SOTTO_INSTALL_DIR
try {
    $env:SOTTO_VERSION = 'v0.9.0'
    $env:SOTTO_INSTALL_DIR = "$env:LOCALAPPDATA\Sotto CLI\bin"
    irm https://raw.githubusercontent.com/getsotto/sotto/main/install.ps1 | iex
    & "$env:SOTTO_INSTALL_DIR\sotto.exe" --version
    Get-Command sotto -ErrorAction SilentlyContinue
} finally {
    $env:SOTTO_VERSION = $previousVersion
    $env:SOTTO_INSTALL_DIR = $previousInstallDir
}
```

Si une variable n’était pas définie au départ, lui réaffecter sa valeur nulle supprime le réglage temporaire. Vérifiez qu’une variable n’avait pas déjà une valeur à conserver avant de l’effacer.

## Vérifier quelle installation est utilisée

Les commandes ci-dessus qui précisent le chemin complet affichent la version de l’exécutable situé dans le dossier choisi. Les commandes `command -v sotto` et `Get-Command sotto` indiquent quel exécutable le terminal trouve dans `PATH` lorsque vous tapez simplement `sotto`. Il peut encore trouver une ancienne installation ou ne rien trouver du tout.

Le script d’installation ne modifie pas `PATH`. Pour donner la priorité au dossier de l’exemple dans la session en cours, exécutez la commande correspondant à votre terminal :

```sh
export PATH="$HOME/Sotto CLI/bin:$PATH"
```

```powershell
$env:Path = "$env:LOCALAPPDATA\Sotto CLI\bin;$env:Path"
```

Vérifiez de nouveau quel exécutable le terminal trouve. Pour conserver ce réglage dans les futures sessions, ajoutez le dossier à la configuration de démarrage de votre shell ou à la variable `PATH` de votre compte Windows.

`SOTTO_INSTALL_DIR` détermine uniquement l’emplacement de l’exécutable. `SOTTO_DATA_DIR` détermine celui des données locales de l’application. Modifier ces réglages ne suffit pas à migrer un compte. Conservez votre Emergency Kit en lieu sûr lorsque vous changez d’installation ou d’appareil.

La somme de contrôle habituelle et les vérifications facultatives avec Sigstore s’appliquent toujours. Consultez la [section Installation du README](README.fr.md#installation) pour les instructions de vérification et d’installation avec Homebrew, et [SECURITY.md](SECURITY.md) pour la procédure de vérification manuelle.

## Désinstaller une copie installée par script

Les scripts copient un seul exécutable, `sotto` (ou `sotto.exe` sous Windows), dans le dossier d’installation. Pour désinstaller cette copie, supprimez uniquement ce fichier. Si vous avez utilisé Homebrew, suivez les instructions relatives à la formule dans le [README](README.fr.md#homebrew-aperçu).

Vérifiez d’abord le contenu du dossier et l’exécutable que le terminal trouve lorsque vous tapez `sotto`. Le dossier par défaut est `~/.local/bin`. Si vous avez choisi un autre emplacement, remplacez cette valeur par le dossier indiqué dans `SOTTO_INSTALL_DIR`, par exemple `"$HOME/Sotto CLI/bin"`. Gardez les guillemets doubles pour qu’un chemin contenant des espaces soit traité comme un seul argument :

```sh
dir="$HOME/.local/bin"
ls -l "$dir/sotto"
command -v sotto
```

Si le fichier affiché est bien celui que vous voulez supprimer, supprimez uniquement ce fichier :

```sh
rm "$dir/sotto"
```

Sous Windows PowerShell, le dossier par défaut est `%LOCALAPPDATA%\sotto\bin`. Si vous avez choisi un autre emplacement, utilisez le dossier indiqué dans `SOTTO_INSTALL_DIR` :

```powershell
$dir = "$env:LOCALAPPDATA\sotto\bin"
Get-Item -LiteralPath "$dir\sotto.exe"
Get-Command sotto -ErrorAction SilentlyContinue
```

```powershell
Remove-Item -LiteralPath "$dir\sotto.exe"
```

La suppression de l’exécutable conserve les données du coffre, les fichiers du projet et l’Emergency Kit. Le stockage local se trouve dans le dossier des données d’application du système d’exploitation ou, si vous avez défini `SOTTO_DATA_DIR`, dans le dossier indiqué par cette variable. Les commandes ci-dessus ne ciblent qu’un seul fichier. Avant toute suppression, vérifiez que `SOTTO_DATA_DIR` ne pointe pas vers le dossier d’installation. Si le script d’installation a copié des scripts de complétion dans des dossiers de complétion existants de votre shell, ces fichiers distincts restent eux aussi en place.

Vérifiez ensuite de nouveau quel exécutable le terminal trouve :

```sh
command -v sotto
```

```powershell
Get-Command sotto -ErrorAction SilentlyContinue
```

Si un chemin s’affiche, le shell trouve désormais une autre installation, par exemple une ancienne copie placée plus tôt dans `PATH` ou la version installée par Homebrew. Vérifiez sa version avec `sotto --version` avant de l’utiliser. Si rien ne s’affiche, aucun exécutable `sotto` n’est accessible via `PATH`.
