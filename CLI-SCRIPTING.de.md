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

## JSON nach Prüfung des Sotto-Exit-Codes auswerten

`sotto env ls --json` gibt ein Array mit Metadaten der Umgebungen auf der Standardausgabe aus. Jeder Eintrag enthält das Textfeld `name` und das boolesche Feld `active`. Eine leere Liste wird als `[]` ausgegeben. Die Liste enthält keine geheimen Werte.

Dieses POSIX-Shell-Skript verwendet `jq`, um die Namen der Umgebungen auszugeben. Die Standardfehlerausgabe von Sotto bleibt sichtbar. Das Skript startet den Parser erst, wenn Sotto erfolgreich war.

```sh
if metadata=$(sotto env ls --json); then
    printf '%s\n' "$metadata" | jq -r '.[].name'
else
    status=$?
    printf 'sotto env ls failed (exit %s).\n' "$status" >&2 || :
    exit "$status"
fi
```

- **Simulierter Erfolg (Exit-Code 0).** Sotto gibt `[{"active":true,"name":"dev"},{"active":false,"name":"staging"}]` zurück. Das Skript gibt `dev` und `staging` auf getrennten Zeilen aus.
- **Simulierter Fehler (Exit-Code 3).** Sotto meldet auf der Standardfehlerausgabe, dass die Projektkonfiguration fehlt. Das Skript gibt `sotto env ls failed (exit 3).` auf der Standardfehlerausgabe aus und endet mit Exit-Code 3, ohne `jq` aufzurufen.

Eine direkte Pipeline von Sotto zu `jq` liefert in einer POSIX-Shell den Exit-Code des letzten Befehls. Wenn du zuerst den Exit-Code der Zuweisung prüfst, bleibt der Fehlercode von Sotto erhalten. Bei erfolgreichem Sotto-Aufruf übernimmt das Skript den Exit-Code des Parsers.

## Terminalausgabe ohne Formatierung

Verwende `sotto --plain env ls`, um Farben und Verzierungen für einen einzelnen Befehl zu unterdrücken. Setze für alle Sotto-Befehle in einer Shell die Variable `NO_COLOR` mit `export NO_COLOR=1` auf einen nicht leeren Wert. Wenn du die Standardausgabe durch eine Pipe weiterleitest, entfällt die Formatierung automatisch. Einzelheiten zur Formatierung findest du unter [Ausgabethemen](README.md#output-themes).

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

## Projektaufgaben skripten

Nachdem du ein Sotto-Projekt ausgecheckt und die CLI installiert hast, prüfe das Manifest in der CI aus dem Stammverzeichnis des Projekts.

```sh
sotto task validate
```

Die Validierung schlägt bei fehlerhaftem TOML, nicht unterstützten Versionen, unbekannten Feldern, fehlenden oder ungültigen Werten, doppelten Aufgaben- oder Umgebungsnamen und Richtlinienverstößen fehl. Bei einem gültigen Manifest endet der Befehl mit Status 0. Die Prüfung öffnet weder den Tresor noch den Freigabespeicher.

<a id="task-discovery-json"></a>

Führe `sotto task ls --json` aus, um die deklarierten Aufgaben aufzulisten. Der Befehl gibt ein nach Aufgabennamen sortiertes Array zurück. Jeder Eintrag enthält `name` (den Aufgabennamen), `description` (was die Aufgabe tut) und `environments` (die zulässigen Umgebungen in der Reihenfolge ihrer Deklaration). Die Auflistung öffnet weder den Tresor noch den Freigabespeicher.

```console
$ sotto task ls --json
[{"description":"Build the documentation","environments":["dev","staging"],"name":"build-docs"},{"description":"Run the test suite","environments":["dev"],"name":"test"}]
```

### Prüfen, ob eine Aufgabe ausgeführt werden kann

`sotto task check` prüft die Aufgabendeklaration, das ausführbare Programm und die lokale Freigabe. Der Befehl öffnet den Tresor nicht und verbraucht keine Freigabe. Nur Freigaben mit `session` erfordern die Kennung der aktuellen Tresorentsperrung. Auch beim Ergebnis `ready` startet kein Kindprozess, daher hat `exit_code` den Wert null. Bei der Ausführung werden die Prüfungen wiederholt. Sie kann dennoch fehlschlagen, wenn der Tresor gesperrt ist oder sich das Projekt ändert.

**Gültige Freigabe für `test` in `dev` · Prozessstatus 0**

```console
$ sotto task check test --env dev --json
{"environment":"dev","exit_code":null,"reason":null,"status":"ready","task":"test"}
```

**Nicht deklarierte Aufgabe `missing` · Prozessstatus 3**

```console
$ sotto task check missing --env dev --json
{"environment":"dev","exit_code":null,"reason":"task_not_found","status":"blocked","task":"missing"}
```

**`prod` ist laut Aufgabendeklaration ausgeschlossen · Prozessstatus 1**

```console
$ sotto task check test --env prod --json
{"environment":"prod","exit_code":null,"reason":"environment_not_allowed","status":"blocked","task":"test"}
```

**Erforderliche Option `--env` fehlt · Prozessstatus 2**

```console
$ sotto task check test --json
{"environment":null,"exit_code":null,"reason":"environment_required","status":"blocked","task":"test"}
```

Suche vor einem erneuten Versuch die Aufgabe in `sotto task ls --json` und wähle eine der unter `environments` aufgeführten Umgebungen.

**Freigabe mit `always-ask` für `test` in `dev` · Prozessstatus 1**

```console
$ sotto task check test --env dev --json
{"environment":"dev","exit_code":null,"reason":"approval_required","status":"blocked","task":"test"}
```

Prüfe bei `approval_required` mit `sotto task show test` den Freigabemodus. Eine fehlende lokale Freigabe kann dieselbe Antwort auslösen wie `always-ask`.

Bei `always-ask` liefert `sotto task run test --env dev --json` ohne Rückfrage dasselbe Ergebnis. `sotto task approve` lehnt Aufgaben mit `always-ask` ab. Die übrigen Modi erfordern eine gültige lokale Freigabe.

Beende die Automatisierung bei dieser Übergabe. Eine Person führt den folgenden Befehl in einem lokalen interaktiven Terminal ohne `--json` aus, prüft die Freigabeaufforderung und entscheidet, ob sie die Freigabe erteilt. Verwende diesen ersten Befehl nur für Anfragen ohne Sitzungs-ID.

```sh
sotto task run test --env dev
```

Verwende für eine mit `sotto mcp --session <id>` auf eine Sitzung beschränkte Anfrage dieselbe Sitzungs-ID. Setze `session_id` im lokalen Terminal auf diese ID, bevor du den folgenden Befehl ausführst.

```sh
sotto task run test --env dev --session "$session_id"
```

Lautet das Ergebnis `approval_unavailable`, prüfe vor einem erneuten Versuch mit derselben ID die Aufgabenfreigabe und die Sitzung.

### Aufgabenergebnisse im JSON-Format lesen

Verwende `sotto task run <task> --env <environment> --json`, um das Ausführungsergebnis zu erhalten. Beide JSON-Befehle erfordern `--env` und geben die fünf oben gezeigten Felder aus. Prüfe den Prozessstatus von Sotto und verwende `reason` für automatisierte Entscheidungen. Der Grund `locked` bedeutet, dass die Entwicklerin oder der Entwickler den Tresor separat entsperren muss. Diagnosemeldungen erscheinen auf der Standardfehlerausgabe. Fehler des Argumentparsers können auftreten, bevor JSON verfügbar ist.

Das JSON-Feld `exit_code` enthält den Exit-Code des Kindprozesses, sofern er verfügbar ist. Bei der Ausführung mit JSON-Ausgabe wird die Ausgabe des Kindprozesses verworfen.

### Ergebnisse der Aufgabenausführung verstehen

Prüfe nach den Vorabprüfungen das Feld `status`, um zu sehen, was passiert ist. In diesem Beispiel hat die freigegebene Aufgabe `verify` das Zeitlimit von einer Sekunde überschritten. Sotto wurde mit Exit-Code 1 beendet.

```console
$ sotto task run verify --env dev --json
{"environment":"dev","exit_code":null,"reason":"timed_out","status":"timed_out","task":"verify"}
```

In einem zweiten Testfall war das freigegebene Programm vorhanden, aber der zugehörige Interpreter fehlte. Sotto konnte den Kindprozess nicht starten und wurde erneut mit Exit-Code 1 beendet.

```console
$ sotto task run verify --env dev --json
{"environment":"dev","exit_code":null,"reason":"could_not_start","status":"could_not_start","task":"verify"}
```

Endet der Kindprozess mit Exit-Code 17, enthält das Ergebnis dagegen `status: failed` und `exit_code: 17`. Der Sotto-Prozess endet weiterhin mit Exit-Code 1. Bei `wait_failed` wurde der Kindprozess gestartet, aber Sotto konnte nicht ermitteln, wie er endete. Prüfe vor einem erneuten Versuch, ob die Ausführung bereits Auswirkungen hatte. Die CLI meldet `wait_failed` sowohl in `status` als auch in `reason`. Das Feld `exit_code` hat den Wert null.

Wenn du während der Ausführung in der CLI Strg+C drückst, kann der Status `cancelled` erscheinen. Das bedeutet, dass der Runner eine Abbruchanforderung erhalten hat. Die CLI endet mit Exit-Code 1 und meldet `cancelled` sowohl in `status` als auch in `reason`. Das Feld `exit_code` hat den Wert null.

Wenn MCP eine laufende Anfrage abbricht, sendet es keine Antwort. Hat der Runner den Abbruch protokolliert, zeigt `sotto task history --source mcp --json` ihn an. Hier sind ausgewählte Felder aus einem Testlauf.

```json
{"task_name":"slow","environment":"dev","source":"mcp","status":"cancelled","exit_code":null}
```

Schlägt das Warten auf das Ende des Kindprozesses fehl, gibt MCP `isError: true` und ein `structuredContent`\-Objekt zurück. Es enthält `status: wait_failed`, den Wert null für `exit_code` und eine Zusammenfassung. Wird das Ergebnis im Aufgabenverlauf gespeichert, erscheint es dort ebenfalls mit dem Status `wait_failed`.

Über MCP kannst du `run_task` den optionalen booleschen Wert `include_reason: true` übergeben, um bei einem Ergebnis mit dem Status `error` ein Feld `reason` zu erhalten. Bestehende Aufrufer können das Argument weglassen und erhalten weiterhin das bisherige Ergebnisformat. Ausführungsergebnisse wie `failed` und `timed_out` haben bereits eigene Statuswerte.

### Aufgabenverlauf lesen

Führe `sotto task history --json` in einer lokalen Arbeitskopie des Projekts aus, um die jüngsten lokalen Ausführungen anzuzeigen. In diesem Beispiel wurden die beiden synthetischen Ausführungen in derselben Millisekunde abgeschlossen.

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

`finished_at_ms` gibt die Anzahl der Millisekunden seit der Unix-Epoche an. Die Ausführungen sind nach Abschlusszeit sortiert, die jüngste zuerst. Bei gleichen Zeitstempeln steht der Datensatz mit der höheren `id` zuerst. `duration_ms` gibt die verstrichene Zeit in Millisekunden an. Ein Nullwert für `exit_code` bedeutet, dass kein Exit-Code des Kindprozesses verfügbar war. Das Ergebnis steht in `status`.

```sh
sotto task history test --json
sotto task history --source cli --json
sotto task history --source mcp --json
sotto task history --limit 5 --json
```

Der erste Befehl wählt die Aufgabe namens `test` aus. Die nächsten beiden wählen Ausführungen aus, die über die CLI beziehungsweise über MCP gestartet wurden. Ältere Datensätze mit einem Nullwert für `source` entsprechen keinem der beiden Filter. `session_id` identifiziert die festgelegte Sitzung und hat bei Ausführungen ohne festgelegte Sitzung sowie bei älteren Datensätzen ohne Sitzungsmetadaten einen Nullwert.

Die Filter werden vor der Begrenzung angewendet. Standardmäßig gibt der Befehl bis zu 20 Ausführungen zurück. `--limit` akzeptiert Werte von 1 bis 1.000. Bei sechs passenden Ausführungen gibt der letzte Befehl die fünf jüngsten zurück und lässt die älteste aus. Gibt es keine Treffer, lautet die JSON-Ausgabe `[]`.

## Eine Vorlage für einen Dienst erstellen

Angenommen, die Staging-Umgebung enthält `WEB_PORT`, `WEB_ORIGIN` und `WORKER_QUEUE`. Verwende in einem entsperrten Projekt eine neue Datei für den Webdienst, da die Shell eine bestehende Datei auch dann leert, wenn Sotto fehlschlägt.

```sh
sotto env template --env staging --prefix WEB_ > .env.web.example
```

Sotto schreibt die passenden Namen in alphabetischer Reihenfolge, ohne ihre Werte zu lesen.

```dotenv
WEB_ORIGIN=
WEB_PORT=
```

Das Präfix wird wörtlich ausgewertet, wobei Groß- und Kleinschreibung unterschieden werden. Nur passende Namen müssen gültige dotenv-Schlüssel sein. Ein leeres Präfix führt zu einem Fehler. Gibt es keine passenden Namen, ist der Befehl erfolgreich und erzeugt eine leere Datei. Wenn dein Dienst mindestens einen Namen benötigt, prüfe vor der Verwendung der Vorlage sowohl den Exit-Code als auch die Dateigröße.

## Eine Vorlage mit einem Maschinen-Token prüfen

`sotto check` vergleicht eine dotenv-Vorlage mit deiner lokalen Umgebung. Auf einem CI- oder Deployment-Runner, der nur ein Maschinen-Token hat, ergänzt du `--machine`, um die Vorlage mit der Umgebung des Tokens zu vergleichen:

```sh
sotto check --machine .env.example --json
sotto check --machine --stdin --json < .env.example
```

Setze sowohl `SOTTO_TOKEN` als auch `SOTTO_SERVER`. Eine gespeicherte Anmeldung und der gehostete Standardserver werden nie verwendet. Das Token legt die Umgebung fest, daher wird `--env` abgelehnt. Ohne `--machine` prüft `sotto check` die lokale Umgebung, auch wenn `SOTTO_TOKEN` gesetzt ist. Releases bis einschließlich 0.15.0 kennen `--machine` nicht.

In GitHub Actions verwendet [Sotto Check](https://github.com/getsotto/sotto-action/tree/v1.2.0/check) v1.2.0 die CLI v0.16.0. Nach einem gültigen Vergleich gibt die Action nur `missing-count` aus. Bei einem positiven Wert schlägt der Schritt fehl. Bei einem Betriebsfehler schlägt er ohne Ausgabe einer Anzahl fehl.

Werte den Bericht auf stdout zusammen mit dem Exit-Code aus:

|Standardausgabe|Exit-Code|Bedeutung|
|---------------|---------|---------|
|`{"missing":[]}`|0|Alle benötigten Namen sind vorhanden.|
|`{"missing":["API_KEY"]}`|1|Die aufgeführten Namen fehlen.|
|Leer|Nicht 0|Der Vergleich hat nicht stattgefunden.|

Ein abgelehntes Token oder eine fehlerhafte Vorlage endet ebenfalls mit 1. Werte einen Lauf deshalb nur dann als fehlende Konfiguration, wenn stdout einen Bericht enthält. Die Diagnosemeldung geht an stderr.

Verglichen werden nur Namen. Secret-Werte werden nicht entschlüsselt, zusätzliche Einträge werden ignoriert, und eine bestandene Prüfung sagt nichts darüber aus, ob ein Wert richtig oder aktuell ist. Ein bald ablaufendes Token gibt eine Warnung auf stderr aus, ohne den Exit-Code zu ändern.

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
