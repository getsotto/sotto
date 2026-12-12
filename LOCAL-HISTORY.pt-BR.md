# Restaurar uma versão local de um segredo

No painel, você pode consultar as versões anteriores armazenadas neste dispositivo. Para isso, você precisa de um projeto inicializado, uma identidade local e o armazenamento desbloqueado. O histórico local funciona sem conexão de rede e sem fazer login no servidor. Veja [como abrir o painel](README.pt-BR.md#painel-interativo).

Selecione o ambiente correto, escolha um segredo como `DEMO_API_KEY` e pressione `h` para abrir o histórico. O painel mostra apenas as versões armazenadas neste dispositivo. Para consultar as versões que estão no servidor, veja o [guia do histórico do servidor](README.pt-BR.md#restaurar-uma-versão-anterior-de-um-segredo).

## Consultar as versões

Ao abrir o histórico, os valores ficam ocultos. Use as seguintes teclas na caixa de diálogo.

- Use as setas do teclado ou as teclas `j` e `k` para escolher uma versão.
- Pressione `r` ou a barra de espaço para mostrar ou ocultar os valores.
- Pressione `c` para copiar o valor selecionado. Para isso, o valor precisa ser legível como texto UTF-8 e a área de transferência precisa estar funcionando.
- Pressione `Esc` ou `q` para fechar o histórico sem restaurar nenhuma versão.

## Restaurar uma versão

Pressione `Enter` ou `b` para restaurar a versão selecionada imediatamente. As duas teclas alteram o valor do segredo sem pedir confirmação. Se quiser apenas ver o valor, use a opção de exibição.

O Sotto salva o valor escolhido como uma nova versão local e mantém as versões anteriores. Quando a restauração é concluída, a caixa de diálogo se fecha e uma mensagem informa o número da nova versão. Se uma versão estiver ilegível, não será possível restaurá-la. Tentar novamente não garante a recuperação.

A restauração altera apenas a cópia local. Para sincronizar a mudança, saia do painel e envie a alteração ao servidor usando o mesmo ambiente. Trocar de ambiente no painel não altera o ambiente padrão do projeto. Se necessário, indique o ambiente explicitamente ao enviar a alteração. Veja [como selecionar o ambiente](README.pt-BR.md#ambientes) e [como fazer login e enviar as alterações](README.pt-BR.md#início-rápido).
