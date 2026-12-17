# Eine lokale Version eines Secrets wiederherstellen

Im Dashboard kannst du frühere Versionen ansehen, die auf diesem Gerät gespeichert sind. Du brauchst ein initialisiertes Projekt, eine lokale Identität und einen entsperrten Speicher. Das funktioniert auch offline und ohne Anmeldung am Server. Lies dazu den Abschnitt [Dashboard öffnen](README.de.md#interaktives-dashboard).

Wähle die richtige Umgebung und ein Secret wie `DEMO_API_KEY` aus. Drücke dann `h`, um den Verlauf zu öffnen. Hier erscheinen nur die auf diesem Gerät gespeicherten Versionen. Für Versionen auf dem Server gibt es eine eigene [Anleitung zum Serververlauf](README.de.md#eine-frühere-secret-version-wiederherstellen).

## Versionen durchsuchen

Beim Öffnen des Verlaufs sind die Werte ausgeblendet. Im Dialogfenster stehen dir folgende Tasten zur Verfügung.

- Wähle mit den Pfeiltasten oder mit `j` und `k` eine Version aus.
- Drücke `r` oder die Leertaste, um die Werte ein- oder auszublenden.
- Drücke `c`, um den ausgewählten Wert zu kopieren. Der Wert muss als UTF-8-Text lesbar sein und die Zwischenablage muss funktionieren.
- Drücke `Esc` oder `q`, um den Verlauf zu schließen, ohne etwas wiederherzustellen.

## Eine Version wiederherstellen

Drücke `Enter` oder `b`, um die ausgewählte Version sofort wiederherzustellen. Beide Tasten ändern den Wert des Secrets ohne Rückfrage. Wenn du den Wert nur ansehen möchtest, blende ihn ein.

Sotto speichert den gewählten Wert als neue lokale Version. Die bisherigen Versionen bleiben erhalten. Nach erfolgreicher Wiederherstellung schließt sich das Dialogfenster. Eine Statusmeldung zeigt die neue Versionsnummer an. Eine unlesbare Version lässt sich nicht wiederherstellen. Auch ein erneuter Versuch garantiert keine Wiederherstellung.

Die Wiederherstellung ändert nur den lokalen Wert. Wenn du die Änderung synchronisieren möchtest, beende das Dashboard und sende sie aus derselben Umgebung an den Server. Ein Umgebungswechsel im Dashboard ändert die Standardumgebung des Projekts nicht. Gib die gewünschte Umgebung beim Senden daher bei Bedarf ausdrücklich an. Weitere Informationen findest du unter [Umgebung auswählen](README.de.md#umgebungen) und [Anmelden und Änderungen senden](README.de.md#schnellstart).
