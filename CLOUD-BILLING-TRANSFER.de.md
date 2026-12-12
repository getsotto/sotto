# Die Abrechnung für dein persönliches Konto an eine Organisation übertragen

Wenn du dein persönliches Sotto-Cloud-Konto bisher selbst bezahlst, kannst du eine Organisation bitten, die Zahlung zu übernehmen. Diese Anleitung beschreibt den Ablauf in der Weboberfläche von Sotto Cloud. Für selbst gehostete Server fällt keine Cloud-Abrechnung an.

Die Angaben im Beispiel (Example Studio Ltd, Priya Shah und alex@example.com) sind frei erfunden.

## Bevor du beginnst

- Melde dich bei Sotto Cloud an und öffne die Seite **Cloud account** unter `/cloud` (zum Beispiel `https://getsotto.co.uk/cloud`).
- Du musst Mitglied der Organisation sein, die künftig zahlen soll. Um die Anfrage zu stellen, brauchst du weder Eigentümer- noch Administratorrechte.
- Für die Organisation muss jemand mit Eigentümer- oder Administratorrechten antworten. Hast du diese Rechte selbst, kannst du im dritten Schritt der Anfrage die entsprechende Option auswählen.
- Der Abschnitt **Change who pays** erscheint nur, wenn du selbst zahlst und dein Konto für den aktuellen Zeitraum bezahlt ist oder eine fehlgeschlagene Verlängerungszahlung nachgeholt wird. Fehlt der Abschnitt, ist diese Option im aktuellen Kontostatus nicht verfügbar. Das allein deutet auf keinen Fehler hin.
- Auch der Server muss den Wechsel unterstützen. Andernfalls erscheint die Meldung „Payer transfers are not available on this server.“

## 1. Die Anfrage stellen

1. Öffne auf der Seite **Cloud account** den Abschnitt **Change who pays**. Dort steht, dass die Organisation die Zahlung bei der nächsten Verlängerung übernimmt. Bis zum Ende des bezahlten Zeitraums ist weiterhin der bisherige Zahler verantwortlich. Für die verbleibende Laufzeit gibt es keine Gutschrift.
1. Öffne die Organisationsauswahl über **Choose an organisation you belong to** und wähle die Organisation, die künftig zahlen soll.
1. Wähle in der nächsten Liste die Person mit Eigentümer- oder Administratorrechten aus, die auf die Anfrage antworten soll. Wenn du die Organisation selbst verwaltest, kannst du auch selbst antworten. Wähle dafür **I also administer this organisation**. In diesem Fall brauchst du keine zweite Person.
1. Wähle **Review payer transfer**. Sotto zeigt ein Angebot mit dem Verlängerungsdatum, dem Betrag und dem Abrechnungsintervall an, etwa „At renewal on (date), the organisation would pay (amount) per (interval). No mid-term credit is due.“ Gilt bei dieser Verlängerung ein Gründertarif, steht das im Angebot. Zu diesem Zeitpunkt wurde noch keine Anfrage verschickt. Mit **Cancel** kehrst du zurück.
1. Wähle **Send request for acceptance**.

Im Beispiel wählt Alex (alex@example.com) die Organisation Example Studio Ltd aus. Als Ansprechperson gibt Alex Priya Shah an, die dort Administratorin ist. Alex prüft das Angebot und sendet die Anfrage.

## 2. Auf die Anfrage antworten

Die ausgewählte Person öffnet die Seite **Cloud account** und sucht den Abschnitt **Payer transfers**. Für die Person, die antworten soll, ist die Anfrage als **Incoming request** gekennzeichnet. Wer sie gestellt hat, sieht **Outgoing request**.

- Solange eine eingehende Anfrage offen ist, kann die zuständige Person sie mit **Accept transfer request** annehmen oder mit **Decline request** ablehnen.
- Wer eine Anfrage gestellt hat, kann sie mit **Withdraw request** zurückziehen, solange die Antwort aussteht.

Die Schaltflächen sind nur sichtbar, solange die Antwort aussteht und die Einladung gültig ist. Sie verschwinden, sobald die Anfrage angenommen, abgelehnt oder zurückgezogen wurde oder die Einladung abgelaufen ist.

## 3. Die Statusmeldungen verstehen

|Phase|Meldung auf der Seite|Bedeutung|
|-----|---------------------|---------|
|Anfrage gesendet|„Transfer request sent. The other payer must accept it; no billing change has happened yet.“ Später erscheint „Waiting for the other payer to respond.“|Die Antwort auf die Einladung steht aus. An der Abrechnung hat sich nichts geändert.|
|Anfrage angenommen, Wechsel in Vorbereitung|„Accepted. The billing change is being prepared; it is not complete yet.“ Danach erscheinen „The change is being prepared for the renewal date.“ und „Payment is recorded and the payer handover is being verified.“|Die zuständige Person hat zugestimmt. Sotto bereitet den Wechsel vor und prüft ihn. Noch ist der bisherige Zahler verantwortlich.|
|Wechsel abgeschlossen|„Payer change completed after provider verification.“|Die Organisation hat die Zahlung übernommen.|

Mit der Annahme der Anfrage beginnt die Vorbereitung des Wechsels. Die Seite erklärt, wann er wirksam wird und wer bis dahin zahlt.

- Der Wechsel wird bei der Verlängerung wirksam.
- Der bisherige Zahler bleibt bis zum Ende des bezahlten Zeitraums verantwortlich.
- Für die verbleibende Laufzeit wird bei diesem Wechsel keine Gutschrift erteilt.

Außerdem können folgende Meldungen erscheinen.

- „This request ended without changing the payer.“ Die Anfrage wurde beendet. Die Abrechnung bleibt unverändert.
- „This invitation expired without changing the payer.“ Auf die Einladung wurde nicht rechtzeitig geantwortet.
- „The previous payer is being restored after a payment issue.“ Bei der Zahlung ist ein Problem aufgetreten. Die Abrechnung wird wieder dem bisherigen Zahler zugeordnet.

## 4. Den Fortschritt prüfen und Probleme beheben

- Wähle im Abschnitt **Payer transfers** die Schaltfläche **Refresh transfers**, um den aktuellen Stand abzurufen.
- Jede Einladung hat eine Antwortfrist. Die zuständige Person muss vor Ablauf dieser Frist antworten. Danach erscheint „This invitation expired at the renewal boundary. Ask the initiator to start a new request.“ Wer die Anfrage gestellt hat, kann unter **Change who pays** eine neue Einladung versenden.
- Erscheint „The billing terms changed. Refresh the page and request a new quote.“, lade die Seite neu und prüfe das neue Angebot, bevor du die Anfrage sendest.
- Erscheint „The transfer service is temporarily unavailable. Try again shortly.“, warte kurz und versuche es erneut.
- Erscheint „This transfer needs support review. It will not continue automatically.“, wende dich an den Sotto-Support, bevor du weitere Änderungen an der Abrechnung vornimmst.
- Für den Abschluss des Wechsels gibt es keine garantierte Frist. Bleibt der Wechsel in Vorbereitung, rufe den Status später erneut ab. Ändert sich weiterhin nichts, wende dich an den Sotto-Support.
