# Como usar a CLI em scripts e interpretar os códigos de saída

Esta referência descreve o comportamento atual da CLI. A função [`Error::exit_code`](crates/cli/src/error.rs) associa os erros do Sotto aos códigos de saída. A análise dos argumentos e a execução de processos ficam em [`main.rs`](crates/cli/src/main.rs).

## Códigos de saída do Sotto

Quando o próprio Sotto executa um comando, o código de saída do processo indica a categoria geral do erro. Como várias causas têm o mesmo código, consulte o diagnóstico para identificar a falha específica.

|Código|Significado|
|------|-----------|
|0|O comando terminou sem erro. Isso inclui exibir a ajuda ou a versão e cancelar algumas solicitações interativas. Os dados podem ter permanecido inalterados.|
|1|A entrada ou a configuração é inválida, a identidade já foi inicializada ou a operação foi recusada por causa de uma cota ou de um recurso não habilitado.|
|2|O comando foi usado incorretamente ou faltou um argumento obrigatório. Em uma sessão não interativa, executar `sotto` sem argumentos também retorna 2 e exibe a ajuda na saída de erro padrão (stderr).|
|3|Não foi possível encontrar a configuração do projeto (`sotto.toml`) ou o projeto, ambiente ou segredo solicitado.|
|4|O armazenamento está bloqueado, nenhuma identidade foi configurada ou uma operação criptográfica falhou.|
|5|Erro de armazenamento, de entrada e saída, do chaveiro do sistema operacional, de rede, de transporte ou do servidor. Esse código também pode indicar uma ação proibida, uma resposta de login antiga e incompatível com a CLI ou um recurso opcional indisponível no servidor.|
|6|Houve um conflito entre alterações simultâneas.|
|7|A operação exige que a conta atenda aos requisitos do Sotto Cloud ou o servidor limitou a taxa de requisições.|

Erros de uso detectados na análise dos argumentos normalmente retornam 2. Pedir explicitamente `--help` ou `--version` retorna 0. Se o comando costuma abrir um seletor interativo, passe os argumentos no script quando não for possível solicitar uma escolha ao usuário.

O manipulador principal da CLI escreve os erros de execução em stderr no formato `error: <diagnostic>`. O analisador de argumentos também escreve em stderr quando há erro de uso. Quando você pede a ajuda ou a versão, a resposta vai para a saída padrão (stdout). Avisos e mensagens de progresso podem aparecer em stderr mesmo quando o comando termina com sucesso.

Guarde os diagnósticos para investigar erros que compartilham um código. O texto dessas mensagens pode mudar, então evite basear a lógica do script nele. Quando um comando oferecer `--json`, use essa opção para obter a saída estruturada documentada e verifique também o código de saída do processo.

## Como capturar o código de saída imediatamente

Este exemplo para shell POSIX lista os metadados dos ambientes e descarta stdout. Ele não solicita os valores dos segredos nem habilita a saída em texto simples. É preciso ter um projeto do Sotto já configurado e o acesso local que o comando normalmente exige.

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

Guarde `$?` antes de executar outro comando, pois esse comando substituirá o valor. A estrutura `if` permite tratar a falha mesmo quando o script usa `set -e`. Evite `if ! sotto ...; then status=$?; fi`: dentro desse bloco, `$?` contém o resultado da negação e o código de saída original se perde.

Um código de saída 5 ou 7, por si só, não justifica uma nova tentativa automática. O código 5 abrange erros de permissão e de armazenamento local, além de falhas de transporte. O código 7 pode indicar tanto uma restrição de acesso ao serviço quanto um limite na taxa de requisições. Decida como proceder com base na operação e no diagnóstico. Se fizer sentido tentar novamente, defina uma política explícita para isso.

## `sotto run` e o programa iniciado

O comando `sotto run -- <command> [args...]` prepara o ambiente com os segredos e inicia o programa solicitado. Falhas na configuração, no desbloqueio, na preparação do ambiente ou na inicialização do programa seguem a tabela de códigos do Sotto acima. Por exemplo, um erro de entrada e saída ao iniciar o programa retorna 5.

Depois que o programa inicia, o resultado depende de como ele termina:

- **Unix:** o Sotto usa `exec` para substituir seu próprio processo pelo programa. Isso preserva o código de saída e o comportamento do programa diante de sinais. Se `exec` falhar, o Sotto informa o erro de inicialização. Quando um sinal encerra o programa, a representação numérica depende do shell ou da API de processos que observa o encerramento.
- **Outras plataformas:** o Sotto inicia o programa, espera que ele termine e sai com o código numérico retornado. Se a API de processos não fornecer um código numérico, a implementação atual retorna 1. Uma falha de entrada e saída ao iniciar o processo ou aguardar seu término é informada como erro do Sotto.

Por exemplo, em um projeto configurado e acessível em um sistema com `sh`:

```sh
sotto run -- sh -c 'exit 42'
```

Se o programa iniciar com sucesso, 42 é o código de saída dele. Não existe uma categoria de erro do Sotto com esse número. Um programa também pode retornar códigos de 1 a 7 por motivos próprios. Só pelo número não dá para saber se o Sotto falhou antes de iniciar o programa ou se o próprio programa retornou aquele código. Leve isso em conta ao tratar falhas em scripts de build e tarefas de CI.

## Script project tasks

Use `sotto task ls --json` to discover declarations. It returns an array ordered by task name. Each item contains `name`, `description` and `environments`. Discovery works without opening the vault or approval store.

Run `sotto task check <task> --env <environment> --json` to check the declaration, executable and current local approval before attempting execution. It does not open the vault or inspect unlock state. A `ready` result means the approval checks passed. Execution rechecks them and can still fail if the vault is locked or the project changes.

Run `sotto task run <task> --env <environment> --json` for the execution outcome. Both commands emit an object with `task`, `environment`, `status`, `reason` and `exit_code`. Check the process status as well. Argument parser errors can occur before a JSON result is available. The child exit code, when available, appears in `exit_code`. Child output is discarded.

Use `reason` for automated decisions. For example, `approval_required` needs local approval, `environment_not_allowed` means the task declaration disallows that environment, and `locked` means the developer needs to unlock the vault separately.

Through MCP, pass the optional boolean `include_reason: true` to `run_task` to receive a `reason` field on a result whose status is `error`. Existing callers can omit the argument and receive the existing result shape. Task execution outcomes such as `failed` and `timed_out` already have distinct status values.
