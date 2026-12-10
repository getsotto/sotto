# Restaurar una versión local de un secreto

El panel muestra las versiones anteriores guardadas en este dispositivo. Necesitas un proyecto inicializado, una identidad local y el almacén desbloqueado. Puedes consultar el historial sin iniciar sesión en el servidor y sin conexión a la red. Consulta [cómo abrir el panel](README.es.md#panel-interactivo).

Selecciona el entorno correcto, elige un secreto como `DEMO_API_KEY` y pulsa `h` para abrir su historial. Solo se muestran las versiones guardadas en este dispositivo. Para consultar las que están en el servidor, lee la [guía del historial del servidor](README.es.md#restaurar-una-versión-anterior-de-un-secreto).

## Consultar las versiones

Al abrir el historial, los valores están ocultos. En el cuadro de diálogo puedes hacer lo siguiente.

- Usa las flechas del teclado o las teclas `j` y `k` para elegir una versión.
- Pulsa `r` o la barra espaciadora para mostrar u ocultar los valores.
- Pulsa `c` para copiar el valor seleccionado. Para copiarlo, el valor debe ser legible como texto UTF-8 y el portapapeles debe funcionar.
- Pulsa `Esc` o `q` para cerrar el historial sin restaurar nada.

## Restaurar una versión

Pulsa `Enter` o `b` para restaurar de inmediato la versión seleccionada. Ambas teclas cambian el valor del secreto sin pedir confirmación. Si solo quieres ver el valor, usa la opción de mostrarlo.

Sotto guarda el valor elegido como una nueva versión local y conserva las versiones anteriores. Cuando termina la restauración, el cuadro de diálogo se cierra y un mensaje indica el número de la nueva versión. Si una versión no se puede leer, tampoco se puede restaurar. Volver a intentarlo no garantiza que se recupere.

Al restaurar una versión, el cambio se guarda solo en este dispositivo. Para sincronizarlo, sal del panel y envía el cambio al servidor desde el mismo entorno. Cambiar de entorno en el panel no cambia el entorno predeterminado del proyecto, así que indica el entorno de forma explícita si hace falta. Consulta [cómo seleccionar el entorno](README.es.md#entornos) y [cómo iniciar sesión y enviar los cambios](README.es.md#inicio-rápido).
