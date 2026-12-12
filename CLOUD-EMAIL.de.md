# Eine E-Mail-Adresse für Cloud-Mitteilungen hinzufügen

Öffne `/cloud` auf deinem Sotto-Server, melde dich an und gehe zum Abschnitt **Lifecycle email**. Dein Tresor kann dabei gesperrt bleiben.

Ob du eine E-Mail-Adresse hinterlegst, entscheidest du selbst. Dein Zugriff auf den Tresor und deine Berechtigungen für die Abrechnung bleiben gleich. Über die Adresse kannst du deine Entschlüsselungsschlüssel nicht wiederherstellen. Bewahre dein Emergency Kit auf.

## Eine Adresse hinzufügen und bestätigen

1. Gib deine Adresse unter **Email address** ein und wähle **Send verification link**.
1. Öffne die Bestätigungs-E-Mail in deinem Posteingang und folge dem Link.
1. Achte auf der Cloud-Seite auf die Meldung **Email address verified.** Unter **Verified contact** sollte deine Adresse teilweise verdeckt angezeigt werden.

Die Meldung „If this address can be used, a verification message will arrive shortly“ bedeutet, dass deine Anfrage eingegangen ist. Um deine Adresse zu bestätigen, musst du noch dem Link in der E-Mail folgen.

Ist der Link ungültig oder abgelaufen, gib deine Adresse unter **Lifecycle email** erneut ein und fordere einen neuen Link an. Solange eine Anfrage offen ist, kann die Schaltfläche **Resend verification link** heißen.

## Eine Kontaktadresse entfernen

Wähle **Remove verified email**. Sobald die Adresse entfernt wurde, erscheint die Meldung **Lifecycle email contact removed.** Durch das Entfernen der Adresse wird weder dein Konto gelöscht noch dein Abonnement gekündigt.

## Den Versandstatus prüfen

Die Seite kann den Status der letzten Cloud-Mitteilung anzeigen. **Queued** bedeutet, dass die E-Mail auf den Versand wartet. **Accepted** bedeutet, dass der E-Mail-Dienst die Nachricht angenommen hat. Eine Bestätigung der Zustellung wird gesondert angezeigt.

Die Zustellung kann auch fehlgeschlagen oder vorübergehend ausgesetzt sein. Ist der Status unbekannt, prüfe deinen Posteingang. Falls die Adresse keine Nachrichten empfangen kann, wirst du auf der Seite möglicherweise aufgefordert, eine andere Adresse zu bestätigen. Verlass dich nicht darauf, dass eine Mitteilung zu einem bestimmten Zeitpunkt eintrifft.

Wenn du keine Adresse hinterlegen kannst, ist möglicherweise die Serverversion zu alt oder die Registrierung von E-Mail-Adressen ist deaktiviert. Wende dich an den Betreiber deiner Instanz. Die Konfiguration ist im [Betriebshandbuch](deploy/README.md#cloud-lifecycle-email-contacts) beschrieben. Lassen sich die Einstellungen nicht laden, wähle auf der Seite **Retry**.
