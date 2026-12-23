# Compatibilidad de Sotto

Esta página recoge la versión de la CLI, los requisitos de versión de las integraciones que mantiene Sotto y las pruebas disponibles para cada plataforma. Algunas plataformas declaradas aún no se han probado con la CLI real. La columna de resultados indica qué se ha probado y, cuando es posible, enlaza al registro correspondiente.

## Versión de referencia de la CLI

Sotto v0.16.0 (sin publicar) permite comprobar archivos dotenv con tokens de máquina. Consulta las [notas de la versión](release-notes/0.16.0.md).

Sotto v0.15.0 incorpora políticas de tareas de proyecto e inventarios de sesiones. Actualiza todos los runners antes de confiar en la política del proyecto. Consulta las [instrucciones de actualización](release-notes/0.15.0.md).

Durante la validación de Access, la última versión publicada de la CLI era la [v0.11.1](https://github.com/getsotto/sotto/releases/tag/v0.11.1), del 25 de noviembre de 2026. Incluye los comandos de MCP local que se incorporaron en la [PR #624](https://github.com/getsotto/sotto/pull/624).

El flujo de publicación genera paquetes para macOS en Apple Silicon e Intel, Linux en x86_64 y ARM64, y Windows en x86_64. El [flujo de publicación de la CLI](.github/workflows/release.yml) define la matriz de compilación y pruebas. Que el paquete se compile para un sistema operativo no basta para verificar todos los modos de interacción ni las operaciones con su llavero.

## API HTTP de Sotto

La CLI y la aplicación web solicitan la versión principal 1 mediante la cabecera `Sotto-API-Version: 1`. Las versiones de la API son independientes de las versiones de Sotto. Las solicitudes sin esta cabecera usan la versión 1 por defecto para que los clientes existentes puedan seguir usando las mismas URL.

Para comprobar un despliegue, consulta las cabeceras de la respuesta a `GET /server/info`.

```sh
curl -i -H 'Sotto-API-Version: 1' "$SOTTO_SERVER/server/info"
```

Los servidores que admiten el control de versiones devuelven `Sotto-API-Version: 1` e incluyen `Sotto-API-Version` en `Vary`. Los servidores antiguos pueden ignorar la cabecera de la solicitud y omitir la de la respuesta. Configura los proxies inversos para que reenvíen ambas cabeceras y las cachés compartidas para que respeten `Vary`.

Solo se admite el valor `1` una única vez. Si el valor está vacío, se repite, contiene una lista separada por comas o no es compatible, el servidor responde con HTTP 400 y `X-Sotto-Error-Code: bad_request` antes de ejecutar la operación. Los clientes deben ignorar los campos de respuesta desconocidos. Los cambios incompatibles requieren una nueva versión principal y deben mantener la versión 1 como predeterminada para las solicitudes sin versión explícita.

Las comprobaciones de estado, las rutas de administración, las redirecciones de inicio de sesión y de retorno de GitHub, los webhooks de proveedores, la telemetría y Sotto Access tienen sus propios contratos.

## Sotto Access

La primera revisión de la rama principal que incluye el contrato completo del servidor en su versión 1 y la navegación web es `1cce26194223f004f3fec5441ef3bf1669cee1eb`. La versión propuesta 0.12.0 usa el mismo esquema. Estas son las revisiones exactas que se utilizaron en el ensayo de publicación.

|Componente|Material utilizado en la validación|
|----------|-----------------------------------|
|Servidor Sotto, Caddyfile, aplicación web y OpenAPI|[Código de la versión candidata 0.12.0](https://github.com/getsotto/sotto/tree/2fe07addec009aea8c1412d754073cb93d13c143)|
|Cliente de Access para Spring y ensayo de restauración|[Código de Access](https://github.com/getsotto/sotto-access/tree/888d6dca3779fbd45069e506f64ee885d28a617b)|
|Esquema de referencia|[OpenAPI de la versión 1](https://github.com/getsotto/sotto/blob/2fe07addec009aea8c1412d754073cb93d13c143/contracts/access/v1.openapi.yaml), SHA256 `e2b65d53b324ec1e32464d12d726676cbf0cd46b1a29486dcd105d7341485327`|

En el ensayo de actualización con Access desactivado se inició la versión v0.11.1, se creó una sesión y se concedió acceso directo a un entorno. A continuación se inició la versión candidata con la misma base de datos PostgreSQL 16. Tras las migraciones 77 a 79, tanto la sesión como el permiso existentes siguieron funcionando. También se pudo iniciar una sesión nueva y conceder otro permiso directo. Con Access activado, el ensayo partió de la primera revisión que incluía la integración completa y conservó la base de datos, las URL y las claves. Tras la actualización se verificaron, a través de Caddy, el comprobante de conexión original y la credencial de alcance limitado. [Cómo reproducir las actualizaciones del servidor](scripts/access-protocol-fixture.md#rehearse-a-server-upgrade)

Para repetir las comprobaciones de Spring, usa una copia de trabajo aislada de cada revisión indicada arriba. En la copia de Access, escribe en `contracts/sotto/revision` el identificador del commit de Sotto que se va a probar. Antes de iniciar el servidor, el ejecutor de Access verifica la revisión y compara los dos archivos de esquema. Ejecuta las comprobaciones `--connections`, `--catalogue` y `--restore` con la copia de Sotto y Caddy. La prueba del catálogo comprueba el inicio de sesión en el navegador y la navegación por las solicitudes. La de restauración comprueba una copia de la base de datos, el cambio de propietario y la eliminación permanente. En un escenario independiente, Playwright prueba la asignación de revisores y el uso compartido directo en distintas sesiones del navegador. [Comprobaciones del protocolo con Spring](https://github.com/getsotto/sotto-access/blob/888d6dca3779fbd45069e506f64ee885d28a617b/docs/protocol-gate.md)

Para ejecutar por separado la prueba de inicio de sesión `--application` en esta revisión de Access, prepara una base de datos temporal de Access, exporta `SPRING_DATASOURCE_URL`, `SPRING_DATASOURCE_USERNAME` y `SPRING_DATASOURCE_PASSWORD` y ejecuta el siguiente comando desde la copia de trabajo de Access. La configuración de prueba excluye la configuración automática de la base de datos, pero el servicio de retención necesita JDBC cuando se configura el emisor. Al indicar explícitamente el origen de datos, se pudieron ejecutar las cuatro pruebas de inicio de sesión con la versión candidata. [Configuración de la base de datos de prueba](https://github.com/getsotto/sotto-access/blob/888d6dca3779fbd45069e506f64ee885d28a617b/docs/database.md)

```sh
SPRING_MAIN_SOURCES=org.springframework.boot.jdbc.autoconfigure.DataSourceAutoConfiguration \
  scripts/run-protocol-gate --application "$sotto_checkout" "$caddy"
```

Las copias de seguridad de las instalaciones de Access en servidores propios permiten recuperar datos durante 30 días. Si también necesitas recuperar Sotto, vuelve a aplicar el registro acumulativo de eliminaciones más reciente antes de admitir tráfico. [Requisitos para recuperar Sotto](deploy/ACCESS-ISSUER.md#check-connection-and-purge-status)

### Verificar las versiones publicadas de Sotto y Access

Una vez publicada la versión aprobada de Sotto, identifica el commit al que apunta la etiqueta `v0.12.0`. Compara el archivo `contracts/access/v1.openapi.yaml` de esa etiqueta con el archivo firmado de la publicación y con la copia de Access. Registra los hashes de los manifiestos de las imágenes `ghcr.io/getsotto/sotto-server:v0.12.0` y `ghcr.io/getsotto/sotto-web:v0.12.0`. Los flujos que se activan al crear la etiqueta generan la CLI, el contrato y las imágenes a partir de la misma revisión. Fija esos hashes y el commit de la etiqueta al validar la imagen de Access, que se publica por separado. [Verificación de versiones](SECURITY.md#verifying-releases) · [Flujo de publicación de imágenes](.github/workflows/images.yml)

## Formas de usar Sotto

Las siguientes integraciones se revisaron el 1 de noviembre de 2026.

|Integración|Requisitos de versión de la CLI|Plataformas declaradas|Resultados de las pruebas y limitaciones|
|-----------|-------------------------------|----------------------|----------------------------------------|
|[Tap de Homebrew](https://github.com/getsotto/homebrew-tap)|La fórmula empaqueta la versión v0.9.0. Los usuarios reciben la versión revisada que especifica la fórmula.|macOS 15 o posterior. Apple Silicon es la plataforma principal. En Intel, el soporte se ofrece en la medida de lo posible y corresponde al nivel 3 de Homebrew.|Las comprobaciones de la fórmula y del paquete cubren macOS 15 y 26 tanto en Apple Silicon como en Intel. El tap sigue en fase preliminar. Para el lanzamiento queda por verificar que el flujo pueda abrir una PR, que el bot cree una PR de actualización en condiciones controladas y que la identidad funcione en una prueba aislada en Apple Silicon. Tampoco se han verificado la ejecución programada del actualizador ni la prueba básica de identidad en Intel. Consulta el [registro de preparación para el lanzamiento](https://github.com/getsotto/homebrew-tap/blob/main/releases/READINESS.md).|
|[Extensión de VS Code](https://github.com/getsotto/sotto-vscode)|Requiere la CLI de Sotto 0.9.0 o posterior.|VS Code de escritorio 1.85 o posterior en macOS, Windows y Linux. No se admiten Remote SSH, WSL, los contenedores de desarrollo ni VS Code para la web.|Las pruebas de la extensión pasan en los tres sistemas operativos de escritorio en entornos alojados con una CLI de prueba y VS Code 1.142.0. En macOS, la prueba con la CLI real se detuvo con el error previsto por falta de identidad antes de acceder al llavero. Quedan por verificar la solicitud de desbloqueo real, el eco del terminal, la versión mínima declarada de VS Code y el comportamiento de la CLI real en Windows y Linux. La extensión es una versión preliminar para uso local y aún no se ha publicado en el Marketplace. Consulta el [registro de pruebas por plataforma](https://github.com/getsotto/sotto-vscode/blob/main/spike/RESULTS.md).|
|[Acción de GitHub](https://github.com/getsotto/sotto-action)|Quien configure el flujo debe elegir una versión publicada concreta de la CLI con el formato `vX.Y.Z`. La acción no selecciona ni adopta automáticamente la versión más reciente. Su CI usa actualmente la CLI v0.15.0. La primera versión que incluía todas las plataformas de destino fue la v0.4.0.|Linux en x86_64 y ARM64, macOS en x86_64 y ARM64, y Windows en x86_64.|El flujo de pruebas de la acción comprueba la instalación en las plataformas de la matriz de publicación y verifica casos de fallo en Linux y Windows. El 20 de diciembre de 2026, [la PR #60 de Action](https://github.com/getsotto/sotto-action/pull/60) verificó la CLI v0.15.0 tanto a través de `PATH` como ejecutando la salida `binary-path` en las cinco plataformas de destino, incluido PowerShell nativo en Windows ([ejecución 50605023785](https://github.com/getsotto/sotto-action/actions/runs/50605023785)). Setup solo verifica e instala el binario, por lo que la obtención y el descifrado ocurren en el paso posterior `sotto run` o `sotto export`. Las pruebas cubren la instalación de la versión fijada. No abarcan todas las funciones de la CLI en cada plataforma. Consulta el [flujo de pruebas de la acción](https://github.com/getsotto/sotto-action/blob/main/.github/workflows/test.yml) y la [documentación de plataformas](https://github.com/getsotto/sotto-action#inputs-and-outputs).|
|[Repositorio de ejemplos](https://github.com/getsotto/sotto-example)|La guía de uso local de Sotto en Linux fija la CLI en v0.9.0 para las pruebas. Esto no establece una versión mínima compatible.|Se comprueban ejemplos en nueve lenguajes en Linux, macOS y Windows.|Las comprobaciones de los ejemplos se ejecutan en los tres sistemas operativos. El recorrido completo con la CLI local (`status`, `init`, `env`, `set`, `ls`, `run`, `import` y `lock`/`unlock`) se ejecuta en Ubuntu con un llavero temporal de GNOME. Esta prueba no verifica el comportamiento de la CLI local ni del llavero en macOS o Windows. Consulta el [flujo de pruebas de los ejemplos](https://github.com/getsotto/sotto-example/blob/main/.github/workflows/check-examples.yml).|
|MCP local|Requiere una versión de la CLI que incluya `sotto mcp`, disponible en v0.11.1.|MCP local mediante la entrada y la salida estándar. No se ha certificado ningún host gráfico de agentes en particular. Que la CLI se compile para una plataforma no demuestra por sí solo que MCP funcione en ella.|Se realizó una prueba manual básica con un cliente que usaba la entrada y la salida estándar, secretos sintéticos y la revisión `153d85ab` en macOS 26.5.2 arm64. La prueba cubrió el desbloqueo por separado, la caducidad de la sesión, la inyección de secretos y la exclusión de la salida del proceso hijo del resultado de MCP. Aún no se han realizado pruebas básicas de MCP en Linux o Windows ni pruebas con hosts gráficos. Consulta la [guía de tareas para agentes](AGENT-WORKFLOWS.es.md) para conocer las interacciones admitidas y los límites de seguridad.|

## Cómo mantener esta página al día

Actualiza esta página con cada publicación de la CLI y cuando cambien la versión mínima requerida por una integración, las plataformas que declara o los resultados de sus pruebas. Respalda las afirmaciones sobre plataformas con las pruebas de la propia integración o con registros de comprobaciones manuales. Si una función solo está en el código de `main`, indícala como pendiente de publicación hasta que se incluya en una versión publicada de la CLI.

Esta página recoge resultados de compatibilidad. No constituye una certificación de seguridad. Sotto aún no ha llegado a la versión 1.0 ni se ha sometido a una auditoría criptográfica independiente. Consulta la [política de seguridad](SECURITY.md) antes de decidir si se ajusta a tus necesidades.
