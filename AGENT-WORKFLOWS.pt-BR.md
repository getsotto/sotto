# Como executar tarefas do projeto com um agente local

O Sotto disponibiliza as tarefas declaradas pelo projeto a um agente de programação local por meio de um servidor MCP que se comunica pela entrada e pela saída padrão. O agente pode consultar os nomes das tarefas e pedir a execução de uma tarefa aprovada. Ele não pode fornecer comandos, argumentos, nomes de segredos nem seus valores. Este guia descreve o comportamento atual da CLI. Se um comando estiver ausente, consulte `sotto --help` para ver quais comandos a versão instalada do Sotto oferece.

Try the [disposable reference project](examples/agent-onboarding/README.md) with synthetic data in a separate OS user or disposable VM before connecting a project with real credentials. Sotto shares OS keychain credentials across data directories within the same credential store. The reusable [Sotto agent skill](skills/sotto-agent-tasks/SKILL.md) guides task discovery and execution.

Para avaliar texto em um ambiente isolado, consulte o [intermediário local de modelos](MODEL-BROKER.md).

## Limites de segurança

Ao aprovar uma tarefa, você autoriza o código atual do projeto a ser executado com os segredos em texto claro de um ambiente específico do Sotto. A tarefa pode ler, enviar, exibir, transformar ou divulgar esses segredos de outras formas. O Sotto não executa a tarefa em um ambiente isolado. Só aprove a tarefa se você confiar na cópia de trabalho do projeto, no código e nas dependências.

O Sotto armazena as aprovações nos dados locais do usuário, fora da cópia de trabalho do projeto. Cada aprovação vale para um projeto, uma declaração de tarefa, o caminho do executável encontrado e um ambiente específico. Se você alterar campos que afetam a execução ou se o executável for encontrado em outro caminho, será preciso aprovar a tarefa novamente. O arquivo de tarefas no repositório declara quais tarefas podem ser solicitadas. A presença do arquivo por si só não concede acesso aos segredos.

O processo que executa a tarefa recebe os segredos do ambiente selecionado como variáveis de ambiente. O Sotto descarta a saída padrão e a saída de erro da tarefa e gera seu próprio resumo do resultado. Isso não oculta os segredos: o código do projeto ainda pode divulgá-los por outros meios. Nunca armazene valores de segredos no arquivo de tarefas nem no banco de dados de aprovações.

## Declare uma tarefa

Se o diretório ainda não for um projeto Sotto, execute primeiro `sotto init`. Crie o arquivo `sotto.tasks.toml` na raiz do projeto. Neste exemplo, a tarefa disponibiliza o script `npm test` já existente no projeto para o ambiente `dev`.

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

O arquivo usa o formato TOML e contém `version = 1` e uma ou mais entradas `[[task]]`. Cada tarefa tem um nome exclusivo em minúsculas, uma descrição, um executável fixo, uma lista ordenada de argumentos (`args`) e pelo menos um ambiente permitido (`environments`). O campo opcional `working_directory` aceita um caminho absoluto ou relativo à raiz do projeto Sotto. Por padrão, a tarefa usa a raiz do projeto como diretório de trabalho. O campo opcional `timeout_seconds` aceita valores de 1 a 3600. Se você o omitir, a tarefa poderá ser executada por até 600 segundos. A validação rejeita campos desconhecidos e declarações inválidas. Mantenha os comandos e argumentos visíveis para quem revisa o código. Nunca inclua segredos nesse arquivo.

A versão 1 passa todos os segredos e herda o ambiente do processo pai. Para limitar o acesso, use `version = 2` e adicione uma tabela `[task.permissions]` a cada tarefa. Use os nomes reais dos segredos, nunca os valores. Os nomes ficam visíveis no repositório. Use `secrets = []` para não passar segredos. Segredos ausentes ou inutilizáveis impedem a execução. O cofre deve estar desbloqueado.

```toml
[task.permissions]
secrets = ["TEST_DATABASE_URL"]
inherit_environment = false
```

A versão 2 remove as variáveis herdadas por padrão. Confira se o programa funciona sem as configurações de `PATH` e da pasta pessoal. Use `inherit_environment = true` somente se a tarefa puder receber outras variáveis do processo pai, que podem conter credenciais. O Sotto remove as próprias variáveis de credenciais em ambas as versões. Revise e aprove novamente após mudar as permissões.

Valide a declaração antes de aprovar a tarefa.

```sh
sotto task validate
```

Liste as tarefas declaradas no projeto.

```sh
sotto task ls
sotto task ls --json
```

O array JSON é ordenado pelo nome da tarefa. Cada item inclui o nome da tarefa (`name`), sua descrição (`description`) e os ambientes permitidos (`environments`) na ordem em que foram declarados. Consulte o comando e um exemplo de saída em [Scripts da CLI](CLI-SCRIPTING.pt-BR.md#task-discovery-json).

## Aprove e execute tarefas pela CLI

Na versão 2, defina `approval` em `[task.permissions]`. O padrão `persistent` mantém o comportamento da versão 1. Com `once`, as verificações e falhas ao preparar segredos preservam a aprovação. Uma única execução a consome antes da inicialização, mesmo que o processo não inicie. Com `session`, desbloqueie antes de aprovar. Bloquear o cofre ou deixar a sessão expirar encerra a sessão e invalida as aprovações dela. Executar `sotto unlock` novamente durante uma sessão válida não altera o prazo de expiração nem as aprovações. Se a sessão usar o formato antigo, execute `sotto lock` e depois `sotto unlock` antes de aprovar. Registros expirados podem continuar visíveis.

Com `always-ask`, execute a tarefa em um terminal interativo com `sotto task run` sem `--json`. Revise o comando a cada execução. Esse modo não armazena aprovações e bloqueia o MCP e execuções não interativas. O exemplo a seguir vale para os outros modos.

Se uma solicitação MCP estiver limitada por `sotto mcp --session <id>` e precisar de aprovação interativa, use o mesmo ID ao encaminhá-la. Execute `sotto task run <task> --env <environment> --session <id>` em um terminal interativo, sem `--json`. Nunca omita o ID. Se o resultado for `approval_unavailable`, confira a aprovação da tarefa e a sessão antes de tentar novamente com o mesmo ID.

A aprovação é local e interativa. Antes de pedir sua confirmação, o Sotto mostra a identidade do projeto, o caminho do executável encontrado, cada argumento, o diretório de trabalho, o ambiente e o tempo limite. Confira essas informações e leia o aviso de segurança antes de aprovar.

```sh
sotto unlock
sotto task approve test --env dev
```

Execute a tarefa na mesma sessão. Se ela terminou, desbloqueie novamente e renove a aprovação de sessão antes de executar a tarefa.

```sh
sotto task run test --env dev
```

O ambiente selecionado deve constar na declaração da tarefa. A CLI exibe o status e o resumo gerados pelo Sotto e descarta a saída do processo filho. A CLI informa que a tarefa falhou se o processo terminar com código diferente de zero, exceder o tempo limite, for cancelado ou não conseguir iniciar.

No diretório do projeto, você pode consultar e revogar as aprovações locais.

```sh
sotto task approvals
sotto task approvals --env dev
sotto task approvals --json
sotto task approvals --json --env staging
sotto task revoke test --env dev
```

Com `--json`, a CLI exibe um único array das aprovações armazenadas, com os campos `task` e `environment`. Se nenhum registro corresponder aos filtros, o resultado será `[]`. Sem `--env`, a lista abrange todos os ambientes com registros neste projeto, inclusive os que não são o padrão. A saída padrão contém apenas JSON. As mensagens de diagnóstico são enviadas para a saída de erro. Os registros correspondem ao identificador do projeto e ao caminho canônico da sua raiz. A lista é ordenada pelo nome da tarefa e depois pelo ambiente. A presença de uma aprovação na lista não garante que a tarefa possa ser executada naquele momento.

Neste exemplo, o projeto tem três aprovações armazenadas em dois ambientes.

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

Ao filtrar pelo ambiente de homologação, o resultado inclui as duas tarefas aprovadas para esse ambiente.

```sh
sotto task approvals --json --env staging
```

```json
[
  {"environment": "staging", "task": "deploy"},
  {"environment": "staging", "task": "deploy-preview"}
]
```

Ao revogar uma aprovação, você impede que a CLI ou o servidor MCP execute a tarefa naquele ambiente até que ela seja aprovada novamente. A aprovação anterior também perde a validade se a declaração da tarefa ou o caminho do executável mudar.

## Conecte um host MCP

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

Peça ao agente que liste as tarefas do Sotto. Antes de solicitar uma tarefa aprovada, execute `sotto unlock` em outro terminal com o mesmo armazenamento local. O servidor não lê senhas do fluxo de entrada do MCP. É possível listar tarefas com a sessão bloqueada. Se a sessão estiver bloqueada ou expirada, a execução falhará com instruções para desbloqueá-la.

To use the [skill](skills/sotto-agent-tasks/SKILL.md), copy its directory into `.agents/skills/` at the Codex project root or `.claude/skills/` at the Claude Code project root and start a fresh session. With another host, load `SKILL.md` as task instructions if the host supports that. The skill assumes MCP is already connected. For example, ask it to list the tasks, then ask it to run `check-fixture` in `dev` if you are working through the synthetic example.

O Sotto oferece duas ferramentas.

- `list_tasks` retorna os nomes, as descrições e os ambientes permitidos das tarefas declaradas. A ferramenta não revela o status das aprovações nem os nomes ou valores dos segredos.
- `run_task` aceita uma tarefa declarada (`task`) e um ambiente permitido (`environment`). Não aceita comandos, argumentos nem valores de segredos. Em caso de sucesso, a resposta contém `task`, `environment`, `status`, `exit_code` e um resumo gerado pelo Sotto no campo `summary`. A saída do processo filho é descartada. Se o esquema incluir o booleano opcional `include_reason`, passe `true` para receber um código estável em `reason` quando houver `status: "error"`. Por exemplo, `approval_required` significa que a tarefa exige aprovação local ou confirmação interativa. `environment_not_allowed` significa que a declaração da tarefa não permite esse ambiente. Se omitir a opção, os campos da resposta permanecem iguais.

O servidor usa a entrada e a saída padrão para as mensagens do protocolo MCP. Evite iniciá-lo por meio de um programa que escreva suas próprias mensagens na saída padrão. Para encerrar o servidor, pressione Ctrl+C ou pare o host. O Sotto cancela as tarefas em andamento e aguarda o encerramento delas antes de sair.

## Solução de problemas

- **Projeto Sotto não encontrado.** Execute o comando no diretório do projeto ou em um de seus subdiretórios. Confira se `sotto init` criou a configuração do projeto.
- **Arquivo de tarefas ausente ou inválido.** Crie ou corrija `sotto.tasks.toml` e execute `sotto task validate` ou `sotto task ls`. O Sotto rejeita campos desconhecidos, nomes duplicados e versões de arquivo incompatíveis.
- **Como consultar declarações e aprovações.** Use `sotto task ls` para listar as tarefas declaradas em `sotto.tasks.toml`. Use `sotto task approvals` para ver quais delas receberam aprovação local de um desenvolvedor e para quais ambientes.
- **Ambiente não permitido.** Adicione o ambiente à lista `environments` da tarefa, revise a alteração e aprove a tarefa novamente para esse ambiente.
- **Nenhuma aprovação válida.** Com `always-ask`, use `sotto task run` sem `--json` em um terminal interativo. Nos outros modos, confira o comando exibido e execute `sotto task approve <name> --env <environment>` em um terminal interativo. Se a declaração ou o caminho do executável mudar, será preciso aprovar a tarefa novamente.
- **Cofre bloqueado ou sessão expirada.** Execute `sotto unlock` em outro terminal e tente novamente. O MCP não pode solicitar a senha pelo canal do protocolo.
- **O comando de aprovação não tem acesso a um terminal.** Execute o comando diretamente em um terminal interativo. O Sotto não cria aprovações a partir de comandos não interativos nem de solicitações MCP.
- **A tarefa excedeu o tempo limite.** O limite padrão é de 600 segundos e o máximo é de 3600 segundos. Se a tarefa precisar de outro limite, ajuste `timeout_seconds` na declaração. Revise a alteração e aprove a tarefa novamente.
- **O host MCP não encontra o projeto ou o executável.** Defina a raiz do projeto como diretório de trabalho do host. Se você indicar apenas o nome do executável, por exemplo `npm`, confira se o host consegue encontrá-lo usando o próprio `PATH`.

A CLI e o executor de tarefas são compatíveis com as plataformas indicadas para a versão atual do Sotto. No Unix, o executor encerra o grupo de processos. No Windows, ele interrompe o processo filho direto e aguarda seu término. Outros descendentes podem continuar em execução.
