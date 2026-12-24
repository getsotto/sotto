# Tareas de proyecto para agentes locales

Sotto permite que un agente de código local acceda a las tareas declaradas por el proyecto mediante un servidor MCP que se comunica por la entrada y la salida estándar. El agente puede consultar los nombres de las tareas y solicitar la ejecución de una tarea aprobada. No puede proporcionar comandos, argumentos, nombres de secretos ni sus valores. Esta guía describe el comportamiento actual de la CLI. Si no encuentras un comando, consulta `sotto --help` para comprobar qué comandos incluye la versión de Sotto que tienes instalada.

Try the [disposable reference project](examples/agent-onboarding/README.md) with synthetic data in a separate OS user or disposable VM before connecting a project with real credentials. Sotto shares OS keychain credentials across data directories within the same credential store. The reusable [Sotto agent skill](skills/sotto-agent-tasks/SKILL.md) guides task discovery and execution.

Para evaluar texto en un entorno aislado, consulta el [intermediario local de modelos](MODEL-BROKER.md).

## Límites de seguridad

Al aprobar una tarea, autorizas la ejecución del código actual del proyecto con los secretos en texto claro de un entorno concreto de Sotto. La tarea puede leer esos secretos, enviarlos, imprimirlos, transformarlos o divulgarlos de otras maneras. Sotto no aísla la ejecución de las tareas. Aprueba únicamente código y dependencias de confianza. Si no confías en la copia de trabajo, no apruebes sus tareas.

Sotto guarda las aprobaciones en los datos locales del usuario, fuera de la copia de trabajo del proyecto. Cada aprobación corresponde a un proyecto, una declaración de tarea, un ejecutable concreto y un entorno. Si cambias campos que afectan a la ejecución o si el ejecutable se resuelve en otra ruta, debes volver a aprobar la tarea. El archivo de tareas del repositorio declara qué tareas se pueden solicitar. Por sí solo no da acceso a los secretos.

El proceso que ejecuta la tarea recibe los secretos del entorno seleccionado como variables de entorno. Sotto descarta la salida estándar y la salida de error de la tarea y genera su propio resultado. Esto no impide que el código del proyecto divulgue secretos por otros medios. Nunca guardes valores secretos en el archivo de tareas ni en la base de datos de aprobaciones.

## Declarar una tarea

Si el directorio aún no es un proyecto Sotto, ejecuta primero `sotto init`. Crea el archivo `sotto.tasks.toml` en la raíz del proyecto. En este ejemplo, el entorno `dev` permite ejecutar el script `npm test` que ya existe en el proyecto.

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

El archivo usa el formato TOML con `version = 1` y una o más entradas `[[task]]`. Cada tarea tiene un nombre único en minúsculas, una descripción, un ejecutable fijo, una lista ordenada de argumentos (`args`) y uno o más entornos permitidos (`environments`). El campo opcional `working_directory` acepta una ruta absoluta o relativa a la raíz del proyecto Sotto. Si lo omites, se usa la raíz del proyecto. El campo opcional `timeout_seconds` admite valores de 1 a 3600. Si lo omites, la tarea puede ejecutarse durante un máximo de 600 segundos. La validación rechaza los campos desconocidos y las declaraciones no válidas. Deja los comandos y argumentos a la vista de quien revise el código. Nunca incluyas secretos en este archivo.

La versión 1 pasa todos los secretos y hereda el entorno del proceso padre. Para limitar el acceso, usa `version = 2` y añade una tabla `[task.permissions]` a cada tarea. Usa los nombres reales de los secretos, nunca los valores. Los nombres son visibles en el repositorio. Usa `secrets = []` para no pasar secretos. Los secretos ausentes o no utilizables bloquean la ejecución. La bóveda debe estar desbloqueada.

```toml
[task.permissions]
secrets = ["TEST_DATABASE_URL"]
inherit_environment = false
```

La versión 2 elimina por defecto las variables heredadas. Comprueba que el programa funciona sin tus ajustes de `PATH` y directorio personal. Usa `inherit_environment = true` solo si confías en la tarea para recibir otras variables del padre, que pueden contener credenciales. Sotto retira sus propias variables de credenciales en ambas versiones. Revisa y aprueba de nuevo los cambios de permisos.

Valida la declaración antes de aprobarla.

```sh
sotto task validate
```

Consulta las tareas declaradas en el proyecto.

```sh
sotto task ls
sotto task ls --json
```

El array JSON se ordena por nombre de tarea. Cada elemento incluye el nombre de la tarea (`name`), su descripción (`description`) y los entornos permitidos (`environments`) en el orden en que se declararon. Consulta el comando y un ejemplo de su salida en [Scripts de la CLI](CLI-SCRIPTING.es.md#task-discovery-json).

## Aprobar y ejecutar tareas desde la CLI

En la versión 2, configura `approval` en `[task.permissions]`. El valor predeterminado `persistent` mantiene el comportamiento de la versión 1. Con `once`, las comprobaciones y los fallos al preparar secretos conservan la aprobación. Una sola ejecución la consume antes del inicio, aunque el proceso no arranque. Con `session`, desbloquea antes de aprobar. Al bloquear la bóveda o caducar la sesión, la sesión termina y sus aprobaciones dejan de ser válidas. Volver a ejecutar `sotto unlock` durante una sesión vigente no cambia su caducidad ni sus aprobaciones. Si tienes una sesión de formato anterior, ejecuta `sotto lock` y luego `sotto unlock` antes de aprobar. Los registros caducados pueden seguir visibles.

Con `always-ask`, ejecuta la tarea en una terminal interactiva con `sotto task run` sin `--json`. Revisa el comando cada vez. Este modo no guarda aprobaciones y bloquea MCP y las ejecuciones no interactivas. El ejemplo siguiente corresponde a los demás modos.

Si una solicitud MCP está limitada por `sotto mcp --session <id>` y requiere aprobación interactiva, usa el mismo ID al transferirla. Ejecuta `sotto task run <task> --env <environment> --session <id>` en una terminal interactiva, sin `--json`. No omitas nunca el ID. Si el resultado es `approval_unavailable`, comprueba la aprobación de la tarea y la sesión antes de volver a intentarlo con ese mismo ID.

La aprobación se realiza de forma local e interactiva. Antes de pedirte confirmación, Sotto muestra la identidad del proyecto, la ruta del ejecutable, cada argumento, el directorio de trabajo, el entorno y el tiempo máximo de ejecución. Revisa estos datos y lee la advertencia de seguridad antes de aceptar.

```sh
sotto unlock
sotto task approve test --env dev
```

Ejecuta la tarea en la misma sesión. Si ha terminado, desbloquea de nuevo y renueva las aprobaciones de sesión antes de ejecutar la tarea.

```sh
sotto task run test --env dev
```

El entorno seleccionado debe figurar en la declaración de la tarea. La CLI genera y muestra un estado y un resumen. Descarta la salida del proceso hijo. Si el proceso termina con un código distinto de cero, supera el tiempo máximo, se cancela o no se inicia, la CLI indica que la tarea ha fallado.

Desde el directorio del proyecto puedes consultar o revocar las aprobaciones locales.

```sh
sotto task approvals
sotto task approvals --env dev
sotto task approvals --json
sotto task approvals --json --env staging
sotto task revoke test --env dev
```

Con `--json` obtienes una lista de aprobaciones guardadas con los campos `task` y `environment`. Si no hay coincidencias, el resultado es `[]`. Si omites `--env`, la lista incluye todos los entornos guardados para el proyecto, incluido el predeterminado si tiene registros. La salida estándar contiene solo JSON. Los diagnósticos se envían a la salida de error. Los registros corresponden al identificador del proyecto y a la ruta canónica de su directorio raíz. Se ordenan por nombre de tarea y, después, por entorno. Que una aprobación figure en la lista no garantiza que la tarea pueda ejecutarse en ese momento.

En este ejemplo, el proyecto tiene tres aprobaciones guardadas repartidas entre dos entornos.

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

Al filtrar por staging se muestran las dos tareas aprobadas para ese entorno.

```sh
sotto task approvals --json --env staging
```

```json
[
  {"environment": "staging", "task": "deploy"},
  {"environment": "staging", "task": "deploy-preview"}
]
```

Si revocas una aprobación, ni la CLI ni el servidor MCP podrán ejecutar esa tarea en ese entorno hasta que vuelvas a aprobarla. La aprobación anterior también deja de servir si cambias la declaración de la tarea o el ejecutable al que apunta.

## Conectar una aplicación MCP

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

Pide al agente que enumere las tareas de Sotto. Antes de solicitar una tarea aprobada, ejecuta `sotto unlock` en otra terminal con el mismo almacén local. El servidor no lee contraseñas del flujo de entrada de MCP. Puedes listar tareas con la sesión bloqueada. Si está bloqueada o ha caducado, la ejecución falla e indica cómo desbloquearla.

To use the [skill](skills/sotto-agent-tasks/SKILL.md), copy its directory into `.agents/skills/` at the Codex project root or `.claude/skills/` at the Claude Code project root and start a fresh session. With another host, load `SKILL.md` as task instructions if the host supports that. The skill assumes MCP is already connected. For example, ask it to list the tasks, then ask it to run `check-fixture` in `dev` if you are working through the synthetic example.

Sotto ofrece dos herramientas.

- `list_tasks` devuelve los nombres, las descripciones y los entornos permitidos de las tareas declaradas. No revela el estado de las aprobaciones ni los nombres o valores de los secretos.
- `run_task` acepta una tarea declarada (`task`) y un entorno permitido (`environment`). No acepta comandos, argumentos ni valores secretos. Si la tarea se ejecuta correctamente, la respuesta contiene `task`, `environment`, `status`, `exit_code` y un campo `summary` generado por Sotto. Se descarta la salida del proceso hijo. Si el esquema incluye el booleano opcional `include_reason`, pasa `true` para recibir un código estable en `reason` cuando se devuelva `status: "error"`. Por ejemplo, `approval_required` significa que la tarea requiere aprobación local o confirmación interactiva. `environment_not_allowed` significa que la declaración de la tarea no permite ese entorno. Si omites la opción, los campos de respuesta no cambian.

El servidor usa la entrada y la salida estándar para los mensajes del protocolo MCP. Evita iniciarlo mediante un programa que escriba mensajes ordinarios en la salida estándar. Para cerrarlo, pulsa Ctrl+C o detén la aplicación MCP. Sotto cancela las tareas en curso y espera a que se detengan antes de salir.

## Solución de problemas

- **No se encuentra el proyecto Sotto.** Ejecuta el comando desde el directorio del proyecto o uno de sus subdirectorios. Comprueba que `sotto init` haya creado la configuración del proyecto.
- **Falta el archivo de tareas o su contenido no es válido.** Crea o corrige `sotto.tasks.toml` y ejecuta `sotto task validate` o `sotto task ls`. Sotto rechaza los campos desconocidos, los nombres duplicados y las versiones de archivo no compatibles.
- **Consultar las declaraciones y las aprobaciones.** Con `sotto task ls` puedes ver las tareas declaradas en `sotto.tasks.toml`. Con `sotto task approvals` puedes ver cuáles has aprobado localmente y para qué entornos.
- **El entorno no está permitido.** Añade el entorno a la lista `environments` de la tarea, revisa el cambio y vuelve a aprobar la tarea para ese entorno.
- **La tarea no tiene una aprobación vigente.** Con `always-ask`, usa `sotto task run` sin `--json` en una terminal interactiva. Para los demás modos, revisa el comando que aparece en pantalla y ejecuta `sotto task approve <name> --env <environment>` en una terminal interactiva. Si cambian la declaración de la tarea o la ruta del ejecutable, debes volver a aprobarla.
- **La bóveda está bloqueada o la sesión ha caducado.** Ejecuta `sotto unlock` en otra terminal y vuelve a intentarlo. MCP no puede solicitar la contraseña a través del canal del protocolo.
- **El comando de aprobación no dispone de una terminal.** Ejecútalo directamente en una terminal interactiva. Sotto no crea aprobaciones a partir de comandos no interactivos ni de solicitudes MCP.
- **La tarea ha superado el tiempo máximo.** El límite predeterminado es de 600 segundos y el máximo es de 3600. Si la tarea necesita otro límite, ajusta `timeout_seconds` en la declaración, revisa el cambio y vuelve a aprobarla.
- **La aplicación MCP no encuentra el proyecto o el ejecutable.** Establece la raíz del proyecto como directorio de trabajo de la aplicación. Si indicas solo el nombre del ejecutable, por ejemplo `npm`, comprueba que la aplicación pueda encontrarlo en su `PATH`.

La CLI y el ejecutor de tareas son compatibles con las plataformas indicadas para la versión actual de Sotto. En Unix, el ejecutor termina el grupo de procesos. En Windows, detiene el proceso hijo directo y espera a que termine. Los demás descendientes pueden seguir ejecutándose.
