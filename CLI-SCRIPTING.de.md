# Die CLI in Skripten verwenden und Exit-Codes auswerten

Diese Referenz beschreibt das aktuelle Verhalten der CLI. Die Funktion [`Error::exit_code`](crates/cli/src/error.rs) ordnet Sotto-Fehlern einen Exit-Code zu. Wie die CLI Argumente auswertet und Prozesse startet, steht in [`main.rs`](crates/cli/src/main.rs).

## Exit-Codes von Sotto

Bei Befehlen, die Sotto selbst ausführt, kannst du anhand des Exit-Codes grobe Fehlerkategorien unterscheiden. Mehrere Ursachen haben denselben Code. Für die genaue Ursache brauchst du die Diagnosemeldung.

|Code|Bedeutung|
|----|---------|
|0|Der Befehl wurde ohne Fehler beendet. Das gilt auch beim Anzeigen der Hilfe oder Version und beim Abbrechen bestimmter interaktiver Eingaben. Die Daten können dabei unverändert geblieben sein.|
|1|Eine Eingabe oder die Konfiguration ist ungültig, die Identität wurde bereits initialisiert oder der Vorgang wurde wegen eines Kontingents oder einer nicht freigeschalteten Funktion abgelehnt.|
|2|Der Befehlsaufruf ist fehlerhaft oder ein erforderliches Argument fehlt. Auch ein Aufruf von `sotto` ohne Argumente endet in einer nicht interaktiven Sitzung mit Code 2 und gibt die Hilfe auf der Standardfehlerausgabe (stderr) aus.|
|3|Die Projektkonfiguration (`sotto.toml`), ein angefordertes Projekt, eine Umgebung oder ein Secret wurde nicht gefunden.|
|4|Der Speicher ist gesperrt, es ist keine Identität eingerichtet oder ein kryptografischer Vorgang ist fehlgeschlagen.|
|5|Fehler beim Speichern, bei der Ein- oder Ausgabe, im Schlüsselbund des Betriebssystems, bei der Netzwerkverbindung oder auf dem Server. Der Code kann auch auf eine unzulässige Aktion, eine mit der CLI inkompatible Anmeldeantwort eines älteren Systems oder eine nicht verfügbare optionale Serverfunktion hinweisen.|
|6|Gleichzeitige Änderungen haben einen Konflikt verursacht.|
|7|Der Vorgang setzt eine Berechtigung für Sotto Cloud voraus oder der Server hat die Anfragerate begrenzt.|

Erkennt der Argumentparser einen Fehler im Aufruf, endet der Befehl normalerweise mit Code 2. Wer ausdrücklich `--help` oder `--version` anfordert, erhält Code 0. Wenn in einem Skript keine interaktive Eingabe möglich ist, musst du die Argumente angeben, die du sonst in einer Auswahlliste wählen würdest.

Laufzeitfehler, die an die zentrale Fehlerbehandlung der CLI gelangen, erscheinen auf stderr im Format `error: <diagnostic>`. Bei fehlerhaften Aufrufen schreibt auch der Argumentparser seine Diagnose auf stderr. Ausdrücklich angeforderte Hilfe und Versionsinformationen erscheinen auf der Standardausgabe (stdout). Warnungen und Fortschrittsmeldungen können auch bei erfolgreichen Befehlen auf stderr erscheinen.

Bewahre Diagnosemeldungen auf, um Fehler mit demselben Code untersuchen zu können. Ihr Wortlaut kann sich ändern und eignet sich daher nicht als Grundlage für die Steuerung eines Skripts. Bietet ein Befehl `--json` an, verwende diese Option für die dokumentierte strukturierte Ausgabe und prüfe zusätzlich den Exit-Code des Prozesses.

## Den Exit-Code sofort sichern

Dieses Beispiel für eine POSIX-Shell listet die Metadaten der Umgebungen auf und verwirft stdout. Es fordert keine Secret-Werte an und aktiviert keine Klartextausgabe. Voraussetzung sind ein vorhandenes Sotto-Projekt und die lokalen Zugriffsrechte, die der Befehl normalerweise benötigt.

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

Sichere `$?`, bevor du einen weiteren Befehl ausführst, denn dieser überschreibt den Wert. Mit der `if`\-Abfrage kannst du den Fehler auch dann behandeln, wenn das umgebende Skript `set -e` verwendet. Vermeide `if ! sotto ...; then status=$?; fi`: In diesem Zweig enthält `$?` bereits das Ergebnis der Negation. Der ursprüngliche Exit-Code geht dabei verloren.

Ein Exit-Code von 5 oder 7 allein rechtfertigt keinen automatischen Wiederholungsversuch. Code 5 umfasst neben Übertragungsfehlern auch fehlende Berechtigungen und lokale Speicherfehler. Code 7 kann sowohl auf eine fehlende Cloud-Berechtigung als auch auf eine begrenzte Anfragerate hinweisen. Entscheide anhand des Vorgangs und der Diagnose, wie du fortfährst. Wenn Wiederholungsversuche sinnvoll sind, lege die Regeln dafür ausdrücklich fest.

## `sotto run` und das gestartete Programm

`sotto run -- <command> [args...]` bereitet zunächst die Umgebung mit den Secrets vor und startet dann das angeforderte Programm. Für Fehler bei der Konfiguration, beim Entsperren, beim Vorbereiten der Umgebung oder beim Programmstart gelten die oben aufgeführten Sotto-Codes. Beispielsweise führt ein Ein-/Ausgabefehler beim Start zu Code 5.

Nach dem erfolgreichen Start hängt der Exit-Status davon ab, wie das Programm endet:

- **Unix:** Sotto ersetzt seinen Prozess mittels `exec` durch das Programm. Dessen Exit-Status und sein Verhalten bei Signalen bleiben erhalten. Schlägt `exec` fehl, meldet Sotto den Startfehler. Wird das Programm durch ein Signal beendet, hängt die Darstellung von der beobachtenden Shell oder Prozess-API ab. Eine allgemeingültige Zahlencodierung kannst du dafür nicht voraussetzen.
- **Andere Plattformen:** Sotto startet das Programm, wartet auf dessen Ende und beendet sich mit dessen numerischem Exit-Code. Liefert die Prozess-API keinen numerischen Status, verwendet die aktuelle Implementierung den Wert 1. Ein Ein-/Ausgabefehler beim Starten oder Warten wird als Sotto-Fehler gemeldet.

Beispiel für ein eingerichtetes Projekt, auf das du Zugriff hast, auf einem System mit `sh`:

```sh
sotto run -- sh -c 'exit 42'
```

Nach erfolgreichem Start ist 42 der Exit-Code des Programms. Sotto definiert dafür keine eigene Fehlerkategorie. Ein Programm kann aus eigenen Gründen auch einen Code von 1 bis 7 zurückgeben. An der Zahl allein erkennst du also nicht, ob Sotto vor dem Start gescheitert ist oder das Programm diesen Code zurückgegeben hat. Berücksichtige das bei der Fehlerbehandlung in Build-Skripten und CI-Jobs.

## Script project tasks

Use `sotto task ls --json` to discover declarations. It returns an array ordered by task name. Each item contains `name`, `description` and `environments`. Discovery works without opening the vault or approval store.

Run `sotto task check <task> --env <environment> --json` to check the declaration, executable and current local approval before attempting execution. It does not open the vault or inspect unlock state. A `ready` result means the approval checks passed. Execution rechecks them and can still fail if the vault is locked or the project changes.

Run `sotto task run <task> --env <environment> --json` for the execution outcome. Both commands emit an object with `task`, `environment`, `status`, `reason` and `exit_code`. Check the process status as well. Argument parser errors can occur before a JSON result is available. The child exit code, when available, appears in `exit_code`. Child output is discarded.

Use `reason` for automated decisions. For example, `approval_required` needs local approval, `environment_not_allowed` means the task declaration disallows that environment, and `locked` means the developer needs to unlock the vault separately.

Through MCP, pass the optional boolean `include_reason: true` to `run_task` to receive a `reason` field on a result whose status is `error`. Existing callers can omit the argument and receive the existing result shape. Task execution outcomes such as `failed` and `timed_out` already have distinct status values.
