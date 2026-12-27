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

## Analise o JSON depois de verificar o código de saída do Sotto

`sotto env ls --json` escreve um array de metadados dos ambientes na saída padrão. Cada entrada tem um campo de texto `name` e um campo booleano `active`. Uma lista vazia é representada por `[]`. A lista não contém valores secretos.

Este script de shell POSIX usa `jq` para imprimir os nomes dos ambientes. O script mantém visível a saída de erro padrão do Sotto e só executa o analisador se o Sotto terminar com sucesso.

```sh
if metadata=$(sotto env ls --json); then
    printf '%s\n' "$metadata" | jq -r '.[].name'
else
    status=$?
    printf 'sotto env ls failed (exit %s).\n' "$status" >&2 || :
    exit "$status"
fi
```

- **Exemplo simulado de sucesso (código de saída 0).** O Sotto retorna `[{"active":true,"name":"dev"},{"active":false,"name":"staging"}]`. O script imprime `dev` e `staging` em linhas separadas.
- **Exemplo simulado de falha (código de saída 3).** O Sotto informa na saída de erro padrão que falta a configuração do projeto. O script imprime `sotto env ls failed (exit 3).` na saída de erro padrão e termina com código 3 sem chamar `jq`.

Em um shell POSIX, um pipeline direto do Sotto para o `jq` retorna o código de saída do último comando. Verificar primeiro o código de saída da atribuição preserva o código de erro do Sotto. Se o Sotto terminar com sucesso, o código de saída do analisador passa a ser o do script.

## Saída do terminal sem formatação

Use `sotto --plain env ls` para desativar cores e elementos decorativos em um único comando. Para todos os comandos do Sotto em um shell, defina um valor não vazio para `NO_COLOR` com `export NO_COLOR=1`. Encaminhar a saída padrão por um pipeline também desativa a formatação automaticamente. Consulte [Temas de saída](README.md#output-themes) para mais detalhes sobre a formatação.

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

## Crie scripts para tarefas do projeto

Depois de obter uma cópia local do projeto Sotto e instalar a CLI, valide o manifesto no CI a partir da raiz do projeto.

```sh
sotto task validate
```

A validação falha se o TOML estiver malformado, a versão não for compatível, houver campos desconhecidos, valores ausentes ou inválidos, nomes de tarefas ou ambientes duplicados ou violações de políticas. Se o manifesto for válido, o comando termina com código de saída 0. A verificação não abre o cofre nem o armazenamento de aprovações.

<a id="task-discovery-json"></a>

Execute `sotto task ls --json` para listar as tarefas declaradas. O comando retorna um array ordenado pelo nome da tarefa. Cada item inclui `name` (o nome da tarefa), `description` (o que ela faz) e `environments` (os ambientes permitidos, na ordem em que foram declarados). A consulta não abre o cofre nem o armazenamento de aprovações.

```console
$ sotto task ls --json
[{"description":"Build the documentation","environments":["dev","staging"],"name":"build-docs"},{"description":"Run the test suite","environments":["dev"],"name":"test"}]
```

### Verificar se uma tarefa pode ser executada

O comando `sotto task check` verifica a declaração, o executável e a aprovação local. Ele não abre o cofre nem consome aprovações. Apenas as aprovações no modo `session` exigem o identificador do desbloqueio atual. Mesmo com um resultado `ready`, nenhum processo filho é iniciado, portanto `exit_code` é nulo. A execução repete as verificações e ainda pode falhar se o cofre estiver bloqueado ou se o projeto mudar.

**Aprovação válida para `test` em `dev` · status do processo 0**

```console
$ sotto task check test --env dev --json
{"environment":"dev","exit_code":null,"reason":null,"status":"ready","task":"test"}
```

**Tarefa `missing` não declarada · status do processo 3**

```console
$ sotto task check missing --env dev --json
{"environment":"dev","exit_code":null,"reason":"task_not_found","status":"blocked","task":"missing"}
```

**`prod` excluído pela declaração da tarefa · status do processo 1**

```console
$ sotto task check test --env prod --json
{"environment":"prod","exit_code":null,"reason":"environment_not_allowed","status":"blocked","task":"test"}
```

**Opção obrigatória `--env` omitida · status do processo 2**

```console
$ sotto task check test --json
{"environment":null,"exit_code":null,"reason":"environment_required","status":"blocked","task":"test"}
```

Antes de tentar novamente, localize a tarefa com `sotto task ls --json` e escolha um dos ambientes listados em `environments`.

**Aprovação no modo `always-ask` para `test` em `dev` · status do processo 1**

```console
$ sotto task check test --env dev --json
{"environment":"dev","exit_code":null,"reason":"approval_required","status":"blocked","task":"test"}
```

Ao receber `approval_required`, verifique o modo de aprovação com `sotto task show test`. A falta de uma aprovação local pode gerar a mesma resposta que `always-ask`.

Com `always-ask`, `sotto task run test --env dev --json` retorna o mesmo resultado sem solicitar confirmação. `sotto task approve` recusa tarefas no modo `always-ask`. Os outros modos exigem uma aprovação local válida.

Interrompa a automação nesse ponto. Uma pessoa executa o comando abaixo em um terminal local interativo, sem `--json`, analisa a solicitação e decide se concede a aprovação. Use este primeiro comando apenas para solicitações sem ID de sessão.

```sh
sotto task run test --env dev
```

Para uma solicitação limitada por `sotto mcp --session <id>`, mantenha o mesmo ID de sessão. No terminal local, defina `session_id` com esse ID antes de executar o comando.

```sh
sotto task run test --env dev --session "$session_id"
```

Se o resultado for `approval_unavailable`, confira a aprovação da tarefa e a sessão antes de tentar novamente com o mesmo ID.

### Consultar os resultados das tarefas em JSON

Use `sotto task run <task> --env <environment> --json` para obter o resultado da execução. Ambos os comandos que retornam JSON exigem `--env` e usam os cinco campos mostrados acima. Verifique o status do processo do Sotto e use `reason` para decisões automatizadas. O motivo `locked` indica que a pessoa desenvolvedora precisa desbloquear o cofre separadamente. As mensagens de diagnóstico são enviadas para a saída de erro. Podem ocorrer erros no analisador de argumentos antes que o JSON esteja disponível.

O campo JSON `exit_code` informa o código de saída do processo filho, quando disponível. Ao executar com saída em JSON, a saída do processo filho é descartada.

### Interpretar os resultados da execução de tarefas

Após as verificações preliminares, consulte `status` para saber o que aconteceu. Por exemplo, esta tarefa `verify` aprovada excedeu o limite de um segundo. O Sotto encerrou com código de saída 1.

```console
$ sotto task run verify --env dev --json
{"environment":"dev","exit_code":null,"reason":"timed_out","status":"timed_out","task":"verify"}
```

Em um segundo cenário de teste, o executável aprovado existia, mas seu interpretador estava ausente. O Sotto não conseguiu iniciar o processo filho e encerrou novamente com código de saída 1.

```console
$ sotto task run verify --env dev --json
{"environment":"dev","exit_code":null,"reason":"could_not_start","status":"could_not_start","task":"verify"}
```

Já um processo filho que termina com código 17 produz `status: failed` e `exit_code: 17`. O processo do Sotto ainda encerra com código de saída 1. Com `wait_failed`, o processo filho foi iniciado, mas o Sotto não conseguiu determinar como ele terminou. Verifique se houve efeitos colaterais antes de tentar novamente. A CLI informa `wait_failed` tanto em `status` quanto em `reason`, com valor nulo em `exit_code`.

Pressionar Ctrl+C durante uma execução da CLI pode resultar em `cancelled`. Isso significa que o executor recebeu uma solicitação de cancelamento. A CLI encerra com código de saída 1 e informa `cancelled` tanto em `status` quanto em `reason`, com valor nulo em `exit_code`.

O MCP não envia a resposta quando cancela uma solicitação em andamento. Se o executor registrou o cancelamento, `sotto task history --source mcp --json` o exibe. Aqui estão alguns campos de uma execução simulada.

```json
{"task_name":"slow","environment":"dev","source":"mcp","status":"cancelled","exit_code":null}
```

Se houver uma falha ao aguardar o processo filho, o MCP retorna `isError: true` e um objeto `structuredContent` com `status: wait_failed`, valor nulo em `exit_code` e um resumo. O histórico de tarefas também usa `wait_failed` quando o resultado é registrado.

Pelo MCP, passe o booleano opcional `include_reason: true` para `run_task` para receber o campo `reason` quando o status do resultado for `error`. Os chamadores atuais podem omitir o argumento e continuar recebendo o formato de resultado existente. Resultados de execução de tarefas, como `failed` e `timed_out`, já têm valores de status distintos.

### Consultar o histórico de tarefas

Execute `sotto task history --json` em uma cópia de trabalho do projeto para consultar as execuções locais recentes. Por exemplo, estas duas execuções simuladas terminaram no mesmo milissegundo.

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

`finished_at_ms` conta os milissegundos desde a época Unix. As execuções aparecem em ordem de conclusão, da mais recente à mais antiga. Se os horários de conclusão forem iguais, o registro com o maior `id` aparece primeiro. `duration_ms` indica o tempo decorrido em milissegundos. Se `exit_code` for nulo, o código de saída do processo filho não estava disponível. Consulte `status` para saber o resultado.

```sh
sotto task history test --json
sotto task history --source cli --json
sotto task history --source mcp --json
sotto task history --limit 5 --json
```

O primeiro comando seleciona a tarefa chamada `test`. Os dois seguintes selecionam as execuções iniciadas pela CLI e pelo MCP, respectivamente. Registros antigos com valor nulo em `source` não correspondem a nenhum dos dois filtros. `session_id` identifica a sessão fixada e é nulo para execuções sem sessão fixada e registros antigos sem metadados de sessão.

Os filtros são aplicados antes do limite. Por padrão, o comando retorna até 20 execuções. `--limit` aceita valores de 1 a 1.000. Se houver seis execuções que correspondam aos filtros, o último comando retorna as cinco mais recentes e omite a mais antiga. Se não houver correspondências, o resultado em JSON é `[]`.

## Gerar um modelo para um serviço

Suponha que o ambiente de homologação contenha `WEB_PORT`, `WEB_ORIGIN` e `WORKER_QUEUE`. Em um projeto desbloqueado, use um arquivo novo para o serviço web, pois o shell trunca um arquivo existente mesmo se o Sotto falhar.

```sh
sotto env template --env staging --prefix WEB_ > .env.web.example
```

O Sotto escreve os nomes correspondentes em ordem alfabética sem ler seus valores.

```dotenv
WEB_ORIGIN=
WEB_PORT=
```

O prefixo é literal e diferencia maiúsculas de minúsculas. Somente os nomes correspondentes precisam ser chaves dotenv válidas. Um prefixo vazio gera um erro, mas, se o prefixo não corresponder a nenhum nome, o comando termina com sucesso e deixa um arquivo vazio. Se o seu serviço exigir pelo menos um nome, verifique tanto o código de saída quanto o tamanho do arquivo antes de usar o modelo.

## Verificar um modelo com um token de máquina

`sotto check` compara um modelo dotenv com o seu ambiente local. Em um runner de CI ou de implantação que tem apenas um token de máquina, adicione `--machine` para comparar o modelo com o ambiente do token:

```sh
sotto check --machine .env.example --json
sotto check --machine --stdin --json < .env.example
```

Defina `SOTTO_TOKEN` e `SOTTO_SERVER`. Um login salvo e o servidor hospedado padrão nunca são usados. O token fixa o ambiente, portanto `--env` é rejeitado. Sem `--machine`, `sotto check` verifica o ambiente local, mesmo com `SOTTO_TOKEN` definido. As versões até a 0.15.0, inclusive, não têm `--machine`.

No GitHub Actions, [Sotto Check](https://github.com/getsotto/sotto-action/tree/v1.2.0/check) v1.2.0 usa a CLI v0.16.0. Após uma comparação válida, retorna apenas `missing-count`. Uma contagem positiva faz a etapa falhar. Em caso de erro operacional, a etapa falha sem retornar uma contagem.

Leia o relatório em stdout junto com o código de saída:

|Saída padrão|Código de saída|Significado|
|------------|---------------|-----------|
|`{"missing":[]}`|0|Todos os nomes necessários estão presentes.|
|`{"missing":["API_KEY"]}`|1|Os nomes listados estão faltando.|
|Vazia|Diferente de 0|A comparação não aconteceu.|

Um token rejeitado ou um modelo malformado também termina com 1, portanto só trate uma execução como configuração ausente quando stdout contiver um relatório. O diagnóstico vai para stderr.

Apenas os nomes são comparados. Os valores dos segredos não são descriptografados, entradas extras são ignoradas e uma verificação aprovada não diz nada sobre se um valor está correto ou atualizado. Um token perto de expirar exibe um aviso em stderr sem alterar o código de saída.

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
