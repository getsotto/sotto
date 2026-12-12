# CLI-Version und Installationsordner auswählen

Das [Shell-Installationsskript](install.sh) und das [PowerShell-Installationsskript](install.ps1) unterstützen zwei Umgebungsvariablen:

- `SOTTO_VERSION`: Gib den genauen Release-Tag einschließlich des Präfixes `v` an. Wenn die Variable nicht gesetzt oder leer ist, installiert das Skript die neueste veröffentlichte Version. Die verfügbaren Tags findest du auf der [Release-Seite](https://github.com/getsotto/sotto/releases).
- `SOTTO_INSTALL_DIR`: In diesem Ordner legt das Skript die ausführbare Datei ab. Wenn die Variable nicht gesetzt oder leer ist, verwendet es unter macOS und Linux `~/.local/bin` und unter Windows `%LOCALAPPDATA%\sotto\bin`.

Der Tag `v0.9.0` dient hier als Beispiel. Es kann bereits neuere Versionen geben. Wenn der gewählte Ordner schon eine Sotto-Installation enthält, ersetzt das Skript die ausführbare Datei in diesem Ordner. Andere Installationen können auf deinem Rechner bleiben.

## macOS und Linux

Übergib die Variablen an `sh` auf der rechten Seite der Pipe:

```sh
curl -fsSL https://raw.githubusercontent.com/getsotto/sotto/main/install.sh |
  SOTTO_VERSION="v0.9.0" SOTTO_INSTALL_DIR="$HOME/Sotto CLI/bin" sh
"$HOME/Sotto CLI/bin/sotto" --version
command -v sotto
```

Die Zuweisungen gelten nur für den Installationsprozess. Du musst die Variablen danach also nicht zurücksetzen. Würdest du sie auf der linken Seite für `curl` setzen, kämen sie bei `sh` nicht an.

## Windows PowerShell

Setze die Variablen, bevor du das Installationsskript startest. Dieses Beispiel sichert die bisherigen Werte und stellt sie anschließend wieder her, auch wenn die Installation fehlschlägt:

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

War eine Variable vorher nicht gesetzt, wird die vorübergehende Einstellung durch das Wiederherstellen des Nullwerts aufgehoben. Prüfe vor dem Löschen einer Variablen, ob sie bereits einen Wert hatte, den du behalten möchtest.

## Prüfen, welche Installation verwendet wird

Die Versionsabfragen oben verwenden einen ausdrücklichen Pfad und prüfen damit die ausführbare Datei im gewählten Ordner. Mit `command -v sotto` und `Get-Command sotto` siehst du, was die Shell bei einem einfachen Aufruf von `sotto` über `PATH` findet. Das kann noch eine ältere Installation sein. Möglicherweise findet die Shell auch keinen Befehl.

Das Installationsskript ändert `PATH` nicht. Damit der Beispielordner in deiner aktuellen Terminalsitzung Vorrang hat, führe den passenden Befehl aus:

```sh
export PATH="$HOME/Sotto CLI/bin:$PATH"
```

```powershell
$env:Path = "$env:LOCALAPPDATA\Sotto CLI\bin;$env:Path"
```

Prüfe erneut, welche ausführbare Datei die Shell findet. Für künftige Terminalsitzungen füge den Ordner zur Startkonfiguration deiner Shell oder unter Windows zur Benutzervariablen `PATH` hinzu.

`SOTTO_INSTALL_DIR` bestimmt nur den Speicherort der ausführbaren Datei. `SOTTO_DATA_DIR` bestimmt den Speicherort der lokalen Anwendungsdaten. Allein durch das Setzen dieser Variablen wird kein Konto vollständig migriert. Bewahre dein Emergency Kit beim Wechsel zwischen Installationen oder Geräten sicher auf.

Die übliche Prüfsummenprüfung und die optionalen Sigstore-Prüfungen gelten weiterhin. Hinweise zur Überprüfung und zu Homebrew findest du im [Installationsabschnitt der README](README.de.md#installation). Die Schritte zur manuellen Überprüfung stehen in [SECURITY.md](SECURITY.md).

## Eine per Skript installierte Kopie entfernen

Die Installationsskripte kopieren eine einzige ausführbare Datei in den Installationsordner: `sotto` bzw. unter Windows `sotto.exe`. Um diese Kopie zu entfernen, lösche nur diese Datei. Wenn du Homebrew verwendet hast, folge der Anleitung zur Homebrew-Formel in der [README](README.de.md#homebrew-vorschau).

Prüfe zuerst den Inhalt des Ordners und welche Datei die Shell beim Aufruf von `sotto` findet. Der Standardordner ist `~/.local/bin`. Hast du einen anderen Ordner gewählt, ersetze den Wert durch den für `SOTTO_INSTALL_DIR` angegebenen Pfad, zum Beispiel `"$HOME/Sotto CLI/bin"`. Behalte die doppelten Anführungszeichen bei, damit ein Pfad mit Leerzeichen als ein einziges Argument übergeben wird:

```sh
dir="$HOME/.local/bin"
ls -l "$dir/sotto"
command -v sotto
```

Wenn die angezeigte Datei diejenige ist, die du entfernen möchtest, lösche nur diese Datei:

```sh
rm "$dir/sotto"
```

Unter Windows PowerShell ist der Standardordner `%LOCALAPPDATA%\sotto\bin`. Hast du einen anderen Installationsordner gewählt, verwende den für `SOTTO_INSTALL_DIR` angegebenen Ordner:

```powershell
$dir = "$env:LOCALAPPDATA\sotto\bin"
Get-Item -LiteralPath "$dir\sotto.exe"
Get-Command sotto -ErrorAction SilentlyContinue
```

```powershell
Remove-Item -LiteralPath "$dir\sotto.exe"
```

Beim Löschen der ausführbaren Datei bleiben deine Tresordaten, Projektdateien und dein Emergency Kit erhalten. Der lokale Datenspeicher liegt im Anwendungsdatenordner des Betriebssystems oder, falls gesetzt, im Ordner aus `SOTTO_DATA_DIR`. Die obigen Befehle zum Löschen geben nur eine Datei an. Prüfe vor dem Löschen, dass `SOTTO_DATA_DIR` nicht auf den Installationsordner verweist. Falls das Installationsskript Skripte für die Befehlsvervollständigung in bereits vorhandene Verzeichnisse deiner Shell kopiert hat, bleiben auch diese separaten Dateien erhalten.

Prüfe danach erneut, welche ausführbare Datei die Shell findet:

```sh
command -v sotto
```

```powershell
Get-Command sotto -ErrorAction SilentlyContinue
```

Wird ein Pfad ausgegeben, findet deine Shell jetzt eine andere Installation, etwa eine ältere Kopie weiter vorn in `PATH` oder die über Homebrew installierte Version. Prüfe sie mit `sotto --version`, bevor du sie verwendest. Bleibt die Ausgabe leer, ist über `PATH` kein `sotto` mehr erreichbar.
