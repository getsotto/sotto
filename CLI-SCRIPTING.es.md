# Uso de la CLI en scripts y códigos de salida

Esta referencia describe el comportamiento actual de la CLI. La función [`Error::exit_code`](crates/cli/src/error.rs) asigna un código de salida a cada error de Sotto. El análisis de argumentos y la ejecución de procesos se gestionan en [`main.rs`](crates/cli/src/main.rs).

## Códigos de salida de Sotto

Cuando Sotto ejecuta un comando directamente, el estado de salida del proceso te permite distinguir categorías generales de errores. Varias causas comparten el mismo código. Para identificar el fallo concreto, consulta el diagnóstico.

|Código|Significado|
|------|-----------|
|0|El comando terminó sin errores. Esto incluye mostrar la ayuda o la versión y cancelar algunas solicitudes interactivas. Los datos pueden seguir intactos.|
|1|Los datos de entrada o la configuración no son válidos, la identidad ya está inicializada o se ha rechazado la operación por una cuota o porque la función no está habilitada.|
|2|Uso incorrecto de la línea de comandos o ausencia de un argumento obligatorio. Si ejecutas `sotto` sin argumentos en una sesión no interactiva, también devuelve 2 y muestra la ayuda en la salida de error estándar (stderr).|
|3|No se encontró la configuración del proyecto (`sotto.toml`) o no existe el proyecto, entorno o secreto solicitado.|
|4|El almacén está bloqueado, no se ha configurado una identidad o ha fallado una operación criptográfica.|
|5|Error de almacenamiento, de entrada/salida, del llavero del sistema operativo, de red, de transporte o del servidor. También puede indicar una acción prohibida, una respuesta de inicio de sesión antigua e incompatible con la CLI o una función opcional del servidor que no está disponible.|
|6|Conflicto por modificaciones simultáneas.|
|7|La operación exige cumplir los requisitos de Sotto Cloud o el servidor ha limitado la frecuencia de las solicitudes.|

Los errores de uso que detecta el analizador de argumentos devuelven 2. Pedir explícitamente `--help` o `--version` devuelve 0. En un script sin interacción, los comandos que normalmente ofrecen un selector necesitan que les pases los argumentos.

La CLI escribe en stderr los errores de ejecución que llegan a su controlador principal, con el formato `error: <diagnostic>`. El analizador de argumentos también escribe los errores de uso en stderr. Cuando solicitas la ayuda o la versión, se muestran en la salida estándar (stdout). Aunque el comando termine correctamente, pueden aparecer advertencias y mensajes de progreso en stderr.

Conserva los diagnósticos para investigar fallos que comparten un código. Su redacción puede cambiar, así que evita basar la lógica de un script en el texto del mensaje. Si un comando ofrece `--json`, úsalo para obtener la salida estructurada documentada y comprueba también el estado de salida del proceso.

## Capturar el estado de salida de inmediato

Este ejemplo para shells POSIX enumera los metadatos de los entornos y descarta stdout. No solicita los valores de los secretos ni activa la salida en texto plano. Requiere un proyecto de Sotto existente y el acceso local que el comando necesita normalmente.

```sh
if sotto env ls --json >/dev/null; then
    status=0
else
    status=$?
fi

case "$status" in
    0) printf '%s\n' 'Environment list is available.' ;;
    2) printf '%s\n' 'Check command usage and required arguments.' >&2 ;;
    3) printf '%s\n' 'Check the project directory and selected resources.' >&2 ;;
    4) printf '%s\n' 'Check identity/unlock state and the diagnostic.' >&2 ;;
    5|7) printf '%s\n' 'Inspect the diagnostic before choosing recovery.' >&2 ;;
    *) printf 'Sotto exited with status %s.\n' "$status" >&2 ;;
esac

exit "$status"
```

Guarda `$?` antes de ejecutar otro comando, ya que el siguiente comando sustituirá ese valor. La estructura `if` permite gestionar el fallo incluso si el script usa `set -e`. Evita `if ! sotto ...; then status=$?; fi`: dentro de esa rama, `$?` contiene el estado de la negación y se pierde el código original.

Un estado de salida de 5 o 7 por sí solo no justifica un reintento automático. El código 5 abarca errores de permisos y de almacenamiento local, además de fallos de transporte. El 7 también puede indicar que no se cumplen los requisitos del servicio, aunque no se haya superado ningún límite de solicitudes. Decide cómo proceder según la operación y el diagnóstico. Si corresponde reintentar, define una política explícita.

## Analiza el JSON tras comprobar el código de salida de Sotto

`sotto env ls --json` escribe un array de metadatos de los entornos en la salida estándar. Cada entrada tiene un campo de texto `name` y un campo booleano `active`. Una lista vacía se representa como `[]`. La lista no contiene valores secretos.

Este script de shell POSIX usa `jq` para imprimir los nombres de los entornos. Deja visible la salida de error estándar de Sotto y solo ejecuta el analizador si Sotto termina correctamente.

```sh
if metadata=$(sotto env ls --json); then
    printf '%s\n' "$metadata" | jq -r '.[].name'
else
    status=$?
    printf 'sotto env ls failed (exit %s).\n' "$status" >&2 || :
    exit "$status"
fi
```

- **Ejemplo simulado de éxito (código de salida 0).** Sotto devuelve `[{"active":true,"name":"dev"},{"active":false,"name":"staging"}]`. El script imprime `dev` y `staging` en líneas separadas.
- **Ejemplo simulado de fallo (código de salida 3).** Sotto informa por la salida de error estándar de que falta la configuración del proyecto. El script imprime `sotto env ls failed (exit 3).` en la salida de error estándar y termina con el código 3 sin invocar `jq`.

En un shell POSIX, una tubería directa de Sotto a `jq` devuelve el código de salida del último comando. Comprobar primero el código de salida de la asignación permite conservar el código de error de Sotto. Si Sotto termina correctamente, el código de salida del analizador pasa a ser el del script.

## Salida del terminal sin formato

Usa `sotto --plain env ls` para desactivar el color y los adornos en un solo comando. Para todos los comandos de Sotto en un shell, asigna a `NO_COLOR` un valor no vacío con `export NO_COLOR=1`. Pasar la salida estándar por una tubería también desactiva el formato automáticamente. Consulta [Temas de salida](README.md#output-themes) para más detalles sobre el formato.

## `sotto run` y el programa que ejecuta

`sotto run -- <command> [args...]` prepara el entorno con los secretos y lanza el programa solicitado. Si falla la configuración, el desbloqueo, la preparación del entorno o el lanzamiento del programa, se aplican los códigos de Sotto descritos arriba. Por ejemplo, un error de entrada/salida al lanzar el programa devuelve 5.

Una vez iniciado el programa, el resultado depende de cómo termine:

- **Unix:** Sotto sustituye su propio proceso por el programa mediante `exec`. Así se conservan el estado de salida y el comportamiento del programa ante las señales. Si `exec` falla, Sotto informa del error de lanzamiento. Cuando una señal pone fin al programa, la representación numérica depende del shell o de la API de procesos que observe la terminación.
- **Otras plataformas:** Sotto inicia el programa, espera a que termine y sale con el código numérico que este devuelve. Si la API de procesos no proporciona un código numérico, la implementación actual usa 1. Si se produce un error de entrada/salida al crear el proceso o esperar a que termine, Sotto informa de un error propio.

Por ejemplo, en un sistema con `sh` y un proyecto configurado al que tengas acceso:

```sh
sotto run -- sh -c 'exit 42'
```

Si el programa se inicia correctamente, 42 es su código de salida. Sotto no define una categoría de error con ese número. El programa también puede devolver códigos del 1 al 7 por sus propios motivos. El número por sí solo no permite distinguir un fallo de Sotto antes del lanzamiento de un código devuelto por el programa. Tenlo en cuenta al gestionar fallos en scripts de compilación y tareas de CI.

## Crear scripts para tareas del proyecto

Una vez que tengas una copia local del proyecto Sotto y hayas instalado la CLI, valida el manifiesto en CI desde el directorio raíz del proyecto.

```sh
sotto task validate
```

La validación falla si el TOML está mal formado, la versión es incompatible, hay campos desconocidos, faltan valores o son inválidos, se repiten nombres de tareas o entornos, o se incumple alguna política. Si el manifiesto es válido, el comando termina con el código de salida 0. La comprobación no abre la bóveda ni el almacén de aprobaciones.

<a id="task-discovery-json"></a>

Ejecuta `sotto task ls --json` para consultar las tareas declaradas. El comando devuelve un array ordenado por nombre de tarea. Cada elemento incluye `name` (el nombre de la tarea), `description` (lo que hace) y `environments` (los entornos permitidos, en el orden en que se declararon). La consulta no abre la bóveda ni el almacén de aprobaciones.

```console
$ sotto task ls --json
[{"description":"Build the documentation","environments":["dev","staging"],"name":"build-docs"},{"description":"Run the test suite","environments":["dev"],"name":"test"}]
```

### Comprobar si una tarea puede ejecutarse

`sotto task check` comprueba la declaración, el ejecutable y la aprobación local. No abre la bóveda ni consume ninguna aprobación. Solo las aprobaciones de tipo `session` requieren el identificador del desbloqueo actual. Ni siquiera un resultado `ready` inicia un proceso hijo, por lo que `exit_code` es nulo. La ejecución repite las comprobaciones y aún puede fallar si la bóveda está bloqueada o si el proyecto cambia.

**Aprobación vigente para `test` en `dev` · estado del proceso 0**

```console
$ sotto task check test --env dev --json
{"environment":"dev","exit_code":null,"reason":null,"status":"ready","task":"test"}
```

**Tarea `missing` sin declarar · estado del proceso 3**

```console
$ sotto task check missing --env dev --json
{"environment":"dev","exit_code":null,"reason":"task_not_found","status":"blocked","task":"missing"}
```

**La declaración de la tarea excluye `prod` · estado del proceso 1**

```console
$ sotto task check test --env prod --json
{"environment":"prod","exit_code":null,"reason":"environment_not_allowed","status":"blocked","task":"test"}
```

**Se ha omitido la opción obligatoria `--env` · estado del proceso 2**

```console
$ sotto task check test --json
{"environment":null,"exit_code":null,"reason":"environment_required","status":"blocked","task":"test"}
```

Antes de volver a intentarlo, busca la tarea con `sotto task ls --json` y elige uno de sus `environments`.

**Aprobación de tipo `always-ask` para `test` en `dev` · estado del proceso 1**

```console
$ sotto task check test --env dev --json
{"environment":"dev","exit_code":null,"reason":"approval_required","status":"blocked","task":"test"}
```

Si recibes `approval_required`, comprueba el modo de aprobación con `sotto task show test`. La falta de una aprobación local puede producir la misma respuesta que `always-ask`.

Con `always-ask`, `sotto task run test --env dev --json` devuelve el mismo resultado sin pedir confirmación. `sotto task approve` rechaza las tareas con `always-ask`. Los demás modos requieren una aprobación local vigente.

Detén la automatización en este punto. Una persona ejecuta el siguiente comando en una terminal local interactiva sin `--json`, revisa la solicitud de aprobación y decide si la aprueba. Usa este primer comando solo para solicitudes sin ID de sesión.

```sh
sotto task run test --env dev
```

Si la solicitud está limitada por `sotto mcp --session <id>`, conserva el mismo ID de sesión. Asigna ese ID a `session_id` en la terminal local antes de ejecutar este comando.

```sh
sotto task run test --env dev --session "$session_id"
```

Si el resultado es `approval_unavailable`, comprueba la aprobación de la tarea y la sesión antes de volver a intentarlo con el mismo ID.

### Consultar los resultados de las tareas en JSON

Usa `sotto task run <task> --env <environment> --json` para obtener el resultado de la ejecución. Ambos comandos con salida JSON requieren `--env` y comparten los cinco campos indicados arriba. Comprueba el estado del proceso de Sotto y usa `reason` para tomar decisiones automatizadas. El motivo `locked` indica que la persona desarrolladora debe desbloquear la bóveda por separado. Los diagnósticos se envían a la salida de error. Pueden producirse errores al analizar los argumentos antes de que haya un resultado JSON disponible.

El campo JSON `exit_code` indica el código de salida del programa hijo cuando está disponible. En las ejecuciones con salida JSON se descarta la salida del proceso hijo.

### Interpretar los resultados de la ejecución de tareas

Tras las comprobaciones previas, consulta `status` para saber qué ocurrió. Por ejemplo, esta tarea `verify` aprobada superó su límite de un segundo. Sotto terminó con el código de salida 1.

```console
$ sotto task run verify --env dev --json
{"environment":"dev","exit_code":null,"reason":"timed_out","status":"timed_out","task":"verify"}
```

En un segundo escenario de prueba, el ejecutable aprobado existía, pero faltaba su intérprete. Sotto no pudo iniciar el proceso hijo y volvió a terminar con el código de salida 1.

```console
$ sotto task run verify --env dev --json
{"environment":"dev","exit_code":null,"reason":"could_not_start","status":"could_not_start","task":"verify"}
```

En cambio, si el proceso hijo termina con el código 17, el resultado contiene `status: failed` y `exit_code: 17`. El proceso de Sotto sigue terminando con el código de salida 1. Con `wait_failed`, el proceso hijo se inició, pero Sotto no pudo determinar cómo terminó. Comprueba si hubo efectos secundarios antes de volver a intentarlo. La CLI indica `wait_failed` tanto en `status` como en `reason`, con un valor nulo en `exit_code`.

Si pulsas Ctrl+C durante una ejecución de la CLI, el resultado puede ser `cancelled`. Esto significa que el ejecutor recibió una solicitud de cancelación. La CLI termina con el código de salida 1 e indica `cancelled` tanto en `status` como en `reason`, con un valor nulo en `exit_code`.

MCP no envía la respuesta si cancela una solicitud en curso. Si el ejecutor registró la cancelación, `sotto task history --source mcp --json` la muestra. Aquí se muestran algunos campos de una ejecución simulada.

```json
{"task_name":"slow","environment":"dev","source":"mcp","status":"cancelled","exit_code":null}
```

Si falla la espera del proceso hijo, MCP devuelve `isError: true` y un objeto `structuredContent` con `status: wait_failed`, un valor nulo en `exit_code` y un resumen. El historial de tareas también usa `wait_failed` cuando se registra el resultado.

A través de MCP, pasa el booleano opcional `include_reason: true` a `run_task` para recibir un campo `reason` cuando el estado del resultado sea `error`. Los clientes existentes pueden omitir el argumento y seguir recibiendo el formato de resultado actual. Los resultados de ejecución, como `failed` y `timed_out`, ya tienen valores de estado distintos.

### Consultar el historial de tareas

Ejecuta `sotto task history --json` en una copia de trabajo del proyecto para consultar las ejecuciones locales recientes. Por ejemplo, estas dos ejecuciones simuladas finalizaron en el mismo milisegundo.

```json
[
  {
    "id": 2,
    "finished_at_ms": 1704067200123,
    "task_name": "build",
    "environment": "dev",
    "status": "timed_out",
    "exit_code": null,
    "duration_ms": 1000,
    "source": "cli",
    "session_id": null
  },
  {
    "id": 1,
    "finished_at_ms": 1704067200123,
    "task_name": "test",
    "environment": "dev",
    "status": "completed",
    "exit_code": 0,
    "duration_ms": 100,
    "source": "mcp",
    "session_id": "123e4567-e89b-42d3-a456-426614174000"
  }
]
```

`finished_at_ms` cuenta los milisegundos desde la época de Unix. Las ejecuciones se ordenan por momento de finalización, de la más reciente a la más antigua. Si las marcas de tiempo coinciden, aparece primero el registro con el `id` más alto. `duration_ms` indica el tiempo transcurrido en milisegundos. Si `exit_code` es nulo, no se dispone del código de salida del proceso hijo. Consulta `status` para conocer el resultado.

```sh
sotto task history test --json
sotto task history --source cli --json
sotto task history --source mcp --json
sotto task history --limit 5 --json
```

El primer comando selecciona la tarea llamada `test`. Los dos siguientes seleccionan las ejecuciones iniciadas desde la CLI y a través de MCP, respectivamente. Los registros antiguos con un valor nulo en `source` no coinciden con ninguno de los dos filtros. `session_id` identifica la sesión fijada y es nulo para las ejecuciones sin sesión fijada y los registros antiguos sin metadatos de sesión.

Los filtros se aplican antes del límite. De forma predeterminada, el comando devuelve hasta 20 ejecuciones. `--limit` acepta valores de 1 a 1000. Si hay seis ejecuciones que coinciden, el último comando devuelve las cinco más recientes y omite la más antigua. Si no hay coincidencias, el resultado en JSON es `[]`.

## Generar una plantilla para un servicio

Supón que el entorno de preproducción contiene `WEB_PORT`, `WEB_ORIGIN` y `WORKER_QUEUE`. En un proyecto desbloqueado, usa un archivo nuevo para el servicio web porque el shell trunca un archivo existente aunque Sotto falle.

```sh
sotto env template --env staging --prefix WEB_ > .env.web.example
```

Sotto escribe los nombres que coinciden en orden alfabético sin leer sus valores.

```dotenv
WEB_ORIGIN=
WEB_PORT=
```

El prefijo se interpreta literalmente y distingue entre mayúsculas y minúsculas. Solo los nombres que coinciden deben ser claves dotenv válidas. Un prefijo vacío provoca un error, pero si el prefijo no coincide con ningún nombre, el comando termina correctamente y deja un archivo vacío. Si tu servicio requiere al menos un nombre, comprueba tanto el código de salida como el tamaño del archivo antes de usar la plantilla.

## Comprobar una plantilla con un token de máquina

`sotto check` compara una plantilla dotenv con tu entorno local. En un runner de CI o de despliegue que solo tiene un token de máquina, añade `--machine` para comparar la plantilla con el entorno del token:

```sh
sotto check --machine .env.example --json
sotto check --machine --stdin --json < .env.example
```

Define `SOTTO_TOKEN` y `SOTTO_SERVER`. Nunca se usan un inicio de sesión guardado ni el servidor alojado predeterminado. El token fija el entorno, así que se rechaza `--env`. Sin `--machine`, `sotto check` comprueba el entorno local, aunque `SOTTO_TOKEN` esté definido. Las versiones hasta la 0.15.0 inclusive no tienen `--machine`.

En GitHub Actions, [Sotto Check](https://github.com/getsotto/sotto-action/tree/v1.2.0/check) v1.2.0 usa la CLI v0.16.0. Tras una comparación válida solo devuelve `missing-count`. Si el recuento es positivo, el paso falla. Si se produce un error operativo, el paso falla sin devolver un recuento.

Lee el informe de stdout junto con el código de salida:

|Salida estándar|Código de salida|Significado|
|---------------|----------------|-----------|
|`{"missing":[]}`|0|Están todos los nombres necesarios.|
|`{"missing":["API_KEY"]}`|1|Faltan los nombres indicados.|
|Vacía|Distinto de 0|La comparación no se ha realizado.|

Un token rechazado o una plantilla mal formada también terminan con 1, así que considera que falta configuración solo cuando stdout contenga un informe. El diagnóstico va a stderr.

Solo se comparan los nombres. Los valores de los secretos no se descifran, las entradas adicionales se ignoran y una comprobación superada no dice nada sobre si un valor es correcto o está al día. Un token próximo a caducar muestra un aviso en stderr sin cambiar el código de salida.

## Read Sotto Access workflow records

Specify the Sotto organisation ID on every Access command. The CLI discovers the registered Access origin from your configured Sotto issuer. Use `--server https://sotto.example.org` after `sotto access` to select a different issuer. Each invocation opens browser consent for a short-lived read-only token. The token stays in memory for that invocation. These commands do not require a local vault.

```sh
sotto access --org team-a environments
sotto access --org team-a my-requests --json
sotto access --org team-b my-requests --completed
sotto access --org team-b reviews --awaiting-grant
sotto access --org team-a show 8b0af01f-a026-46cf-a6c1-38353bd93fb0
```

With `--json`, lists return `items` and `nextCursor`. Environment fields are `id` and `label`. My requests includes `id`, `label`, `environment`, `state` and `submittedAt`. Reviews includes `id`, `label`, `requester`, `submittedAt` and nullable `approvedAt` in each item, plus the page-level `reviewAllowed` flag. `show` returns `id`, `organisation`, `environment`, `label`, `state` and `link`. Reasons and decline notes are excluded from CLI output. Copy a non-null cursor into the same list command with `--cursor`, even when `items` is empty.

Exit status 0 denotes success, including an empty page. Invalid input such as a non-HTTPS issuer origin uses 1. Command syntax errors use 2, and a missing or inaccessible request uses 3. Transport failure, expired authorisation, permission denial or an unsupported deployment use 5. Rate limiting uses 7. Diagnostics go to stderr. If the browser does not open, open the local consent file listed on stderr while the CLI is waiting. If discovery is unavailable, open Sotto in your browser and launch Access from the organisation page where configured. If the API version is unavailable, the CLI prints the registered Access catalogue link.

## Take Sotto Access workflow actions interactively

Use the exact environment ID from `sotto access --org team-a environments` to submit a request. Use the request ID from `my-requests` or `reviews` to withdraw, approve or decline. Action commands require a terminal and a deployment that enables workflow actions. The CLI reads the current record with read consent and asks you to confirm the organisation, environment, request and action. Confirming opens separate browser consent for write access. Enter any reason or decline note at the terminal prompt.

```bash
sotto access --org team-a request <environment-id>
sotto access --org team-a withdraw <request-id>
sotto access --org team-a approve <request-id>
sotto access --org team-a decline <request-id>
```

Approval records the decision. An environment key holder grants access separately in Sotto. If Access reports that the request changed, refresh it before deciding again. If a response is lost, the CLI retries with the same operation identifier and payload. If the result remains uncertain or the CLI is interrupted, check the request history or My requests in Access before trying again.
