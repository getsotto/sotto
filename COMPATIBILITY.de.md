# Kompatibilität von Sotto

Hier findest du die aktuelle CLI-Version, die Versionsanforderungen der von Sotto gepflegten Integrationen und die verfügbaren Testergebnisse für die einzelnen Plattformen. Nicht jede angegebene Zielplattform wurde mit der tatsächlichen CLI getestet. Die Ergebnisspalte nennt die durchgeführten Tests und verweist, soweit möglich, auf die zugehörigen Berichte.

## Referenzversion der CLI

Sotto v0.16.0 (noch nicht veröffentlicht) ermöglicht dotenv-Prüfungen mit Maschinentoken. Siehe die [Versionshinweise](release-notes/0.16.0.md).

Sotto v0.15.0 führt projektspezifische Aufgabenrichtlinien und Sitzungsinventare ein. Aktualisieren Sie alle Runner, bevor Sie sich auf die Projektrichtlinie verlassen. Siehe die [Anleitung zur Aktualisierung](release-notes/0.15.0.md).

Bei der Prüfung von Access war [v0.11.1](https://github.com/getsotto/sotto/releases/tag/v0.11.1) vom 25. November 2026 die neueste veröffentlichte CLI-Version. Sie enthält die lokalen MCP-Befehle aus [PR #624](https://github.com/getsotto/sotto/pull/624).

Der Veröffentlichungsworkflow erstellt Pakete für macOS auf Apple Silicon und Intel, Linux auf x86_64 und ARM64 sowie Windows auf x86_64. Die Build- und Testmatrix ist im [Workflow zur Veröffentlichung der CLI](.github/workflows/release.yml) festgelegt. Eine erfolgreiche Paketierung belegt für sich genommen noch nicht, dass alle interaktiven Funktionen und Schlüsselbundoperationen auf dem jeweiligen Betriebssystem funktionieren.

## HTTP-API von Sotto

Die CLI und die Webanwendung fordern mit dem Header `Sotto-API-Version: 1` die Hauptversion 1 an. Die API-Versionen sind unabhängig von den Versionsnummern von Sotto. Für Anfragen ohne diesen Header gilt standardmäßig Version 1, damit bestehende Clients weiterhin dieselben URLs verwenden können.

Um eine Bereitstellung zu prüfen, sieh dir die Antwortheader von `GET /server/info` an.

```sh
curl -i -H 'Sotto-API-Version: 1' "$SOTTO_SERVER/server/info"
```

Server mit Versionsunterstützung geben `Sotto-API-Version: 1` zurück und führen `Sotto-API-Version` in `Vary` auf. Ältere Server können den Anfrageheader ignorieren und den Antwortheader weglassen. Konfiguriere Reverse-Proxys so, dass sie beide Header weiterleiten, und gemeinsam genutzte Caches so, dass sie `Vary` berücksichtigen.

Nur der Wert `1` ist zulässig und darf nur einmal vorkommen. Bei leeren, wiederholten, durch Kommas getrennten oder nicht unterstützten Werten antwortet der Server vor der Ausführung mit HTTP 400 und `X-Sotto-Error-Code: bad_request`. Clients sollten unbekannte Antwortfelder ignorieren. Inkompatible Änderungen erfordern eine neue Hauptversion. Für Anfragen ohne Versionsangabe muss Version 1 der Standard bleiben.

Für Zustandsprüfungen, Verwaltungsrouten, Weiterleitungen bei der Anmeldung und Rückkehr von GitHub, Webhooks von Anbietern, Telemetrie und Sotto Access gelten eigene Schnittstellenverträge.

## Sotto Access

Die erste Revision des Hauptzweigs mit dem vollständigen Serververtrag in Version 1 und der Webnavigation ist `1cce26194223f004f3fec5441ef3bf1669cee1eb`. Die vorgeschlagene Version 0.12.0 verwendet dasselbe Schema. Die folgende Tabelle nennt die beiden Quellrevisionen für den Probelauf vor der Veröffentlichung.

|Komponente|Grundlage der Prüfung|
|----------|---------------------|
|Sotto-Server, Caddyfile, Webanwendung und OpenAPI|[Quellcode des Releasekandidaten 0.12.0](https://github.com/getsotto/sotto/tree/2fe07addec009aea8c1412d754073cb93d13c143)|
|Spring-Client für Access und Wiederherstellungstest|[Access-Quellcode](https://github.com/getsotto/sotto-access/tree/888d6dca3779fbd45069e506f64ee885d28a617b)|
|Maßgebliches Schema|[OpenAPI-Spezifikation für Version 1](https://github.com/getsotto/sotto/blob/2fe07addec009aea8c1412d754073cb93d13c143/contracts/access/v1.openapi.yaml), SHA256 `e2b65d53b324ec1e32464d12d726676cbf0cd46b1a29486dcd105d7341485327`|

Beim Upgrade-Test mit deaktiviertem Access wurde v0.11.1 gestartet, eine Sitzung angelegt und ein direkter Zugriff auf eine Umgebung erteilt. Anschließend wurde der Releasekandidat mit derselben PostgreSQL-16-Datenbank gestartet. Nach den Migrationen 77 bis 79 funktionierten die bestehende Sitzung und die Zugriffsberechtigung weiterhin. Auch eine neue Anmeldung und eine neue direkte Berechtigung waren möglich. Mit aktiviertem Access begann der Test bei der ersten Revision mit vollständiger Integration. Datenbank, URLs und Schlüssel blieben erhalten. Nach dem Upgrade wurden der ursprüngliche Verbindungsbeleg und die auf ihren Geltungsbereich beschränkten Zugangsdaten über Caddy geprüft. [Server-Upgrades nachvollziehen](scripts/access-protocol-fixture.md#rehearse-a-server-upgrade)

Verwende für die Spring-Prüfungen je eine separate Arbeitskopie der oben genannten Revisionen. Trage in der Access-Arbeitskopie unter `contracts/sotto/revision` den Commit des zu prüfenden Sotto-Kandidaten ein. Vor dem Serverstart prüft das Access-Testprogramm die Quellrevision und vergleicht beide Schemadateien. Führe die Prüfungen `--connections`, `--catalogue` und `--restore` mit der Sotto-Arbeitskopie und Caddy aus. Der Katalogtest prüft die Anmeldung im Browser und die Navigation zwischen Anfragen. Der Wiederherstellungstest prüft ein Datenbankarchiv, den Eigentümerwechsel und die endgültige Löschung. Ein eigener Playwright-Test prüft die Zuweisung eines Prüfers und die direkte Freigabe in verschiedenen Browsersitzungen. [Spring-Protokolltests](https://github.com/getsotto/sotto-access/blob/888d6dca3779fbd45069e506f64ee885d28a617b/docs/protocol-gate.md)

Für den separaten Anmeldetest mit `--application` in dieser Access-Revision benötigst du eine temporäre Access-Datenbank. Exportiere deren Verbindungsdaten als `SPRING_DATASOURCE_URL`, `SPRING_DATASOURCE_USERNAME` und `SPRING_DATASOURCE_PASSWORD` und führe den folgenden Befehl in der Access-Arbeitskopie aus. Die Testkonfiguration schließt die automatische Datenbankkonfiguration aus. Bei konfiguriertem Aussteller benötigt der Dienst für die Datenaufbewahrung jedoch JDBC. Durch die explizite Angabe der Datenquelle konnten alle vier Anmeldetests mit dem Releasekandidaten ausgeführt werden. [Testdatenbank einrichten](https://github.com/getsotto/sotto-access/blob/888d6dca3779fbd45069e506f64ee885d28a617b/docs/database.md)

```sh
SPRING_MAIN_SOURCES=org.springframework.boot.jdbc.autoconfigure.DataSourceAutoConfiguration \
  scripts/run-protocol-gate --application "$sotto_checkout" "$caddy"
```

Für Sicherungen selbst gehosteter Access-Installationen beträgt das Wiederherstellungsfenster 30 Tage. Falls auch Sotto wiederhergestellt werden muss, spiele das neueste kumulative Löschprotokoll ein, bevor du Anfragen zulässt. [Voraussetzungen für die Wiederherstellung von Sotto](deploy/ACCESS-ISSUER.md#check-connection-and-purge-status)

### Die veröffentlichten Versionen von Sotto und Access prüfen

Ermittle nach der Veröffentlichung der freigegebenen Sotto-Version den Commit, auf den das Tag `v0.12.0` verweist. Vergleiche die Datei `contracts/access/v1.openapi.yaml` aus diesem Commit mit der signierten Datei der Veröffentlichung und mit der Kopie in Access. Halte die Manifest-Digests der Images `ghcr.io/getsotto/sotto-server:v0.12.0` und `ghcr.io/getsotto/sotto-web:v0.12.0` fest. Die durch das Tag ausgelösten Workflows erstellen CLI, Vertrag und Images aus derselben Revision. Verwende die Digests und den getaggten Commit als feste Referenzen, wenn du das separat veröffentlichte Access-Image prüfst. [Veröffentlichungen prüfen](SECURITY.md#verifying-releases) · [Workflow für Images](.github/workflows/images.yml)

## Integrationen

Die folgenden Integrationen wurden am 1. November 2026 geprüft.

|Integration|CLI-Versionsanforderungen|Angegebene Plattformen|Testergebnisse und Einschränkungen|
|-----------|-------------------------|----------------------|----------------------------------|
|[Homebrew-Tap](https://github.com/getsotto/homebrew-tap)|Die Formel stellt derzeit v0.9.0 bereit. Nutzer erhalten die für die Formel geprüfte Version.|macOS 15 oder neuer. Apple Silicon ist die primäre Plattform. Intel wird nach Möglichkeit unterstützt und fällt bei Homebrew unter Tier 3.|Die Prüfungen der Formel und des Pakets decken macOS 15 und 26 auf Apple Silicon und Intel ab. Der Tap ist weiterhin eine Vorschau. Vor dem Start stehen die PR-Erstellung durch den Workflow, ein kontrollierter Aktualisierungs-PR durch den Bot und ein isolierter Funktionstest der Identität auf Apple Silicon aus. Auch der zeitgesteuerte Aktualisierungslauf und der Identitätstest auf Intel sind noch ungeprüft. Siehe den [Bericht zum Stand der Freigabe](https://github.com/getsotto/homebrew-tap/blob/main/releases/READINESS.md).|
|[VS-Code-Erweiterung](https://github.com/getsotto/sotto-vscode)|Erfordert Sotto CLI 0.9.0 oder neuer.|VS Code für den Desktop ab Version 1.85 unter macOS, Windows und Linux. Remote SSH, WSL, Entwicklungscontainer und VS Code für das Web werden nicht unterstützt.|Die Tests der Erweiterung bestehen auf allen drei Desktop-Betriebssystemen in gehosteten Umgebungen mit einer Test-CLI und VS Code 1.142.0. Ein Test mit der tatsächlichen CLI auf macOS endete vor dem Schlüsselbundzugriff mit dem erwarteten Fehler wegen einer fehlenden Identität. Ungeprüft sind die tatsächliche Entsperrabfrage, das Terminal-Echo, die angegebene Mindestversion von VS Code und das Verhalten der tatsächlichen CLI unter Windows und Linux. Die Erweiterung ist eine lokale Vorschau und noch nicht im Marketplace veröffentlicht. Siehe den [Bericht zu den Plattformtests](https://github.com/getsotto/sotto-vscode/blob/main/spike/RESULTS.md).|
|[GitHub Action](https://github.com/getsotto/sotto-action)|Wer den Workflow einrichtet, muss eine konkrete veröffentlichte CLI-Version im Format `vX.Y.Z` angeben. Die Action wählt weder automatisch die neueste CLI noch wechselt sie selbstständig auf neuere Versionen. Ihre CI testet derzeit mit CLI v0.15.0. Die erste Version mit allen Zielplattformen war v0.4.0.|Linux auf x86_64 und ARM64, macOS auf x86_64 und ARM64 sowie Windows auf x86_64.|Der Testworkflow der Action prüft die Installationswege für die Plattformen der Release-Matrix und Fehlerfälle auf Linux und Windows. Am 20. Dezember 2026 hat [Action PR #60](https://github.com/getsotto/sotto-action/pull/60) CLI v0.15.0 über den `PATH`\-Eintrag und die zurückgegebene `binary-path`\-Ausgabe auf allen fünf Zielen geprüft, einschliesslich nativem PowerShell unter Windows ([Lauf 50605023785](https://github.com/getsotto/sotto-action/actions/runs/50605023785)). Setup prüft und installiert nur die Binärdatei, sodass Abruf und Entschlüsselung erst im späteren Schritt `sotto run` oder `sotto export` erfolgen. Damit ist das Installationsverhalten für die festgelegte Version geprüft. Die Tests decken nicht jede CLI-Funktion auf jeder Plattform ab. Siehe den [Testworkflow der Action](https://github.com/getsotto/sotto-action/blob/main/.github/workflows/test.yml) und die [Plattformdokumentation](https://github.com/getsotto/sotto-action#inputs-and-outputs).|
|[Beispiel-Repository](https://github.com/getsotto/sotto-example)|Die Anleitung für den lokalen Einsatz von Sotto unter Linux verwendet für die Tests die feste CLI-Version v0.9.0. Daraus ergibt sich keine Mindestversion.|Beispiele in neun Programmiersprachen werden unter Linux, macOS und Windows geprüft.|Die Sprachbeispiele werden auf allen drei Betriebssystemen getestet. Der vollständige lokale CLI-Durchlauf (`status`, `init`, `env`, `set`, `ls`, `run`, `import` und `lock`/`unlock`) läuft auf Ubuntu mit einem temporären GNOME-Schlüsselbund. Er belegt weder das lokale CLI-Verhalten noch die Schlüsselbundfunktion unter macOS oder Windows. Siehe den [Workflow für die Beispiele](https://github.com/getsotto/sotto-example/blob/main/.github/workflows/check-examples.yml).|
|Lokales MCP|Erfordert eine CLI-Version mit `sotto mcp`. Der Befehl ist in v0.11.1 verfügbar.|Lokales MCP über die Standardein- und -ausgabe. Es ist kein bestimmter grafischer Agenten-Host zertifiziert. Aus den Zielplattformen der CLI allein lässt sich keine MCP-Unterstützung für jede Plattform ableiten.|Ein manueller Funktionstest mit einem Client über die Standardein- und -ausgabe lief mit synthetischen Secrets auf macOS 26.5.2 arm64 und der Quellrevision `153d85ab`. Geprüft wurden das separate Entsperren, der Ablauf der Sitzung, die Übergabe der Secrets und das Ausblenden der Kindprozessausgabe im MCP-Ergebnis. MCP-Funktionstests unter Linux und Windows sowie Tests mit grafischen Hosts stehen aus. Die [Anleitung für Agent-Aufgaben](AGENT-WORKFLOWS.de.md) beschreibt den unterstützten Ablauf und die Sicherheitsgrenzen.|

## Diese Seite aktuell halten

Aktualisiere diese Seite mit jeder CLI-Veröffentlichung und wenn sich die erforderliche CLI-Mindestversion, die angegebenen Plattformen oder die nachgewiesenen Testergebnisse einer Integration ändern. Belege Plattformangaben mit Tests der jeweiligen Integration oder mit dokumentierten manuellen Prüfungen. Ist eine Funktion nur im Quellcode auf `main` verfügbar, kennzeichne sie als unveröffentlicht, bis sie in einer veröffentlichten CLI enthalten ist.

Diese Seite dokumentiert die geprüfte Kompatibilität und stellt keine Sicherheitszertifizierung dar. Sotto hat Version 1.0 noch nicht erreicht und wurde keiner unabhängigen kryptografischen Prüfung unterzogen. Lies die [Sicherheitsrichtlinie](SECURITY.md), bevor du über den Einsatz entscheidest.
