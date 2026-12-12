# Como escolher a versão da CLI e a pasta de instalação

O [instalador para shell](install.sh) e o [instalador para PowerShell](install.ps1) aceitam duas variáveis de ambiente:

- `SOTTO_VERSION`: informe a tag exata da versão, incluindo o prefixo `v`. Deixe a variável vazia ou sem definir para instalar a versão publicada mais recente. Escolha uma tag na [página de versões](https://github.com/getsotto/sotto/releases).
- `SOTTO_INSTALL_DIR`: indica onde colocar o executável. Se a variável estiver vazia ou não estiver definida, a pasta será `~/.local/bin` no macOS e no Linux ou `%LOCALAPPDATA%\sotto\bin` no Windows.

A tag `v0.9.0` serve de exemplo e pode haver versões mais recentes. Se a pasta escolhida já contiver uma instalação do Sotto, o instalador substituirá o executável dessa pasta. Você pode manter outras instalações no computador.

## macOS e Linux

Passe as variáveis para `sh`, à direita do pipe:

```sh
curl -fsSL https://raw.githubusercontent.com/getsotto/sotto/main/install.sh |
  SOTTO_VERSION="v0.9.0" SOTTO_INSTALL_DIR="$HOME/Sotto CLI/bin" sh
"$HOME/Sotto CLI/bin/sotto" --version
command -v sotto
```

Essas atribuições só valem para o processo do instalador, portanto não é preciso limpar as variáveis depois. Se você as definir para `curl`, os valores não serão repassados a `sh`.

## Windows PowerShell

Defina as variáveis antes de executar o instalador. O exemplo salva os valores anteriores e os restaura ao final, mesmo que a instalação falhe:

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

Se uma das variáveis não estava definida antes, restaurar seu valor nulo remove a configuração temporária. Antes de limpar uma variável, verifique se ela já tinha um valor que você deseja manter.

## Como verificar qual instalação está em uso

Os comandos acima que usam o caminho completo verificam a versão do executável na pasta escolhida. Os comandos `command -v sotto` e `Get-Command sotto` mostram o que o terminal encontra em `PATH` quando você digita apenas `sotto`. Ele ainda pode encontrar uma instalação anterior ou não encontrar nenhum comando.

O instalador não altera `PATH`. Para dar prioridade à pasta do exemplo na sessão atual do terminal, execute o comando correspondente:

```sh
export PATH="$HOME/Sotto CLI/bin:$PATH"
```

```powershell
$env:Path = "$env:LOCALAPPDATA\Sotto CLI\bin;$env:Path"
```

Verifique novamente qual executável o terminal encontra. Para manter essa configuração nas próximas sessões, adicione a pasta à configuração de inicialização do shell ou à variável `PATH` do seu usuário no Windows.

`SOTTO_INSTALL_DIR` define apenas o local do executável. `SOTTO_DATA_DIR` define onde ficam os dados locais do aplicativo. Alterar essas variáveis não basta para migrar uma conta. Guarde seu Kit de Emergência em um local seguro ao trocar de instalação ou dispositivo.

A verificação da soma de controle e as verificações opcionais com Sigstore continuam valendo. Consulte a [seção de instalação do README](README.pt-BR.md#instalação) para saber como verificar a instalação e usar o Homebrew. As etapas de verificação manual estão em [SECURITY.md](SECURITY.md).

## Como remover uma cópia instalada por script

Os instaladores copiam um único executável, `sotto` (ou `sotto.exe` no Windows), para a pasta de instalação. Para remover essa cópia, exclua apenas esse arquivo. Se você usou o Homebrew, siga as instruções da fórmula no [README](README.pt-BR.md#homebrew-prévia).

Primeiro, confira o conteúdo da pasta e qual executável o terminal encontra quando você digita `sotto`. A pasta padrão é `~/.local/bin`. Se escolheu outra, substitua esse valor pela pasta informada em `SOTTO_INSTALL_DIR`, por exemplo `"$HOME/Sotto CLI/bin"`. Mantenha as aspas duplas para que um caminho com espaços seja tratado como um único argumento:

```sh
dir="$HOME/.local/bin"
ls -l "$dir/sotto"
command -v sotto
```

Se a listagem mostrar o arquivo que você quer remover, exclua apenas esse arquivo:

```sh
rm "$dir/sotto"
```

No Windows PowerShell, a pasta padrão é `%LOCALAPPDATA%\sotto\bin`. Se você escolheu outro local, use a pasta informada em `SOTTO_INSTALL_DIR`:

```powershell
$dir = "$env:LOCALAPPDATA\sotto\bin"
Get-Item -LiteralPath "$dir\sotto.exe"
Get-Command sotto -ErrorAction SilentlyContinue
```

```powershell
Remove-Item -LiteralPath "$dir\sotto.exe"
```

A remoção do executável preserva os dados do cofre, os arquivos do projeto e o Kit de Emergência. Os dados locais ficam na pasta de dados de aplicativos do sistema operacional ou na pasta indicada por `SOTTO_DATA_DIR`, caso você tenha definido essa variável. Os comandos de remoção acima indicam um único arquivo. Antes de excluir qualquer coisa, verifique se `SOTTO_DATA_DIR` aponta para uma pasta diferente da pasta de instalação ou se a variável está sem definir. Se o instalador copiou scripts de autocompletar para pastas de autocompletar já existentes no shell, esses arquivos também são preservados.

Em seguida, verifique novamente qual executável o terminal encontra:

```sh
command -v sotto
```

```powershell
Get-Command sotto -ErrorAction SilentlyContinue
```

Se aparecer um caminho, o shell agora encontra outra instalação, por exemplo uma cópia anterior que vem primeiro em `PATH` ou a versão instalada pelo Homebrew. Confira a versão com `sotto --version` antes de usá-la. Se não houver saída, nenhum executável `sotto` está acessível por `PATH`.
