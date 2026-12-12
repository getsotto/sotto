# Transférer la facturation d’un compte personnel à une organisation

Si vous payez votre compte personnel Sotto Cloud, vous pouvez demander à une organisation d’en prendre en charge la facturation. Ce guide décrit la démarche dans l’interface web de Sotto Cloud. Les serveurs auto-hébergés ne sont pas concernés, car la facturation du service hébergé ne s’y applique pas.

Les noms et l’adresse utilisés dans l’exemple (Example Studio Ltd, Priya Shah et alex@example.com) sont fictifs.

## Avant de commencer

- Connectez-vous à Sotto Cloud et ouvrez la page **Cloud account** à l’adresse `/cloud` (par exemple `https://getsotto.co.uk/cloud`).
- Vous devez être membre de l’organisation qui prendra en charge le paiement. Vous pouvez lancer la demande sans être propriétaire ni administrateur.
- Un propriétaire ou un administrateur doit répondre au nom de l’organisation. Si vous exercez vous-même ce rôle, consultez la troisième étape de la demande.
- La rubrique **Change who pays** apparaît uniquement si vous payez personnellement votre abonnement et que votre compte est à jour de paiement ou qu’une régularisation est en cours au renouvellement. Son absence indique simplement que cette option est indisponible dans l’état actuel de votre compte.
- Le serveur doit aussi prendre en charge les transferts de facturation. Dans le cas contraire, la page affiche « Payer transfers are not available on this server. »

## 1. Lancer la demande

1. Sur la page **Cloud account**, repérez la rubrique **Change who pays**. Elle précise que l’organisation prendra en charge la facturation au prochain renouvellement. Le payeur actuel reste responsable du paiement jusqu’à la fin de la période déjà réglée. Aucun avoir ne sera émis en cours de période.
1. Dans la liste des organisations, sélectionnez **Choose an organisation you belong to**, puis choisissez celle qui prendra en charge le paiement.
1. Dans la liste suivante, choisissez le propriétaire ou l’administrateur qui répondra à la demande. Si vous administrez aussi l’organisation, sélectionnez **I also administer this organisation** pour pouvoir répondre vous-même.
1. Sélectionnez **Review payer transfer**. Sotto affiche un devis, par exemple « At renewal on (date), the organisation would pay (amount) per (interval). No mid-term credit is due. » Il indique la date de renouvellement, le montant et la fréquence de facturation. Si un tarif fondateur s’applique à cette échéance, le devis le précise. À ce stade, aucune demande n’a été envoyée. Sélectionnez **Cancel** pour revenir en arrière.
1. Sélectionnez **Send request for acceptance**.

Dans cet exemple, Alex (alex@example.com) choisit l’organisation Example Studio Ltd et désigne Priya Shah, qui en est administratrice, pour répondre. Alex consulte le devis, puis envoie la demande.

## 2. Répondre au nom de l’organisation

La personne désignée ouvre la page **Cloud account** et accède à la rubrique **Payer transfers**. La demande porte la mention **Incoming request** pour la personne qui doit y répondre et **Outgoing request** pour celle qui l’a envoyée.

- Tant que la demande reçue est en attente, l’administrateur peut l’accepter avec **Accept transfer request** ou la refuser avec **Decline request**.
- Tant que la demande envoyée est en attente, la personne qui l’a lancée peut la retirer avec **Withdraw request**.

Ces boutons restent visibles tant que la demande attend une réponse et que l’invitation est valide. Ils disparaissent dès que la demande est acceptée, refusée ou retirée, ou que l’invitation expire.

## 3. Comprendre les états du transfert

|Étape|Message affiché|Signification|
|-----|---------------|-------------|
|Demande envoyée|« Transfer request sent. The other payer must accept it; no billing change has happened yet. » Puis « Waiting for the other payer to respond. »|L’invitation attend une réponse. La facturation reste inchangée.|
|Demande acceptée, transfert en préparation|« Accepted. The billing change is being prepared; it is not complete yet. » Puis « The change is being prepared for the renewal date. » et « Payment is recorded and the payer handover is being verified. »|L’administrateur a donné son accord. Sotto prépare et vérifie le transfert. Le payeur reste le même pour le moment.|
|Transfert terminé|« Payer change completed after provider verification. »|L’organisation prend désormais en charge le paiement.|

L’acceptation lance la préparation du transfert. La page rappelle à quel moment le changement prend effet et qui paie jusque-là.

- Le changement prend effet au renouvellement.
- Le payeur actuel reste responsable du paiement jusqu’à la fin de la période déjà réglée.
- Ce transfert ne donne lieu à aucun avoir en cours de période.

Vous pouvez également voir les messages suivants.

- « This request ended without changing the payer. » La demande n’a pas abouti et la facturation reste inchangée.
- « This invitation expired without changing the payer. » Personne n’a répondu à l’invitation dans le délai imparti.
- « The previous payer is being restored after a payment issue. » Un problème de paiement est survenu et la facturation est en cours de réattribution au payeur précédent.

## 4. Suivre le transfert et résoudre les problèmes

- Sélectionnez **Refresh transfers** dans la rubrique **Payer transfers** pour afficher le dernier état du transfert.
- Chaque invitation a une date limite de réponse. L’administrateur doit répondre avant cette échéance. Si l’invitation expire, la page affiche « This invitation expired at the renewal boundary. Ask the initiator to start a new request. » Pour envoyer une nouvelle invitation, relancez la demande depuis **Change who pays**.
- Si la page affiche « The billing terms changed. Refresh the page and request a new quote. », rechargez-la et consultez le nouveau devis avant d’envoyer la demande.
- Si la page affiche « The transfer service is temporarily unavailable. Try again shortly. », patientez un peu avant de réessayer.
- Si la page affiche « This transfer needs support review. It will not continue automatically. », contactez l’assistance Sotto avant de modifier à nouveau la facturation.
- Aucun délai de réalisation n’est garanti. Si le transfert reste en préparation, actualisez son état un peu plus tard. S’il n’avance toujours pas, contactez l’assistance Sotto.
