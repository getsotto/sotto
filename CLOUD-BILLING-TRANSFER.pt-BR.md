# Como transferir a cobrança da sua conta pessoal para uma organização

Se hoje você paga pela sua conta pessoal no Sotto Cloud, pode pedir que uma organização assuma o pagamento. Este guia explica como fazer isso na interface web. A cobrança do Sotto Cloud não se aplica a servidores auto-hospedados.

Os dados do exemplo (Example Studio Ltd, Priya Shah e alex@example.com) são fictícios.

## Antes de começar

- Entre no Sotto Cloud e abra a página **Cloud account** em `/cloud` (por exemplo, `https://getsotto.co.uk/cloud`).
- Você precisa fazer parte da organização que vai pagar. Qualquer membro pode iniciar a solicitação.
- Quem responde pela organização precisa ter permissão de proprietário ou administrador. Se você tiver essa permissão, consulte o terceiro passo da próxima seção.
- A seção **Change who pays** só aparece se você for responsável pelo pagamento da conta e o período atual estiver pago ou houver uma tentativa de recuperar o pagamento da renovação. Se a seção não aparecer, isso indica apenas que a opção está indisponível na situação atual da conta.
- A transferência também depende do servidor. Se ele não oferecer esse recurso, a página exibirá “Payer transfers are not available on this server.”

## 1. Envie a solicitação

1. Na página **Cloud account**, localize a seção **Change who pays**. Ela explica que a organização assume a cobrança na próxima renovação. Até o fim do período já pago, o responsável atual continua respondendo pelo pagamento. A transferência não gera crédito pelo tempo restante.
1. Na lista de organizações, selecione **Choose an organisation you belong to** e escolha a organização que vai pagar.
1. Na lista seguinte, escolha o proprietário ou administrador que vai responder à solicitação. Se você também administra a organização, pode selecionar **I also administer this organisation** e responder por conta própria.
1. Selecione **Review payer transfer**. O Sotto exibe uma cotação com a data de renovação, o valor e a frequência da cobrança, por exemplo, “At renewal on (date), the organisation would pay (amount) per (interval). No mid-term credit is due.” Se o preço para fundadores se aplicar à renovação, ele aparecerá na cotação. A solicitação ainda não foi enviada. Para voltar, selecione **Cancel**.
1. Selecione **Send request for acceptance**.

Neste exemplo, Alex (alex@example.com) escolhe a organização Example Studio Ltd e indica Priya Shah, administradora da organização, para responder. Alex confere a cotação e envia a solicitação.

## 2. Responda à solicitação

Quem foi escolhido para responder deve abrir a página **Cloud account** e localizar a seção **Payer transfers**. A solicitação aparece como **Incoming request** para quem vai responder e como **Outgoing request** para quem a enviou.

- Enquanto a solicitação recebida aguarda resposta, o administrador pode selecionar **Accept transfer request** para aceitar ou **Decline request** para recusar.
- Quem enviou a solicitação pode retirá-la selecionando **Withdraw request** enquanto aguarda a resposta.

Esses botões aparecem enquanto a solicitação aguarda resposta e o convite está dentro do prazo. Eles desaparecem quando alguém aceita, recusa ou retira a solicitação, ou quando o convite expira.

## 3. Entenda cada status

|Etapa|Mensagem na página|Significado|
|-----|------------------|-----------|
|Solicitação enviada|“Transfer request sent. The other payer must accept it; no billing change has happened yet.” Em seguida, aparece “Waiting for the other payer to respond.”|O convite aguarda resposta. A cobrança continua como antes.|
|Solicitação aceita, transferência em preparação|“Accepted. The billing change is being prepared; it is not complete yet.” Depois, aparecem “The change is being prepared for the renewal date.” e “Payment is recorded and the payer handover is being verified.”|O administrador aceitou. O Sotto está preparando e verificando a transferência. O responsável pelo pagamento continua o mesmo.|
|Transferência concluída|“Payer change completed after provider verification.”|A organização assumiu o pagamento.|

Ao aceitar a solicitação, o administrador dá início à preparação da transferência. A página explica quando a mudança entra em vigor e quem paga até lá.

- A mudança entra em vigor na renovação.
- O responsável atual continua respondendo pelo pagamento até o fim do período já pago.
- A transferência não gera crédito pelo tempo restante do período.

Outras mensagens que podem aparecer

- “This request ended without changing the payer.” A solicitação foi encerrada e a cobrança continua como antes.
- “This invitation expired without changing the payer.” O prazo para responder ao convite terminou.
- “The previous payer is being restored after a payment issue.” Houve um problema com o pagamento, e a cobrança está voltando para o responsável anterior.

## 4. Acompanhe a transferência e resolva problemas

- Na seção **Payer transfers**, selecione **Refresh transfers** para consultar o status mais recente.
- Cada convite tem um prazo de resposta. O administrador precisa responder antes que ele termine. Se o convite expirar, a página exibirá “This invitation expired at the renewal boundary. Ask the initiator to start a new request.” Quem iniciou a solicitação pode voltar à seção **Change who pays** e enviar outro convite.
- Se aparecer “The billing terms changed. Refresh the page and request a new quote.”, recarregue a página e confira a nova cotação antes de enviar a solicitação.
- Se aparecer “The transfer service is temporarily unavailable. Try again shortly.”, aguarde um pouco e tente novamente.
- Se aparecer “This transfer needs support review. It will not continue automatically.”, entre em contato com o suporte do Sotto antes de fazer outra alteração na cobrança.
- Não há prazo garantido para a conclusão da transferência. Se ela continuar em preparação, atualize o status mais tarde. Se ainda não houver progresso, entre em contato com o suporte do Sotto.
