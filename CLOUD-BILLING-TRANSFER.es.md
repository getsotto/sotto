# Trasladar la facturación personal a una organización

Si ahora pagas tu cuenta personal de Sotto Cloud, puedes solicitar que una organización se haga cargo del pago. Esta guía describe los pasos en el cliente web de Sotto Cloud. Los servidores autoalojados quedan fuera de su alcance porque en ellos no se aplica la facturación del servicio alojado.

Los datos del ejemplo (Example Studio Ltd, Priya Shah y alex@example.com) son ficticios.

## Antes de empezar

- Inicia sesión en Sotto Cloud y abre la página **Cloud account** en `/cloud` (por ejemplo, `https://getsotto.co.uk/cloud`).
- Debes pertenecer a la organización que se hará cargo del pago. Cualquier miembro puede iniciar la solicitud.
- Alguien con permisos de propietario o administrador debe responder en nombre de la organización. Si tienes esos permisos, consulta el tercer paso de la solicitud.
- La sección **Change who pays** solo aparece si pagas personalmente y tu cuenta está al corriente de pago o en proceso de recuperación de la renovación. Si no ves la sección, tu cuenta funciona con normalidad. La opción depende del estado de la cuenta.
- El servidor también debe admitir el cambio de pagador. Si no lo admite, la página muestra «Payer transfers are not available on this server.»

## 1. Iniciar la solicitud

1. En **Cloud account**, busca **Change who pays**. Esta sección explica que la organización asumirá la facturación en la próxima renovación. Quien paga ahora seguirá siendo responsable hasta el final del periodo pagado y no se abonará ningún crédito por la parte restante del periodo.
1. En la lista de organizaciones, selecciona **Choose an organisation you belong to** y elige la que se hará cargo del pago.
1. En la siguiente lista, elige a la persona con permisos de propietario o administrador que responderá a la solicitud. Si también administras la organización, puedes seleccionar **I also administer this organisation** y responder tú mismo.
1. Selecciona **Review payer transfer**. Sotto muestra un presupuesto con un texto como «At renewal on (date), the organisation would pay (amount) per (interval). No mid-term credit is due.» Verás la fecha de renovación, el importe y la frecuencia de cobro. Si en esa renovación se aplica la tarifa de fundador, el presupuesto lo indica. Todavía no has enviado la solicitud. Para volver, selecciona **Cancel**.
1. Selecciona **Send request for acceptance**.

Por ejemplo, Alex (alex@example.com) elige Example Studio Ltd como organización y a Priya Shah, que la administra, para responder. Alex revisa el presupuesto y envía la solicitud.

## 2. Responder en nombre de la organización

La persona elegida abre **Cloud account** y busca la sección **Payer transfers**. La solicitud aparece como **Incoming request** para quien debe responder y como **Outgoing request** para quien la inició.

- Si la solicitud recibida sigue pendiente, la persona que administra la organización puede aceptarla con **Accept transfer request** o rechazarla con **Decline request**.
- Mientras la solicitud enviada siga pendiente, quien la inició puede retirarla con **Withdraw request**.

Estos botones solo aparecen mientras la solicitud espera una respuesta y la invitación sigue vigente. Desaparecen cuando se acepta, se rechaza o se retira la solicitud, o cuando caduca la invitación.

## 3. Interpretar los estados

|Etapa|Mensaje que aparece|Significado|
|-----|-------------------|-----------|
|Solicitud enviada|«Transfer request sent. The other payer must accept it; no billing change has happened yet.» Más adelante aparece «Waiting for the other payer to respond.»|La invitación está pendiente de respuesta. La facturación sigue igual.|
|Solicitud aceptada, cambio en preparación|«Accepted. The billing change is being prepared; it is not complete yet.» Después aparecen «The change is being prepared for the renewal date.» y «Payment is recorded and the payer handover is being verified.»|La persona que administra la organización ha aceptado la solicitud. Sotto está preparando y verificando el cambio. Todavía paga la misma persona.|
|Cambio completado|«Payer change completed after provider verification.»|La organización ya se encarga del pago.|

Al aceptar la solicitud comienza la preparación del cambio. La página recuerda cuándo surte efecto y quién paga hasta entonces.

- El cambio entra en vigor en la renovación.
- El pagador actual sigue siendo responsable hasta el final del periodo pagado.
- Este traslado no genera ningún crédito por la parte restante del periodo.

También pueden aparecer los siguientes mensajes.

- «This request ended without changing the payer.» La solicitud terminó sin que se modificara la facturación.
- «This invitation expired without changing the payer.» Nadie respondió a la invitación dentro del plazo.
- «The previous payer is being restored after a payment issue.» Hubo un problema con el pago y se está restableciendo al pagador anterior.

## 4. Consultar el progreso y resolver problemas

- Selecciona **Refresh transfers** en la sección **Payer transfers** para ver el estado más reciente.
- Cada invitación tiene un plazo de respuesta. La persona que administra la organización debe responder antes de que venza. Si vence, la página muestra «This invitation expired at the renewal boundary. Ask the initiator to start a new request.» Para enviar otra invitación, inicia una nueva solicitud desde **Change who pays**.
- Si aparece «The billing terms changed. Refresh the page and request a new quote.», vuelve a cargar la página y revisa el nuevo presupuesto antes de enviar la solicitud.
- Si aparece «The transfer service is temporarily unavailable. Try again shortly.», espera un poco y vuelve a intentarlo.
- Si aparece «This transfer needs support review. It will not continue automatically.», ponte en contacto con el equipo de soporte de Sotto antes de hacer otro cambio en la facturación.
- No hay un plazo garantizado para completar el cambio. Si sigue en preparación, actualiza el estado más adelante. Si no avanza, ponte en contacto con el equipo de soporte de Sotto.
