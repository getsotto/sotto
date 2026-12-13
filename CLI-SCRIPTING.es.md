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

## Script project tasks

Use `sotto task ls --json` to discover declarations. It returns an array ordered by task name. Each item contains `name`, `description` and `environments`. Discovery works without opening the vault or approval store.

Run `sotto task check <task> --env <environment> --json` to check the declaration, executable and current local approval before attempting execution. It does not open the vault or inspect unlock state. A `ready` result means the approval checks passed. Execution rechecks them and can still fail if the vault is locked or the project changes.

Run `sotto task run <task> --env <environment> --json` for the execution outcome. Both commands emit an object with `task`, `environment`, `status`, `reason` and `exit_code`. Check the process status as well. Argument parser errors can occur before a JSON result is available. The child exit code, when available, appears in `exit_code`. Child output is discarded.

Use `reason` for automated decisions. For example, `approval_required` needs local approval, `environment_not_allowed` means the task declaration disallows that environment, and `locked` means the developer needs to unlock the vault separately.

Through MCP, pass the optional boolean `include_reason: true` to `run_task` to receive a `reason` field on a result whose status is `error`. Existing callers can omit the argument and receive the existing result shape. Task execution outcomes such as `failed` and `timed_out` already have distinct status values.
