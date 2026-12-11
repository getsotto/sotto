# Restaurer une version locale d’un secret

Le tableau de bord permet de consulter les versions antérieures enregistrées sur cet appareil. Il vous faut un projet initialisé, une identité locale et un stockage déverrouillé. Vous pouvez consulter l’historique hors ligne, sans vous connecter au serveur. Consultez la section [Ouvrir le tableau de bord](README.fr.md#tableau-de-bord-interactif).

Sélectionnez l’environnement voulu, choisissez un secret tel que `DEMO_API_KEY`, puis appuyez sur `h` pour ouvrir son historique. Seules les versions enregistrées sur cet appareil apparaissent. Pour les versions conservées sur le serveur, consultez le [guide de l’historique du serveur](README.fr.md#restaurer-une-ancienne-version-dun-secret).

## Parcourir les versions

À l’ouverture de l’historique, les valeurs sont masquées. Les raccourcis suivants sont disponibles dans la boîte de dialogue.

- Utilisez les flèches du clavier ou les touches `j` et `k` pour choisir une version.
- Appuyez sur `r` ou sur la barre d’espace pour afficher ou masquer les valeurs.
- Appuyez sur `c` pour copier la valeur sélectionnée. La valeur doit être lisible en UTF-8 et le presse-papiers doit fonctionner.
- Appuyez sur `Esc` ou `q` pour fermer l’historique sans rien restaurer.

## Restaurer une version

Appuyez sur `Enter` ou `b` pour restaurer immédiatement la version sélectionnée. Ces touches modifient la valeur du secret sans demander de confirmation. Pour simplement consulter la valeur, utilisez la commande d’affichage.

Sotto enregistre la valeur choisie comme une nouvelle version locale et conserve les versions précédentes. Une fois la restauration terminée, la boîte de dialogue se ferme et un message indique le nouveau numéro de version. Une version illisible ne peut pas être restaurée. Une nouvelle tentative ne garantit pas sa récupération.

La restauration modifie uniquement la copie locale. Pour synchroniser le changement, quittez le tableau de bord et envoyez la modification au serveur depuis le même environnement. Changer d’environnement dans le tableau de bord ne modifie pas l’environnement par défaut du projet. Précisez donc l’environnement lors de l’envoi si nécessaire. Consultez les sections [Choisir un environnement](README.fr.md#environnements) et [Se connecter et envoyer les modifications](README.fr.md#démarrage-rapide).
