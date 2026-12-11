# Elegir la versión de la CLI y la carpeta de instalación

El [instalador para shell](install.sh) y el [instalador para PowerShell](install.ps1) admiten dos variables de entorno:

- `SOTTO_VERSION`: la etiqueta exacta de la versión, incluido el prefijo `v`. Si dejas la variable sin definir o vacía, se instala la última versión publicada. Puedes elegir una etiqueta en la [página de versiones](https://github.com/getsotto/sotto/releases).
- `SOTTO_INSTALL_DIR`: la carpeta donde se guarda el ejecutable. Si dejas la variable sin definir o vacía, se usa `~/.local/bin` en macOS y Linux o `%LOCALAPPDATA%\sotto\bin` en Windows.

La etiqueta `v0.9.0` se usa como ejemplo y puede haber versiones más recientes. Si instalas Sotto en una carpeta que ya contiene el programa, se reemplaza el ejecutable de esa carpeta. Puedes conservar otras instalaciones en el equipo.

## macOS y Linux

Pasa las variables a `sh`, a la derecha de la barra vertical:

```sh
curl -fsSL https://raw.githubusercontent.com/getsotto/sotto/main/install.sh |
  SOTTO_VERSION="v0.9.0" SOTTO_INSTALL_DIR="$HOME/Sotto CLI/bin" sh
"$HOME/Sotto CLI/bin/sotto" --version
command -v sotto
```

Estas asignaciones solo afectan al proceso del instalador, así que después no hace falta borrar las variables. Si las asignas a `curl`, sus valores no llegarán a `sh`.

## Windows PowerShell

Define las variables antes de ejecutar el instalador. Este ejemplo guarda los valores anteriores y los restaura al terminar, incluso si falla la instalación:

```powershell
$previousVersion = $env:SOTTO_VERSION
$previousInstallDir = $env:SOTTO_INSTALL_DIR
try {
    $env:SOTTO_VERSION = 'v0.9.0'
    $env:SOTTO_INSTALL_DIR = "$env:LOCALAPPDATA\Sotto CLI\bin"
    irm https://raw.githubusercontent.com/getsotto/sotto/main/install.ps1 | iex
    & "$env:SOTTO_INSTALL_DIR\sotto.exe" --version
    Get-Command sotto -ErrorAction SilentlyContinue
} finally {
    $env:SOTTO_VERSION = $previousVersion
    $env:SOTTO_INSTALL_DIR = $previousInstallDir
}
```

Si alguna variable estaba sin definir, al restaurar su valor nulo se elimina el ajuste temporal. Antes de borrar una variable, comprueba si ya tenía un valor que quieras conservar.

## Comprobar qué instalación estás usando

Los comandos anteriores que indican la ruta completa comprueban la versión del ejecutable en la carpeta elegida. Con `command -v sotto` y `Get-Command sotto` puedes ver qué encuentra el sistema en `PATH` cuando escribes `sotto`. Puede que encuentre una instalación anterior o que no encuentre ninguna.

El instalador conserva el valor de `PATH`. Para dar prioridad a la carpeta del ejemplo durante la sesión actual, ejecuta el comando que corresponda:

```sh
export PATH="$HOME/Sotto CLI/bin:$PATH"
```

```powershell
$env:Path = "$env:LOCALAPPDATA\Sotto CLI\bin;$env:Path"
```

Vuelve a comprobar qué ejecutable encuentra el sistema. Para usar esa carpeta en futuras sesiones, añádela a la configuración de inicio de tu shell o a la variable `PATH` de tu usuario en Windows.

`SOTTO_INSTALL_DIR` solo determina la ubicación del ejecutable. `SOTTO_DATA_DIR` determina dónde se guardan los datos locales de la aplicación. Cambiar estas variables no basta para migrar una cuenta. Guarda tu Emergency Kit en un lugar seguro cuando cambies de instalación o de dispositivo.

También se comprueba la suma de verificación y se mantienen las comprobaciones opcionales de Sigstore. Consulta la [sección de instalación del README](README.es.md#instalación) para obtener instrucciones sobre la verificación y Homebrew, y [SECURITY.md](SECURITY.md) para ver los pasos de verificación manual.

## Desinstalar una copia instalada mediante un script

Los instaladores copian un único ejecutable, `sotto` (o `sotto.exe` en Windows), en la carpeta de instalación. Para desinstalar esa copia, borra solo ese archivo. Si usaste Homebrew, sigue las instrucciones de la fórmula en el [README](README.es.md#homebrew-versión-preliminar).

Primero comprueba qué contiene la carpeta y qué ejecutable se encuentra al escribir `sotto`. La carpeta predeterminada es `~/.local/bin`. Si elegiste otra carpeta, sustituye ese valor por la ruta que pasaste en `SOTTO_INSTALL_DIR`, por ejemplo `"$HOME/Sotto CLI/bin"`. Conserva las comillas dobles para que una ruta con espacios se interprete como un solo argumento:

```sh
dir="$HOME/.local/bin"
ls -l "$dir/sotto"
command -v sotto
```

Si en el listado aparece el archivo que quieres eliminar, borra solo ese archivo:

```sh
rm "$dir/sotto"
```

En Windows PowerShell, la carpeta predeterminada es `%LOCALAPPDATA%\sotto\bin`. Si elegiste otra carpeta, usa la que indicaste en `SOTTO_INSTALL_DIR`:

```powershell
$dir = "$env:LOCALAPPDATA\sotto\bin"
Get-Item -LiteralPath "$dir\sotto.exe"
Get-Command sotto -ErrorAction SilentlyContinue
```

```powershell
Remove-Item -LiteralPath "$dir\sotto.exe"
```

Al eliminar el ejecutable se conservan los datos de la bóveda, los archivos del proyecto y el Emergency Kit. El almacén local está en la carpeta de datos de aplicaciones del sistema operativo o, si definiste `SOTTO_DATA_DIR`, en la carpeta que indicaste. Los comandos anteriores solo actúan sobre un archivo. Antes de eliminar nada, comprueba que `SOTTO_DATA_DIR` no apunte a la carpeta de instalación. Si ya existían carpetas de autocompletado para tu shell y el instalador copió scripts en ellas, esos archivos también se conservan.

Después, vuelve a comprobar qué ejecutable encuentra el sistema:

```sh
command -v sotto
```

```powershell
Get-Command sotto -ErrorAction SilentlyContinue
```

Si aparece una ruta, tu shell ahora encuentra otra instalación, por ejemplo una copia anterior que figura antes en `PATH` o la instalada con Homebrew. Comprueba su versión con `sotto --version` antes de usarla. Si no aparece nada, ya no queda ningún `sotto` en `PATH`.
