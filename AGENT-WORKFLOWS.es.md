# Tareas de proyecto para agentes locales

Sotto permite que un agente de código local acceda a las tareas declaradas por el proyecto mediante un servidor MCP que se comunica por la entrada y la salida estándar. El agente puede consultar los nombres de las tareas y solicitar la ejecución de una tarea aprobada. No puede proporcionar comandos, argumentos, nombres de secretos ni sus valores. Esta guía describe el comportamiento actual de la CLI. Si no encuentras un comando, consulta `sotto --help` para comprobar qué comandos incluye la versión de Sotto que tienes instalada.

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

Valida la declaración antes de aprobarla.

```sh
sotto task validate
```

Consulta las tareas declaradas en el proyecto.

```sh
sotto task ls
sotto task ls --json
```

El array JSON se ordena por nombre de tarea. Cada elemento contiene `name`, `description` y `environments`. Los entornos conservan el orden de declaración. Consulta las comprobaciones previas y los resultados en [Scripts de la CLI](CLI-SCRIPTING.md).

## Aprobar y ejecutar tareas desde la CLI

La aprobación se realiza de forma local e interactiva. Antes de pedirte confirmación, Sotto muestra la identidad del proyecto, la ruta del ejecutable, cada argumento, el directorio de trabajo, el entorno y el tiempo máximo de ejecución. Revisa estos datos y lee la advertencia de seguridad antes de aceptar.

```sh
sotto task approve test --env dev
```

Desbloquea Sotto en otra terminal y ejecuta la tarea por su nombre.

```sh
sotto unlock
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

Si revocas una aprobación, ni la CLI ni el servidor MCP podrán ejecutar esa tarea en ese entorno hasta que vuelvas a aprobarla. La aprobación anterior también deja de servir si cambias la declaración de la tarea o el ejecutable al que apunta.

## Conectar una aplicación MCP

Configura la aplicación MCP local para que inicie `sotto mcp` con la raíz del proyecto Sotto como directorio de trabajo. El formato de configuración depende de la aplicación. Estos son los ajustes del proceso.

```text
command: sotto
arguments: ["mcp"]
working directory: /absolute/path/to/your/project
transport: stdio
```

Inicia la aplicación desde el proyecto que contiene `sotto.tasks.toml`. Antes de pedirle al agente que ejecute una tarea, ejecuta `sotto unlock` en otra terminal. El servidor no lee contraseñas a través del canal de entrada de MCP. Puedes consultar las tareas con la sesión bloqueada. Si la sesión está bloqueada o ha caducado, la ejecución falla y Sotto indica cómo desbloquearla.

Sotto ofrece dos herramientas.

- `list_tasks` devuelve los nombres, las descripciones y los entornos permitidos de las tareas declaradas. No revela el estado de las aprobaciones ni los nombres o valores de los secretos.
- `run_task` acepta una tarea declarada (`task`) y un entorno permitido (`environment`). No acepta comandos, argumentos ni valores secretos. Si la tarea se ejecuta correctamente, la respuesta contiene `task`, `environment`, `status`, `exit_code` y un campo `summary` generado por Sotto. Se descarta la salida del proceso hijo. Si el esquema incluye el booleano opcional `include_reason`, pasa `true` para recibir un código estable en `reason` cuando se devuelva `status: "error"`. Así puedes distinguir una aprobación pendiente (`approval_required`) de un entorno no permitido (`environment_not_allowed`). Si omites la opción, los campos de respuesta no cambian.

El servidor usa la entrada y la salida estándar para los mensajes del protocolo MCP. Evita iniciarlo mediante un programa que escriba mensajes ordinarios en la salida estándar. Para cerrarlo, pulsa Ctrl+C o detén la aplicación MCP. Sotto cancela las tareas en curso y espera a que se detengan antes de salir.

## Solución de problemas

- **No se encuentra el proyecto Sotto.** Ejecuta el comando desde el directorio del proyecto o uno de sus subdirectorios. Comprueba que `sotto init` haya creado la configuración del proyecto.
- **Falta el archivo de tareas o su contenido no es válido.** Crea o corrige `sotto.tasks.toml` y ejecuta `sotto task validate` o `sotto task ls`. Sotto rechaza los campos desconocidos, los nombres duplicados y las versiones de archivo no compatibles.
- **Consultar las declaraciones y las aprobaciones.** Con `sotto task ls` puedes ver las tareas declaradas en `sotto.tasks.toml`. Con `sotto task approvals` puedes ver cuáles has aprobado localmente y para qué entornos.
- **El entorno no está permitido.** Añade el entorno a la lista `environments` de la tarea, revisa el cambio y vuelve a aprobar la tarea para ese entorno.
- **La tarea no tiene una aprobación vigente.** Revisa el comando que aparece en pantalla y ejecuta `sotto task approve <name> --env <environment>` en una terminal interactiva. Si cambian la declaración de la tarea o la ruta del ejecutable, debes volver a aprobarla.
- **La bóveda está bloqueada o la sesión ha caducado.** Ejecuta `sotto unlock` en otra terminal y vuelve a intentarlo. MCP no puede solicitar la contraseña a través del canal del protocolo.
- **El comando de aprobación no dispone de una terminal.** Ejecútalo directamente en una terminal interactiva. Sotto no crea aprobaciones a partir de comandos no interactivos ni de solicitudes MCP.
- **La tarea ha superado el tiempo máximo.** El límite predeterminado es de 600 segundos y el máximo es de 3600. Si la tarea necesita otro límite, ajusta `timeout_seconds` en la declaración, revisa el cambio y vuelve a aprobarla.
- **La aplicación MCP no encuentra el proyecto o el ejecutable.** Establece la raíz del proyecto como directorio de trabajo de la aplicación. Si indicas solo el nombre del ejecutable, por ejemplo `npm`, comprueba que la aplicación pueda encontrarlo en su `PATH`.

La CLI y su ejecutor de tareas son compatibles con las plataformas indicadas para la versión actual de Sotto. El servidor MCP usa la entrada y la salida estándar locales. Esta guía no certifica ninguna aplicación gráfica de agentes en particular. En Unix, el ejecutor detiene el grupo de procesos. En Windows, detiene el proceso hijo directo y espera a que termine. No se garantiza que se detengan sus descendientes.
