# Ajouter une adresse e-mail pour les notifications Cloud

Ouvrez `/cloud` sur votre serveur Sotto, connectez-vous et repérez la rubrique **Lifecycle email**. Vous pouvez laisser votre coffre verrouillé.

L’ajout d’une adresse e-mail est facultatif. Vos droits d’accès au coffre et vos droits de facturation restent les mêmes. Cette adresse ne permet pas de récupérer vos clés de déchiffrement. Conservez votre kit de secours (Emergency Kit).

## Ajouter et vérifier une adresse

1. Saisissez votre adresse dans le champ **Email address**, puis sélectionnez **Send verification link**.
1. Dans votre boîte de réception, ouvrez l’e-mail de vérification et suivez le lien.
1. Sur la page Cloud, vérifiez que le message **Email address verified.** s’affiche et que votre adresse apparaît en partie masquée à côté de **Verified contact**.

Le message « If this address can be used, a verification message will arrive shortly » indique que le serveur a reçu votre demande. Pour vérifier l’adresse, vous devez encore suivre le lien envoyé par e-mail.

Si le lien est invalide ou a expiré, revenez à la rubrique **Lifecycle email**, saisissez à nouveau votre adresse et demandez un nouveau lien. Tant qu’une demande est en attente, le bouton peut afficher **Resend verification link**.

## Supprimer une adresse de contact

Sélectionnez **Remove verified email**. Une fois l’adresse supprimée, la page affiche **Lifecycle email contact removed.** La suppression de l’adresse n’entraîne ni la suppression de votre compte ni la résiliation de votre abonnement.

## Consulter l’état d’un envoi

La page peut afficher l’état de la dernière notification par e-mail. **Queued** signifie que le message est en attente d’envoi. **Accepted** indique que le service de messagerie a accepté le message. La confirmation de sa remise au destinataire s’affiche séparément.

La page peut aussi signaler un échec ou une suspension de la remise. Si l’état de la remise est inconnu, consultez votre boîte de réception. Si votre adresse ne peut pas recevoir de messages, la page peut vous inviter à vérifier une autre adresse. L’heure de réception d’une notification n’est pas garantie.

Si vous ne pouvez pas ajouter d’adresse, il se peut que le serveur soit trop ancien ou que l’enregistrement des adresses soit désactivé. Contactez la personne qui administre votre instance. Le [guide d’administration](deploy/README.md#cloud-lifecycle-email-contacts) détaille la configuration. Si les paramètres ne se chargent pas, sélectionnez **Retry** sur la page.
