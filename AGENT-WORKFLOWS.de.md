# Projektaufgaben mit einem lokalen Agenten ausführen

Über einen MCP-Server kann Sotto einem lokalen Coding-Agenten die im Projekt deklarierten Aufgaben bereitstellen. Der Server kommuniziert über die Standardein- und -ausgabe. Der Agent kann Aufgabennamen abfragen und die Ausführung einer freigegebenen Aufgabe anfordern. Er kann weder Befehle und Argumente noch Namen oder Werte von Secrets übergeben. Diese Anleitung beschreibt das aktuelle Verhalten der CLI. Falls ein Befehl fehlt, prüfe mit `sotto --help`, welche Befehle deine installierte Sotto-Version unterstützt.

Try the [disposable reference project](examples/agent-onboarding/README.md) with synthetic data in a separate OS user or disposable VM before connecting a project with real credentials. Sotto shares OS keychain credentials across data directories within the same credential store. The reusable [Sotto agent skill](skills/sotto-agent-tasks/SKILL.md) guides task discovery and execution.

Informationen zur Textauswertung in einer isolierten Sandbox findest du unter [Lokaler Modellbroker](MODEL-BROKER.md).

## Sicherheitsgrenzen

Mit der Freigabe einer Aufgabe erlaubst du dem aktuellen Projektcode, mit den Secrets einer bestimmten Sotto-Umgebung im Klartext zu arbeiten. Die Aufgabe kann diese Secrets lesen, versenden, ausgeben, umwandeln oder auf andere Weise offenlegen. Sotto führt Aufgaben ohne Sandbox aus. Gib eine Aufgabe nur frei, wenn du der Arbeitskopie des Projekts, ihrem Code und ihren Abhängigkeiten vertraust.

Sotto speichert Freigaben in deinen lokalen Benutzerdaten außerhalb der Arbeitskopie des Projekts. Jede Freigabe gilt für ein bestimmtes Projekt, eine Aufgabendeklaration, den ermittelten Pfad zur ausführbaren Datei und eine Umgebung. Änderst du Felder, die sich auf die Ausführung auswirken, oder wird die ausführbare Datei unter einem anderen Pfad gefunden, musst du die Aufgabe erneut freigeben. Die Aufgabendatei im Repository legt fest, welche Aufgaben ein Agent anfordern kann. Allein dadurch erhält er keinen Zugriff auf Secrets.

Der Aufgabenprozess erhält die Secrets der ausgewählten Umgebung als Umgebungsvariablen. Sotto verwirft die Standardausgabe und die Standardfehlerausgabe der Aufgabe und erstellt einen eigenen Ergebnisbericht. Dadurch werden Secrets nicht unkenntlich gemacht. Der Projektcode kann sie auf anderen Wegen offenlegen. Speichere niemals Secret-Werte in der Aufgabendatei oder in der Freigabedatenbank.

## Eine Aufgabe deklarieren

Falls dieses Verzeichnis noch kein Sotto-Projekt ist, führe zuerst `sotto init` aus. Lege im Stammverzeichnis des Projekts die Datei `sotto.tasks.toml` an. Das folgende Beispiel stellt das vorhandene Testskript des Projekts (`npm test`) in der Umgebung `dev` bereit.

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

Die Datei verwendet TOML und enthält `version = 1` sowie mindestens einen Eintrag vom Typ `[[task]]`. Jede Aufgabe hat einen eindeutigen Namen in Kleinbuchstaben, eine Beschreibung, eine festgelegte ausführbare Datei, eine geordnete Liste von Argumenten (`args`) und mindestens eine zulässige Umgebung (`environments`). Im optionalen Feld `working_directory` kannst du einen absoluten Pfad oder einen Pfad relativ zum Projektstamm angeben. Ohne diese Angabe ist der Projektstamm das Arbeitsverzeichnis. Für das optionale Feld `timeout_seconds` sind Werte zwischen 1 und 3600 zulässig. Lässt du es weg, darf die Aufgabe bis zu 600 Sekunden laufen. Die Validierung weist unbekannte Felder und ungültige Deklarationen zurück. Gib Befehle und Argumente so an, dass sie bei der Codeprüfung sichtbar sind. Trage keine Secrets in die Datei ein.

Version 1 übergibt alle Secrets und erbt die Umgebung des Elternprozesses. Setze `version = 2` und füge jeder Aufgabe eine Tabelle `[task.permissions]` hinzu, um den Zugriff zu begrenzen. Verwende nur die tatsächlichen Namen der Secrets, nie ihre Werte. Die Namen sind im Checkout sichtbar. Mit `secrets = []` erhält die Aufgabe keine Secrets. Fehlende oder unbrauchbare Einträge verhindern die Ausführung. Der Tresor muss entsperrt sein.

```toml
[task.permissions]
secrets = ["TEST_DATABASE_URL"]
inherit_environment = false
```

Version 2 entfernt standardmässig geerbte Variablen. Prüfe, ob das Programm ohne deine Einstellungen für `PATH` und das Benutzerverzeichnis läuft. Setze `inherit_environment = true` nur, wenn du der Aufgabe weitere Umgebungsvariablen anvertrauen kannst. Sie können Zugangsdaten enthalten. Sotto entfernt in beiden Versionen seine eigenen Zugangsdaten aus der Umgebung. Prüfe und genehmige jede Änderung der Berechtigungen erneut.

Prüfe die Deklaration, bevor du die Aufgabe freigibst.

```sh
sotto task validate
```

So listest du die im Projekt deklarierten Aufgaben auf.

```sh
sotto task ls
sotto task ls --json
```

Das JSON-Array ist nach Aufgabennamen sortiert. Jeder Eintrag enthält den Aufgabennamen (`name`), eine Beschreibung (`description`) und die zulässigen Umgebungen (`environments`) in der Reihenfolge ihrer Deklaration. Den Befehl und eine Beispielausgabe findest du unter [CLI-Skripte](CLI-SCRIPTING.de.md#task-discovery-json).

## Aufgaben über die CLI freigeben und ausführen

Lege in Version 2 `approval` unter `[task.permissions]` fest. Der Standard `persistent` behält das Verhalten von Version 1 bei. Bei `once` bleibt die Freigabe nach Prüfungen und bei fehlgeschlagener Vorbereitung der Secrets erhalten. Ein Lauf verbraucht sie vor dem Start, auch wenn der Kindprozess nicht startet. Entsperre bei `session` den Tresor vor der Freigabe. Wenn du den Tresor sperrst oder die Sitzung abläuft, endet die Sitzung und ihre Freigaben werden ungültig. Ein weiterer Aufruf von `sotto unlock` während einer gültigen Sitzung ändert weder ihre Ablaufzeit noch ihre Freigaben. Führe bei einer Sitzung im alten Format vor der Freigabe zuerst `sotto lock` und dann `sotto unlock` aus. Abgelaufene Einträge können sichtbar bleiben.

Mit `always-ask` führst du die Aufgabe in einem interaktiven Terminal mit `sotto task run` ohne `--json` aus. Prüfe den Befehl jedes Mal. Dieser Modus speichert keine Freigabe und blockiert MCP und nicht interaktive Aufrufe. Das folgende Beispiel gilt für die übrigen Modi.

Wenn für eine mit `sotto mcp --session <id>` eingeschränkte MCP-Anfrage eine interaktive Freigabe nötig ist, verwende bei der Übergabe dieselbe ID. Führe `sotto task run <task> --env <environment> --session <id>` in einem interaktiven Terminal ohne `--json` aus. Lass die ID niemals weg. Lautet das Ergebnis `approval_unavailable`, prüfe vor einem erneuten Versuch mit derselben ID die Aufgabenfreigabe und die Sitzung.

Du erteilst die Freigabe lokal in einem interaktiven Terminal. Sotto zeigt die Projektidentität, den ermittelten Pfad zur ausführbaren Datei, alle Argumente, das Arbeitsverzeichnis, die Umgebung und die maximale Laufzeit an. Prüfe diese Angaben und lies den Sicherheitshinweis, bevor du die Freigabe bestätigst.

```sh
sotto unlock
sotto task approve test --env dev
```

Führe die Aufgabe in derselben Sitzung aus. Ist die Sitzung beendet, entsperre den Tresor erneut und erneuere vor dem Start die Sitzungsfreigabe.

```sh
sotto task run test --env dev
```

Die ausgewählte Umgebung muss in der Aufgabendeklaration stehen. Die CLI gibt einen von Sotto erzeugten Status und eine Zusammenfassung aus. Die Ausgabe des Kindprozesses wird verworfen. Ein Exit-Code ungleich null, eine Zeitüberschreitung, ein Abbruch oder ein fehlgeschlagener Start wird als Aufgabenfehler gemeldet.

Im Projektverzeichnis kannst du lokale Freigaben einsehen und widerrufen.

```sh
sotto task approvals
sotto task approvals --env dev
sotto task approvals --json
sotto task approvals --json --env staging
sotto task revoke test --env dev
```

Mit `--json` erhältst du ein Array der gespeicherten Freigaben mit den Feldern `task` und `environment`. Gibt es keine passenden Einträge, lautet die Ausgabe `[]`. Ohne `--env` werden die Freigaben aller für dieses Projekt gespeicherten Umgebungen aufgelistet, auch außerhalb der eingestellten Standardumgebung. Die Standardausgabe enthält ausschließlich JSON. Diagnosemeldungen erscheinen auf der Standardfehlerausgabe. Die Einträge sind an die Projekt-ID und den kanonischen Pfad des Projektstammverzeichnisses gebunden. Sie sind nach Aufgabenname und anschließend nach Umgebung sortiert. Ein Eintrag garantiert nicht, dass die Aufgabe gerade ausgeführt werden kann.

In diesem Beispiel sind für das Projekt drei Freigaben in zwei Umgebungen gespeichert.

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

Wenn du nach staging filterst, werden beide für diese Umgebung freigegebenen Aufgaben angezeigt.

```sh
sotto task approvals --json --env staging
```

```json
[
  {"environment": "staging", "task": "deploy"},
  {"environment": "staging", "task": "deploy-preview"}
]
```

Wenn du die Freigabe widerrufst, lässt sich die Aufgabe in dieser Umgebung weder über die CLI noch über MCP starten, bis du sie erneut freigibst. Änderst du die Aufgabendeklaration oder den ermittelten Pfad zur ausführbaren Datei, verliert die bisherige Freigabe ebenfalls ihre Gültigkeit.

## Einen MCP-Host anbinden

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

Bitte den Agenten, die Sotto-Aufgaben aufzulisten. Führe vor dem Start einer freigegebenen Aufgabe `sotto unlock` in einem separaten Terminal mit demselben lokalen Speicher aus. Der Server liest kein Passwort aus dem MCP-Eingabestrom. Die Auflistung funktioniert auch im gesperrten Zustand. Bei gesperrter oder abgelaufener Sitzung schlägt die Ausführung mit einem Hinweis zum Entsperren fehl.

To use the [skill](skills/sotto-agent-tasks/SKILL.md), copy its directory into `.agents/skills/` at the Codex project root or `.claude/skills/` at the Claude Code project root and start a fresh session. With another host, load `SKILL.md` as task instructions if the host supports that. The skill assumes MCP is already connected. For example, ask it to list the tasks, then ask it to run `check-fixture` in `dev` if you are working through the synthetic example.

Sotto stellt zwei Werkzeuge bereit.

- `list_tasks` liefert die Namen und Beschreibungen der deklarierten Aufgaben sowie die zulässigen Umgebungen. Das Werkzeug gibt weder den Freigabestatus noch Namen oder Werte von Secrets preis.
- `run_task` erwartet eine deklarierte Aufgabe (`task`) und eine zulässige Umgebung (`environment`). Befehle, Argumente und Secret-Werte lassen sich nicht übergeben. Bei Erfolg enthält die Antwort die Felder `task`, `environment`, `status`, `exit_code` sowie eine von Sotto erstellte Zusammenfassung im Feld `summary`. Die Ausgabe des Kindprozesses wird verworfen. Wenn das Schema das optionale boolesche Feld `include_reason` enthält, setze es auf `true`, um bei `status: "error"` einen stabilen Code in `reason` zu erhalten. `approval_required` bedeutet zum Beispiel, dass die Aufgabe eine lokale Freigabe oder interaktive Bestätigung erfordert. `environment_not_allowed` bedeutet, dass die Aufgabendeklaration diese Umgebung nicht zulässt. Ohne diese Option bleiben die Antwortfelder unverändert.

Für MCP-Protokollnachrichten verwendet der Server die Standardein- und -ausgabe. Starte ihn nicht über ein Programm, das eigene Meldungen auf die Standardausgabe schreibt. Zum Beenden drückst du Strg+C oder stoppst den Host. Sotto bricht laufende Aufgaben ab und wartet auf deren Ende, bevor es sich beendet.

## Fehlerbehebung

- **Kein Sotto-Projekt gefunden.** Führe den Befehl im Projektverzeichnis oder einem seiner Unterverzeichnisse aus. Prüfe, ob `sotto init` die Projektkonfiguration angelegt hat.
- **Aufgabendatei fehlt oder ist ungültig.** Erstelle oder korrigiere `sotto.tasks.toml` und führe anschließend `sotto task validate` oder `sotto task ls` aus. Sotto weist unbekannte Felder, doppelte Namen und nicht unterstützte Dateiversionen zurück.
- **Deklarationen und Freigaben prüfen.** Mit `sotto task ls` siehst du die in `sotto.tasks.toml` deklarierten Aufgaben. Mit `sotto task approvals` siehst du, welche davon lokal für welche Umgebungen freigegeben wurden.
- **Umgebung nicht zulässig.** Ergänze die Umgebung in der Liste `environments` der Aufgabe. Prüfe die Änderung und gib die Aufgabe für diese Umgebung erneut frei.
- **Keine gültige Freigabe.** Führe bei `always-ask` die Aufgabe in einem interaktiven Terminal mit `sotto task run` ohne `--json` aus. Prüfe bei den anderen Modi den angezeigten Befehl und führe `sotto task approve <name> --env <environment>` in einem interaktiven Terminal aus. Änderungen an der Deklaration oder am ermittelten Pfad der ausführbaren Datei erfordern eine neue Freigabe.
- **Tresor gesperrt oder Sitzung abgelaufen.** Führe `sotto unlock` in einem separaten Terminal aus und versuche es erneut. Über den MCP-Protokollkanal ist keine Passwortabfrage möglich.
- **Kein Terminal für die Freigabe verfügbar.** Führe den Freigabebefehl direkt in einem interaktiven Terminal aus. Sotto erteilt keine Freigaben über nicht interaktive Befehle oder MCP-Anfragen.
- **Zeitlimit überschritten.** Das Zeitlimit beträgt standardmäßig 600 Sekunden und lässt sich auf bis zu 3600 Sekunden erhöhen. Benötigt die Aufgabe ein anderes Limit, passe `timeout_seconds` in der Deklaration an. Prüfe die Änderung und gib die Aufgabe erneut frei.
- **MCP-Host findet das Projekt oder die ausführbare Datei nicht.** Lege den Projektstamm als Arbeitsverzeichnis des Hosts fest. Wenn du nur einen Programmnamen wie `npm` angibst, prüfe, ob der Host ihn über seinen `PATH` findet.

Die CLI und der Aufgabenrunner unterstützen die für die aktuelle Sotto-Version angegebenen Plattformen. Unter Unix beendet der Runner die Prozessgruppe. Unter Windows beendet er den direkten Kindprozess und wartet auf dessen Ende. Weitere Nachkommen können weiterlaufen.
