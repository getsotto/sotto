# Añadir una dirección de correo para los avisos de Cloud

Abre `/cloud` en tu servidor de Sotto, inicia sesión y busca la sección **Lifecycle email**. Puedes hacerlo con la bóveda bloqueada.

Añadir una dirección de correo es opcional. Tu acceso a la bóveda y tus permisos de facturación siguen siendo los mismos. La dirección no sirve para recuperar tus claves de descifrado. Conserva tu kit de emergencia (Emergency Kit).

## Añadir y verificar una dirección

1. Escribe tu dirección en **Email address** y selecciona **Send verification link**.
1. Abre el correo de verificación en tu bandeja de entrada y sigue el enlace.
1. En la página de Cloud, comprueba que aparece el mensaje **Email address verified.** y que tu dirección figura parcialmente oculta junto a **Verified contact**.

El mensaje «If this address can be used, a verification message will arrive shortly» indica que el servidor ha recibido la solicitud. Para verificar la dirección, todavía tienes que seguir el enlace del correo.

Si el enlace no es válido o ha caducado, vuelve a **Lifecycle email**, introduce tu dirección de nuevo y solicita otro enlace. Mientras haya una solicitud pendiente, el botón puede mostrar **Resend verification link**.

## Quitar una dirección de contacto

Selecciona **Remove verified email**. Cuando se haya quitado la dirección, aparecerá el mensaje **Lifecycle email contact removed.** Quitar la dirección no elimina tu cuenta ni cancela tu suscripción.

## Consultar el estado del correo

La página puede mostrar el estado del último aviso por correo. **Queued** significa que el mensaje está en cola, pendiente de envío. **Accepted** indica que el servicio de correo lo ha aceptado. La confirmación de entrega aparece por separado.

La entrega también puede haber fallado, estar en pausa o tener un estado desconocido. Si el estado es desconocido, revisa tu bandeja de entrada. Si la dirección no admite mensajes, es posible que la página te pida verificar otra dirección. No cuentes con que un aviso llegue a una hora concreta.

Si esta opción no está disponible, es posible que la versión del servidor sea demasiado antigua o que el registro de direcciones esté desactivado. Consulta con quien administra tu instancia. La configuración se explica en la [guía de administración](deploy/README.md#cloud-lifecycle-email-contacts). Si no se cargan los ajustes, selecciona **Retry** en la página.
