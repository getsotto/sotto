import type { Locale } from "../src/seo/help";

// The order here defines the directory. Each section also points to a longer
// walkthrough for readers who need the background to a particular answer.
export const guides = {
  setup: "cli-secret-manager",
  vault: "restore-sotto-secret-version",
  environments: "compare-and-copy-environments",
  scripts: "ci-cd-secret-manager",
  sharing: "share-secrets-securely",
  teams: "open-source-secret-manager",
  tasks: "ai-agent-secrets",
  agents: "sotto-mcp-setup",
  sync: "self-hosted-secret-management",
  cloud: "compare-secret-managers",
} as const;

export type Area = keyof typeof guides;
export const areas = Object.keys(guides) as Area[];

interface Labels {
  home: string;
  intro: string;
  languages: string;
  path: string;
  skip: string;
  search: string;
  hint: string;
  matches: string;
  empty: string;
  browse: string;
  example: string;
  check: string;
  source: string;
  version: string;
  related: string;
  guide: string;
  sections: Record<Area, [heading: string, description: string]>;
}

export const labels: Record<Locale, Labels> = {
  en: {
    home: "Help centre",
    intro: "Find a command, check what a message means or work through a problem with Sotto. Each answer includes an example and a way to check the result.",
    languages: "Languages",
    path: "You are here",
    skip: "Skip to content",
    search: "Search the answers",
    hint: "Try sotto pull or staging",
    matches: "Matching answers",
    empty: "No matches. Try a shorter command or a different word.",
    browse: "Browse answers",
    example: "Example",
    check: "What to check",
    source: "View source on GitHub",
    version: "The example follows the linked revision. Your installed version may differ.",
    related: "In this section",
    guide: "Developer guide",
    sections: {
      setup: ["Installation and sign-in", "Choose an installer, verify the CLI and resolve problems with your shell or sign-in."],
      vault: ["Local vault", "Start a project, protect your identity and manage individual values or files on your device."],
      environments: ["Environments and .env files", "Check which project is active, compare environments and move settings between them."],
      scripts: ["Scripts and CI", "Run a process with secrets, interpret command output and handle failures in automation."],
      sharing: ["Sharing links", "Choose viewing limits, open a shared secret and investigate a link that has stopped working."],
      teams: ["Teams and permissions", "Invite people to a project, review roles and control access to environments and tokens."],
      tasks: ["Project tasks", "Define and approve a command, validate its inputs and understand the result of a run."],
      agents: ["Agents and MCP", "Connect a coding assistant, inspect the tools it can use and manage delegated sessions."],
      sync: ["Sync and self-hosting", "Move work between devices, check server history and troubleshoot a self-hosted service."],
      cloud: ["Sotto Cloud", "Check contact verification, account status, billing responsibilities and export options."],
    },
  },
  de: {
    home: "Hilfe",
    intro: "Hier findest du Befehle, Erklärungen zu Meldungen und Lösungen für Probleme mit Sotto. Jede Antwort zeigt ein Beispiel und erklärt, wie du das Ergebnis prüfst.",
    languages: "Sprachen",
    path: "Aktueller Pfad",
    skip: "Zum Inhalt",
    search: "Antworten durchsuchen",
    hint: "Zum Beispiel sotto pull",
    matches: "Passende Antworten",
    empty: "Keine Treffer. Versuche es mit einem kürzeren Befehl oder einem anderen Wort.",
    browse: "Antworten anzeigen",
    example: "Beispiel",
    check: "Was du prüfen solltest",
    source: "Quelle auf GitHub ansehen",
    version: "Das Beispiel bezieht sich auf den verlinkten Stand. Deine installierte Version kann davon abweichen.",
    related: "In diesem Abschnitt",
    guide: "Anleitung auf Englisch",
    sections: {
      setup: ["Installation und Anmeldung", "Wähle die passende Installationsmethode, prüfe die CLI und löse Probleme mit der Shell oder der Anmeldung."],
      vault: ["Lokaler Tresor", "Lege ein Projekt an, schütze deine Identität und verwalte einzelne Werte oder Dateien auf deinem Gerät."],
      environments: ["Umgebungen und .env-Dateien", "Ermittle das aktive Projekt, vergleiche Umgebungen und übertrage Einstellungen."],
      scripts: ["Skripte und CI", "Starte einen Prozess mit Secrets, werte Befehlsausgaben aus und behandle Fehler in automatisierten Abläufen."],
      sharing: ["Freigabelinks", "Begrenze die Zahl der Aufrufe, öffne ein geteiltes Secret und finde heraus, warum ein Link nicht mehr funktioniert."],
      teams: ["Teams und Berechtigungen", "Lade Personen in ein Projekt ein, prüfe Rollen und verwalte den Zugriff auf Umgebungen und Tokens."],
      tasks: ["Projektaufgaben", "Definiere einen Befehl, gib ihn frei und prüfe die Eingaben und das Ergebnis der Ausführung."],
      agents: ["Agenten und MCP", "Verbinde einen Programmierassistenten, prüfe seine Werkzeuge und verwalte delegierte Sitzungen."],
      sync: ["Synchronisierung und Selbsthosting", "Wechsle zwischen Geräten, prüfe den Verlauf auf dem Server und behebe Fehler beim Betrieb deines eigenen Dienstes."],
      cloud: ["Sotto Cloud", "Prüfe die Bestätigung der Kontaktdaten, den Kontostatus, die Zuständigkeit für Rechnungen und die Exportoptionen."],
    },
  },
  es: {
    home: "Centro de ayuda",
    intro: "Busca un comando, averigua qué significa un mensaje o resuelve un problema con Sotto. Cada respuesta incluye un ejemplo y explica cómo comprobar el resultado.",
    languages: "Idiomas",
    path: "Ruta de navegación",
    skip: "Ir al contenido",
    search: "Buscar en las respuestas",
    hint: "Por ejemplo, sotto pull",
    matches: "Respuestas encontradas",
    empty: "No hay coincidencias. Prueba con un comando más corto u otra palabra.",
    browse: "Ver respuestas",
    example: "Ejemplo",
    check: "Qué comprobar",
    source: "Ver la fuente en GitHub",
    version: "El ejemplo corresponde a la revisión enlazada. Puede haber diferencias con la versión que tienes instalada.",
    related: "En esta sección",
    guide: "Guía en inglés",
    sections: {
      setup: ["Instalación e inicio de sesión", "Elige un instalador, comprueba la CLI y resuelve problemas con la terminal o el inicio de sesión."],
      vault: ["Bóveda local", "Crea un proyecto, protege tu identidad y gestiona valores o archivos en tu dispositivo."],
      environments: ["Entornos y archivos .env", "Identifica el proyecto activo, compara entornos y transfiere ajustes entre ellos."],
      scripts: ["Scripts e integración continua", "Ejecuta procesos con secretos, interpreta la salida de un comando y gestiona errores de automatización."],
      sharing: ["Enlaces para compartir", "Limita las visitas, abre un secreto compartido y averigua por qué un enlace ha dejado de funcionar."],
      teams: ["Equipos y permisos", "Invita a otras personas a un proyecto, revisa sus roles y controla el acceso a entornos y tokens."],
      tasks: ["Tareas del proyecto", "Define y aprueba un comando, valida los datos de entrada y comprueba el resultado de la ejecución."],
      agents: ["Agentes y MCP", "Conecta un asistente de programación, consulta sus herramientas y gestiona sesiones delegadas."],
      sync: ["Sincronización y alojamiento propio", "Cambia de dispositivo, consulta el historial del servidor y soluciona problemas de tu propia instalación."],
      cloud: ["Sotto Cloud", "Consulta la verificación del contacto, el estado de la cuenta, la responsabilidad de pago y las opciones de exportación."],
    },
  },
  fr: {
    home: "Centre d’aide",
    intro: "Retrouvez une commande, consultez la signification d’un message ou résolvez un problème avec Sotto. Chaque réponse présente un exemple et explique comment vérifier le résultat.",
    languages: "Langues",
    path: "Fil d’Ariane",
    skip: "Aller au contenu",
    search: "Rechercher dans les réponses",
    hint: "Par exemple, sotto pull",
    matches: "Réponses trouvées",
    empty: "Aucun résultat. Essayez une commande plus courte ou un autre terme.",
    browse: "Afficher les réponses",
    example: "Exemple",
    check: "Points à vérifier",
    source: "Consulter la source sur GitHub",
    version: "L’exemple correspond à la révision indiquée en lien. Votre version peut être différente.",
    related: "Dans cette rubrique",
    guide: "Guide en anglais",
    sections: {
      setup: ["Installation et connexion", "Choisissez un programme d’installation, vérifiez la CLI et résolvez les problèmes de terminal ou de connexion."],
      vault: ["Coffre local", "Créez un projet, protégez votre identité et gérez les valeurs ou les fichiers sur votre appareil."],
      environments: ["Environnements et fichiers .env", "Identifiez le projet actif, comparez les environnements et transférez des paramètres de l’un à l’autre."],
      scripts: ["Scripts et intégration continue", "Lancez un processus avec des secrets, interprétez la sortie d’une commande et gérez les erreurs d’automatisation."],
      sharing: ["Liens de partage", "Limitez le nombre de consultations, ouvrez un secret partagé et découvrez pourquoi un lien ne fonctionne plus."],
      teams: ["Équipes et autorisations", "Invitez des personnes à un projet, vérifiez les rôles et gérez l’accès aux environnements et aux jetons."],
      tasks: ["Tâches du projet", "Définissez et approuvez une commande, validez ses entrées et interprétez le résultat de son exécution."],
      agents: ["Agents et MCP", "Connectez un assistant de programmation, examinez les outils disponibles et gérez les sessions déléguées."],
      sync: ["Synchronisation et auto-hébergement", "Changez d’appareil, consultez l’historique du serveur et résolvez les problèmes de votre propre installation."],
      cloud: ["Sotto Cloud", "Vérifiez les coordonnées, l’état du compte, la prise en charge de la facturation et les possibilités d’exportation."],
    },
  },
  "pt-BR": {
    home: "Central de ajuda",
    intro: "Encontre um comando, entenda uma mensagem ou resolva um problema com o Sotto. Cada resposta traz um exemplo e explica como conferir o resultado.",
    languages: "Idiomas",
    path: "Caminho de navegação",
    skip: "Ir para o conteúdo",
    search: "Pesquisar nas respostas",
    hint: "Por exemplo, sotto pull",
    matches: "Respostas encontradas",
    empty: "Nenhum resultado. Tente um comando mais curto ou outra palavra.",
    browse: "Ver respostas",
    example: "Exemplo",
    check: "O que conferir",
    source: "Ver a fonte no GitHub",
    version: "O exemplo segue a revisão indicada no link. A versão instalada pode ser diferente.",
    related: "Nesta seção",
    guide: "Guia em inglês",
    sections: {
      setup: ["Instalação e login", "Escolha um instalador, verifique a CLI e resolva problemas com o terminal ou o login."],
      vault: ["Cofre local", "Crie um projeto, proteja sua identidade e gerencie valores ou arquivos no dispositivo."],
      environments: ["Ambientes e arquivos .env", "Identifique o projeto ativo, compare ambientes e transfira configurações entre eles."],
      scripts: ["Scripts e integração contínua", "Execute processos com segredos, interprete a saída de um comando e trate erros em automações."],
      sharing: ["Links de compartilhamento", "Limite as visualizações, abra um segredo compartilhado e descubra por que um link parou de funcionar."],
      teams: ["Equipes e permissões", "Convide pessoas para um projeto, confira as funções e controle o acesso a ambientes e tokens."],
      tasks: ["Tarefas do projeto", "Defina e aprove um comando, valide os dados de entrada e confira o resultado da execução."],
      agents: ["Agentes e MCP", "Conecte um assistente de programação, confira as ferramentas disponíveis e gerencie sessões delegadas."],
      sync: ["Sincronização e hospedagem própria", "Alterne entre dispositivos, consulte o histórico do servidor e resolva problemas na sua instalação."],
      cloud: ["Sotto Cloud", "Confira a verificação do contato, a situação da conta, a responsabilidade pelo pagamento e as opções de exportação."],
    },
  },
};
