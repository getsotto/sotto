# Adicionar um endereço de e-mail para receber avisos do Cloud

Abra `/cloud` no seu servidor Sotto, faça login e procure a seção **Lifecycle email**. Você pode manter o cofre bloqueado.

Adicionar um endereço de e-mail é opcional. Seu acesso ao cofre e suas permissões de cobrança continuam os mesmos. O endereço não permite recuperar suas chaves de descriptografia. Guarde seu kit de emergência (Emergency Kit).

## Adicionar e verificar um endereço

1. Digite seu endereço no campo **Email address** e selecione **Send verification link**.
1. Na sua caixa de entrada, abra o e-mail de verificação e siga o link.
1. Na página do Cloud, procure a mensagem **Email address verified.** e confira se seu endereço aparece parcialmente oculto ao lado de **Verified contact**.

A mensagem “If this address can be used, a verification message will arrive shortly” indica que o servidor recebeu a solicitação. Para concluir a verificação do endereço, você ainda precisa seguir o link enviado por e-mail.

Se o link for inválido ou tiver expirado, volte à seção **Lifecycle email**, digite seu endereço novamente e solicite outro link. Enquanto houver uma solicitação pendente, o botão pode exibir **Resend verification link**.

## Remover um endereço de contato

Selecione **Remove verified email**. Quando a remoção for concluída, a página exibirá **Lifecycle email contact removed.** Remover o endereço não exclui sua conta nem cancela sua assinatura.

## Consultar o status do envio

A página pode mostrar o status do último aviso enviado por e-mail. **Queued** significa que a mensagem está na fila de envio. **Accepted** indica que o serviço de e-mail aceitou a mensagem para envio. A confirmação de entrega aparece separadamente.

A entrega também pode ter falhado, estar pausada ou ter status desconhecido. Se o status for desconhecido, confira sua caixa de entrada. Se o endereço não puder receber mensagens, a página poderá solicitar que você verifique outro endereço. Não conte com a chegada de um aviso em um horário específico.

Se a opção de cadastrar um endereço estiver indisponível, a versão do servidor pode ser antiga ou o cadastro de e-mails pode estar desativado. Fale com quem administra sua instância. O [guia de administração](deploy/README.md#cloud-lifecycle-email-contacts) explica como configurar esse recurso. Se as configurações não carregarem, selecione **Retry** na página.
