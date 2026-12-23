# Compatibilidade do Sotto

Esta página registra a versão atual da CLI, os requisitos de versão das integrações mantidas pelo Sotto e os resultados dos testes por plataforma. Nem toda plataforma declarada foi testada com a CLI real. A coluna de resultados informa o que foi testado e, sempre que possível, traz um link para o registro correspondente.

## Versão de referência da CLI

O Sotto v0.16.0 (ainda não publicada) permite verificar arquivos dotenv com tokens de máquina. Consulte as [notas da versão](release-notes/0.16.0.md).

O Sotto v0.15.0 adiciona políticas de tarefas de projeto e inventários de sessões. Atualize todos os runners antes de confiar na política do projeto. Consulte as [instruções de atualização](release-notes/0.15.0.md).

Durante a validação do Access, a versão mais recente da CLI era a [v0.11.1](https://github.com/getsotto/sotto/releases/tag/v0.11.1), publicada em 25 de novembro de 2026. Ela inclui os comandos locais de MCP introduzidos no [PR #624](https://github.com/getsotto/sotto/pull/624).

O fluxo de publicação gera pacotes para macOS em Apple Silicon e Intel, Linux em x86_64 e ARM64 e Windows em x86_64. O [fluxo de publicação da CLI](.github/workflows/release.yml) define a matriz de compilação e testes. Compilar o pacote para um sistema operacional não basta para verificar todos os recursos interativos nem o comportamento do chaveiro nesse sistema.

## API HTTP do Sotto

A CLI e o aplicativo web solicitam a versão principal 1 com o cabeçalho `Sotto-API-Version: 1`. As versões da API são independentes dos números de versão do Sotto. As solicitações sem esse cabeçalho usam a versão 1 por padrão para que os clientes existentes possam continuar usando as mesmas URLs.

Para verificar uma implantação, confira os cabeçalhos da resposta a `GET /server/info`.

```sh
curl -i -H 'Sotto-API-Version: 1' "$SOTTO_SERVER/server/info"
```

Os servidores que reconhecem versões retornam `Sotto-API-Version: 1` e incluem `Sotto-API-Version` em `Vary`. Servidores mais antigos podem ignorar o cabeçalho da solicitação e omitir o da resposta. Configure os proxies reversos para encaminhar ambos os cabeçalhos e os caches compartilhados para respeitar `Vary`.

Somente o valor `1` é aceito, uma única vez. Se o valor estiver vazio, repetido, em uma lista separada por vírgulas ou não for compatível, o servidor responde com HTTP 400 e `X-Sotto-Error-Code: bad_request` antes de executar a operação. Os clientes devem ignorar campos desconhecidos na resposta. Alterações incompatíveis exigem uma nova versão principal e devem manter a versão 1 como padrão para solicitações sem versão explícita.

As verificações de integridade, as rotas administrativas, os redirecionamentos de login e retorno do GitHub, os webhooks dos provedores, a telemetria e o Sotto Access têm contratos próprios.

## Sotto Access

A primeira revisão do ramo principal que contém o contrato completo do servidor na versão 1 e a navegação web é `1cce26194223f004f3fec5441ef3bf1669cee1eb`. A versão proposta 0.12.0 usa o mesmo esquema. A tabela abaixo identifica as duas revisões usadas no ensaio de publicação.

|Componente|Referência usada na validação|
|----------|-----------------------------|
|Servidor Sotto, Caddyfile, aplicativo web e OpenAPI|[Código da versão candidata 0.12.0](https://github.com/getsotto/sotto/tree/2fe07addec009aea8c1412d754073cb93d13c143)|
|Cliente Access para Spring e ensaio de restauração|[Código do Access](https://github.com/getsotto/sotto-access/tree/888d6dca3779fbd45069e506f64ee885d28a617b)|
|Esquema de referência|[Especificação OpenAPI da versão 1](https://github.com/getsotto/sotto/blob/2fe07addec009aea8c1412d754073cb93d13c143/contracts/access/v1.openapi.yaml), SHA256 `e2b65d53b324ec1e32464d12d726676cbf0cd46b1a29486dcd105d7341485327`|

No ensaio de atualização com o Access desativado, a equipe iniciou a v0.11.1, criou uma sessão e concedeu acesso direto a um ambiente. Em seguida, iniciou a versão candidata com o mesmo banco PostgreSQL 16. A sessão e a permissão existentes continuaram funcionando após as migrações 77 a 79. Também foi possível iniciar outra sessão e conceder uma nova permissão direta. Com o Access ativado, o ensaio partiu da primeira revisão com a integração completa e preservou o banco de dados, as URLs e as chaves. Após a atualização, a equipe verificou, por meio do Caddy, o comprovante de conexão original e a credencial com escopo limitado. [Como reproduzir as atualizações do servidor](scripts/access-protocol-fixture.md#rehearse-a-server-upgrade)

Para repetir as verificações do Spring, use uma cópia de trabalho isolada de cada revisão indicada acima. Na cópia do Access, grave em `contracts/sotto/revision` o identificador do commit candidato do Sotto que será testado. Antes de iniciar o servidor, o executor de testes do Access verifica a revisão e compara os dois arquivos de esquema. Execute as verificações `--connections`, `--catalogue` e `--restore` com a cópia do Sotto e o Caddy. O teste do catálogo verifica o login pelo navegador e a navegação entre solicitações. O teste de restauração verifica um arquivo de backup do banco, a troca de proprietário e a exclusão permanente. Um cenário separado do Playwright testa a designação de revisores e o compartilhamento direto em sessões distintas do navegador. [Verificações do protocolo com Spring](https://github.com/getsotto/sotto-access/blob/888d6dca3779fbd45069e506f64ee885d28a617b/docs/protocol-gate.md)

Para executar o teste de login `--application` isoladamente nessa revisão do Access, prepare um banco de dados temporário do Access, exporte as variáveis `SPRING_DATASOURCE_URL`, `SPRING_DATASOURCE_USERNAME` e `SPRING_DATASOURCE_PASSWORD` correspondentes e execute o comando a seguir na cópia de trabalho do Access. A configuração de testes desativa a configuração automática do banco de dados, mas o serviço de retenção precisa de JDBC quando há um emissor configurado. Informar a fonte de dados explicitamente permitiu executar os quatro testes de login com a versão candidata. [Configuração do banco de testes](https://github.com/getsotto/sotto-access/blob/888d6dca3779fbd45069e506f64ee885d28a617b/docs/database.md)

```sh
SPRING_MAIN_SOURCES=org.springframework.boot.jdbc.autoconfigure.DataSourceAutoConfiguration \
  scripts/run-protocol-gate --application "$sotto_checkout" "$caddy"
```

Os backups de instalações do Access em servidores próprios têm uma janela de recuperação de 30 dias. Se o Sotto também precisar de recuperação, reaplique o registro cumulativo de exclusões mais recente antes de liberar o tráfego. [Pré-requisitos para recuperar o Sotto](deploy/ACCESS-ISSUER.md#check-connection-and-purge-status)

### Verifique as versões publicadas do Sotto e do Access

Depois que a versão aprovada do Sotto for publicada, identifique o commit da tag `v0.12.0`. Compare o arquivo `contracts/access/v1.openapi.yaml` dessa tag com o arquivo assinado da publicação e com a cópia do Access. Registre os hashes dos manifestos das imagens `ghcr.io/getsotto/sotto-server:v0.12.0` e `ghcr.io/getsotto/sotto-web:v0.12.0`. Os fluxos acionados pela tag geram a CLI, o contrato e as imagens a partir da mesma revisão. Use esses hashes e o commit da tag como referências fixas ao validar a imagem do Access, que é publicada separadamente. [Verificação de versões publicadas](SECURITY.md#verifying-releases) · [Fluxo de publicação das imagens](.github/workflows/images.yml)

## Formas de integrar o Sotto

As integrações abaixo foram examinadas em 1º de novembro de 2026.

|Integração|Requisitos de versão da CLI|Plataformas declaradas|Resultados e limitações dos testes|
|----------|---------------------------|----------------------|----------------------------------|
|[Tap do Homebrew](https://github.com/getsotto/homebrew-tap)|A fórmula atualmente distribui a v0.9.0. Os usuários recebem a versão revisada que a fórmula especifica.|macOS 15 ou posterior. Apple Silicon é a plataforma principal. O suporte a Intel é oferecido na medida do possível e se enquadra no nível 3 do Homebrew.|Os testes da fórmula e do pacote cobrem o macOS 15 e 26 em Apple Silicon e Intel. O tap ainda é uma prévia. Antes do lançamento, falta verificar a abertura de um PR pelo fluxo, a abertura controlada de um PR de atualização pelo bot e o funcionamento da identidade em um teste isolado no Apple Silicon. A execução agendada do atualizador e o teste básico de identidade em Intel também estão pendentes. Consulte o [registro de preparação para o lançamento](https://github.com/getsotto/homebrew-tap/blob/main/releases/READINESS.md).|
|[Extensão do VS Code](https://github.com/getsotto/sotto-vscode)|Requer a CLI do Sotto 0.9.0 ou posterior.|VS Code para desktop 1.85 ou posterior no macOS, Windows e Linux. Não há suporte para Remote SSH, WSL, contêineres de desenvolvimento nem VS Code para a Web.|Os testes da extensão passam nos três sistemas para desktop em ambientes hospedados, com uma CLI de teste e o VS Code 1.142.0. No macOS, um teste com a CLI real parou no erro esperado de identidade ausente, antes de acessar o chaveiro. Ainda falta verificar a solicitação real de desbloqueio, o eco do terminal, a versão mínima declarada do VS Code e o comportamento da CLI real no Windows e no Linux. A extensão é uma prévia para uso local e ainda não foi publicada no Marketplace. Consulte o [registro dos testes por plataforma](https://github.com/getsotto/sotto-vscode/blob/main/spike/RESULTS.md).|
|[GitHub Action](https://github.com/getsotto/sotto-action)|Quem configura o fluxo deve escolher uma versão publicada específica da CLI no formato `vX.Y.Z`. A ação não seleciona nem passa a usar automaticamente a versão mais recente. A CI da ação usa atualmente a CLI v0.15.0. A primeira versão que incluía todas as plataformas de destino foi a v0.4.0.|Linux em x86_64 e ARM64, macOS em x86_64 e ARM64 e Windows em x86_64.|O fluxo de testes da ação verifica os métodos de instalação nas plataformas da matriz de publicação e testa casos de falha no Linux e no Windows. Em 20 de dezembro de 2026, [o PR #60 da Action](https://github.com/getsotto/sotto-action/pull/60) verificou a CLI v0.15.0 tanto pelo `PATH` quanto pela saída `binary-path` retornada nos cinco destinos, incluindo PowerShell nativo no Windows ([execução 50605023785](https://github.com/getsotto/sotto-action/actions/runs/50605023785)). O Setup apenas verifica e instala o binário, portanto a obtenção e a descriptografia acontecem na etapa posterior `sotto run` ou `sotto export`. Esses testes verificam a instalação da versão fixada. Não cobrem todos os recursos da CLI em cada plataforma. Consulte o [fluxo de testes da ação](https://github.com/getsotto/sotto-action/blob/main/.github/workflows/test.yml) e a [documentação das plataformas](https://github.com/getsotto/sotto-action#inputs-and-outputs).|
|[Repositório de exemplos](https://github.com/getsotto/sotto-example)|O passo a passo de uso local do Sotto no Linux fixa a CLI em v0.9.0 para os testes. Essa escolha não define a versão mínima compatível.|Há testes para exemplos em nove linguagens no Linux, no macOS e no Windows.|Os testes dos exemplos rodam nos três sistemas operacionais. O teste local de ponta a ponta da CLI (`status`, `init`, `env`, `set`, `ls`, `run`, `import` e `lock`/`unlock`) roda no Ubuntu com um chaveiro temporário do GNOME. Ele não comprova o comportamento da CLI local nem do chaveiro no macOS ou no Windows. Consulte o [fluxo de testes dos exemplos](https://github.com/getsotto/sotto-example/blob/main/.github/workflows/check-examples.yml).|
|MCP local|Requer uma versão da CLI que inclua `sotto mcp`, disponível na v0.11.1.|MCP local pela entrada e saída padrão. Nenhum host gráfico de agentes específico foi certificado. As plataformas para as quais a CLI é compilada, por si sós, não comprovam que o MCP funcione em cada uma delas.|Um teste manual básico usou um cliente pela entrada e saída padrão, com segredos sintéticos, no macOS 26.5.2 arm64 e na revisão `153d85ab`. O teste verificou o desbloqueio em separado, a expiração da sessão, a injeção de segredos e a exclusão da saída do processo filho do resultado do MCP. Os testes básicos do MCP no Linux e no Windows e os testes com hosts gráficos ainda não foram executados. O [guia de tarefas para agentes](AGENT-WORKFLOWS.pt-BR.md) explica as interações aceitas e os limites de segurança.|

## Como manter esta página atualizada

Atualize esta página a cada lançamento da CLI e sempre que mudar a versão mínima da CLI exigida por uma integração, o conjunto de plataformas declarado ou os resultados dos testes nessas plataformas. Baseie cada afirmação sobre uma plataforma nos testes da própria integração ou em registros de verificações manuais. Se um recurso estiver disponível apenas no código de `main`, indique que ainda não foi publicado até que uma versão lançada da CLI o inclua.

Esta página documenta resultados de compatibilidade e não constitui uma certificação de segurança. O Sotto ainda não chegou à versão 1.0 nem passou por uma auditoria criptográfica independente. Consulte a [política de segurança](SECURITY.md) antes de decidir se ele atende às suas necessidades.
