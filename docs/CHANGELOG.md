# Registro de cambios

Este archivo se actualiza en cada cambio funcional, técnico o de seguridad.

## Sin publicar

### Añadido — 2026-12-07 (comparación, colores y sobres)

- **Cambios frente al mes anterior** en Resumen: gasto por categoría del mes visible frente al anterior, ordenado por la mayor variación; subir el gasto se marca en rojo y bajarlo en verde. Incluye categorías nuevas o que han desaparecido. Se limita a 8 filas.
- **Categorías con color**: cada categoría tiene un color estable derivado de su nombre (paleta de 10 tonos medios, sin distinguir mayúsculas ni espacios). Se aplica a las barras del resumen, a las etiquetas de Movimientos y a la comparación. No se guarda nada: ni esquema ni migraciones.
- **Reparto del mes (estilo sobres)** en Presupuestos: ingresos del mes frente a la suma de límites asignados en presupuestos de ese mes, con aviso si se asigna más de lo ingresado. Es una versión ligera: no mueve dinero entre sobres ni arrastra saldos de un mes a otro.

### Técnico — 2026-12-07 (comparación, colores y sobres)

- `compare_expenses`, `category_color_index` y `envelope_summary` en `application::insights`, con 3 pruebas nuevas (64 en el workspace). Sin dependencias nuevas ni cambios de dominio o persistencia. `clippy`, `cargo fmt` y `cargo audit` sin avisos de vulnerabilidad.
- Las ventanas nuevas se revisaron con capturas de la interfaz real en claro y oscuro (renderizador por software de Slint, arnés fuera del repositorio).

### Añadido — 2026-12-07 (movimientos recurrentes)

- Botón «Recurrentes» en Suscripciones: guarda ingresos o gastos que se repiten (nómina, alquiler, seguro…) con frecuencia mensual o anual. No se registran solos ni hay procesos en segundo plano: al abrir la ventana se muestran los vencidos hasta hoy y solo se crean los movimientos al pulsar «Registrar vencidos». Se pueden eliminar por número; los movimientos ya registrados se conservan.
- La previsión a 6 meses incluye ahora los recurrentes: los ingresos suman y los gastos restan, mezclados por fecha con las suscripciones. Sigue etiquetada como estimación.
- Migración SQLCipher 6: tabla `recurring_movements`. Las bases existentes la reciben al desbloquearse sin modificar sus datos.

### Corregido — 2026-12-07 (previsión)

- La columna de importe de la previsión mostraba `-+1.250,00 €` y `-−9,99 €` porque la interfaz anteponía un «-» fijo al signo que ya calcula el código. Ahora el signo lo pone solo el código (+ ingreso, − gasto). Detectado al revisar capturas de la ventana real.

### Técnico — 2026-12-07 (movimientos recurrentes)

- Nuevo tipo `RecurringMovement` en el dominio, módulo `recurring` en la aplicación (`plan_due`, `apply_due`, `forecast_scheduled`) y cuatro métodos nuevos en `LedgerRepository` (`save_recurring_movement`, `list_recurring_movements`, `delete_recurring_movement`, `apply_recurring_atomically`). Sin dependencias nuevas.
- Un recurrente atrasado se registra como máximo 120 repeticiones por pasada y se avisa si quedan más. Las repeticiones se calculan desde la fecha original, así que el día 31 vuelve a 31 tras febrero dentro de una pasada; entre pasadas la fecha guardada puede quedar en el 28/29 (limitación conocida).
- 61 pruebas en el workspace (antes 55). `clippy` y `cargo fmt` sin avisos.

### Añadido — 2026-12-07 (tercera tanda)

- Botón «Categorizar» en Movimientos: aplica las reglas de categorización activas a los movimientos que están en «sin categoría». Muestra una vista previa (cuántos hay, cuántos tienen regla aplicable y el cambio de cada uno, hasta 40 líneas) y solo guarda al confirmar. Nunca modifica una categoría escrita por la persona usuaria y, si ninguna regla coincide, no cambia nada.
- Nuevo contrato `update_movements_atomically` en `LedgerRepository`: actualiza varios movimientos en una sola transacción SQLCipher y revierte todos si alguno no existe. No cambia el esquema ni las migraciones.

### Técnico — 2026-12-07 (tercera tanda)

- `plan_recategorization` y `apply_recategorization` en `application::insights`, con 3 pruebas nuevas (55 en el workspace): selección solo de «sin categoría» con regla activa, todo-o-nada con un id inexistente y persistencia tras reabrir la base cifrada.
- Se corrigen dos avisos de `clippy` (colapso de `if` y `is_multiple_of`) y uno de patrón de caracteres. `cargo clippy --workspace --all-targets -- -D warnings` queda sin avisos con el paquete extraído en `~/.local/opt/clippy-1.93`.

### Añadido — 2026-12-07 (segunda tanda de mejoras)

- Resumen por mes con selector (◀ ▶ y «Hoy»): ingresos, gastos y balance del mes elegido, con variación frente al mes anterior solo cuando existe una base real (si el mes anterior no tiene importe se indica «sin datos»). El saldo acumulado se mantiene como indicador aparte y las barras por categoría pasan a ser del mes.
- Gráfico de evolución de los últimos 6 meses (ingresos frente a gastos) dibujado con la propia interfaz, sin dependencias.
- Previsión de pagos a 6 meses en Suscripciones: parte del saldo acumulado y descuenta las suscripciones guardadas, con la advertencia visible de que es una estimación sin ingresos futuros. Las fechas al final de mes se ajustan (31 de enero + 1 mes = 28/29 de febrero).
- Dividir un movimiento en 2 o 3 categorías. Las partes deben sumar exactamente el original; primero se guardan las partes de forma atómica y solo después se elimina el original, de modo que un fallo nunca pierde datos. Las partes heredan cuenta, tipo y fecha; la conciliación del original se retira.
- Importación de extractos QIF y OFX/QFX además de CSV, con la misma vista previa, detección de duplicados y sugerencia de categoría por reglas. El importador acepta importes `1.234,56` y `1,234.56`, detecta si las fechas QIF son día/mes o mes/día (y avisa si es ambiguo), lee archivos Latin-1 y rechaza archivos de más de 10 MB o de más de 20.000 movimientos. Lo importado queda en la cuenta «importado» y, si no se puede clasificar, en «sin categoría».
- Cartera y comparación de cuentas pasan de listas de texto a tablas, con totales de la cartera y color según el resultado.

### Técnico — 2026-12-07 (segunda tanda)

- Nuevos módulos `insights` y `statements` en la capa de aplicación, sin dependencias nuevas, con 17 pruebas (52 en el workspace). No cambian el esquema, las migraciones ni el cifrado.

### Cambiado — 2026-12-07 (rediseño de la interfaz)

- Interfaz rehecha tras comparar con Actual Budget, HomeBank, Money Manager Ex y los paneles de Simplifi y Monarch: cada sección del menú es ahora una página real (Resumen, Movimientos, Suscripciones, Presupuestos y ahorro, Cuentas, Cartera) y los formularios pasan a ventanas modales en lugar de apilarse sobre el contenido.
- Resumen: cuatro indicadores (ingresos, gastos, disponible y tasa de ahorro), barras de gasto por categoría con su porcentaje, próximos pagos con el coste mensual estimado y últimos movimientos. Los importes se muestran con separador de millares (`2.450,00 €`); el campo de edición sigue sin separador.
- Movimientos: tabla con columnas, etiquetas de categoría, importes con signo y color, indicador de conciliación y selección por clic; las acciones (editar, conciliar, deshacer, eliminar) se activan al elegir una fila y la eliminación se confirma en la propia barra. Se añade el botón «Limpiar» a los filtros.
- Presupuestos: barras de progreso en verde, ámbar (≥ 80 %) y rojo (> 100 %); objetivos de ahorro con barra y porcentaje.
- Tema único (`Theme`) en Slint para modo claro y oscuro, con estados de ratón en botones y animaciones breves; botones deshabilitados cuando no hay selección.
- Las fechas por defecto de los formularios usan la fecha de hoy en lugar de una fecha fija.
- Sin cambios de dominio, persistencia, esquema, cifrado ni dependencias; no se añade red ni procesos residentes.

### Corregido — 2026-12-07

- El número de un movimiento en una lista filtrada correspondía a la posición dentro del filtro, pero editar, eliminar y conciliar buscaban esa posición en la lista completa, de modo que podían actuar sobre otro movimiento. Ahora el número es siempre la posición en la lista completa, también al filtrar.
- Las etiquetas del resumen indican «acumulado»: los totales siempre han sumado todos los movimientos, no solo los del mes en curso.

### Técnico — 2026-12-07

- `main` delega en `build_window`, que permite dirigir la ventana real con una base temporal en pruebas visuales. Nuevas pruebas de formato de millares, tasa de ahorro y conversión de fecha (32 pruebas del workspace correctas).
- `serde_json` actualizado a 1.0.157 por RUSTSEC-2026-0649 y RUSTSEC-2026-0650.

### Documentación — 2026-10-31

- Añadidas la especificación de producto, las convenciones de código y las instrucciones para agentes. Reutilizan la documentación existente de arquitectura, seguridad, persistencia y diseño, sin introducir herramientas ni dependencias.

### Añadido — 2026-10-29

- Reglas de categorización locales implementadas por capas DDD: `CategoryRule` en dominio, caso de uso de propuesta, repositorio en infraestructura y migración SQLCipher 4. Las reglas se guardan cifradas y no requieren red, servicios ni dependencias de servidor.
- La interfaz permite crear y consultar reglas. Al guardar un movimiento con la categoría vacía, propone la primera regla activa que coincide con la descripción; una categoría escrita manualmente siempre prevalece.
- Las reglas se enumeran y se pueden activar o desactivar desde «Planificar». El estado se actualiza mediante un caso de uso separado y queda cifrado en SQLCipher.
- Nuevas pruebas para coincidencia sin distinguir mayúsculas, regla inactiva, prioridad de la primera coincidencia y persistencia tras reapertura cifrada. La suite suma 24 pruebas correctas.
- Importador CSV local: exige seis columnas documentadas, presenta filas válidas, errores y duplicados antes de pedir confirmación. La escritura del lote se ejecuta en una transacción SQLCipher, por lo que un fallo no deja importaciones parciales.
- Conciliación local por movimiento con migración SQLCipher 5; puede marcarse o deshacerse desde la lista y muestra los totales conciliados y pendientes de la cuenta/mes visible.
- Búsqueda local por texto, cuenta y categoría; beneficiarios derivados de descripciones ya desbloqueadas, sin almacenar ni enviar datos adicionales.
- Exportación CSV explícita a una ruta elegida, que rechaza sobrescribir ficheros existentes.
- Cobertura ampliada: una importación SQLCipher con fallo deliberado revierte todo el lote; los movimientos importados y sus conciliaciones sobreviven una reapertura cifrada. Se comprueban filtros combinados y vacíos, totales de periodo y escape CSV con céntimos exactos.
- El menú lateral deja de ser decorativo: cada sección es interactiva, muestra la sección activa y abre la función local correspondiente. Suscripciones, presupuestos, cuentas y cartera exigen desbloquear la base antes de abrirse.
- La ventana se inicia maximizada para usar el área útil del monitor sin entrar en pantalla completa. El tamaño preferido pasa a 1280×800 y el mínimo a 960×680 para evitar recortes en ventanas restauradas.

### Corregido — 2026-10-18

- Los importes con céntimos de 1 a 9 se mostraban sin cero a la izquierda (`12,5 €` en lugar de `12,05 €`) y, al editar un movimiento, el campo se rellenaba con `12,5`, que se leía como 12,50 y cambiaba el importe al guardar. `money` y `money_input` rellenan ahora los céntimos a dos dígitos y `money_input` conserva el signo de los importes negativos.
- Pruebas nuevas para el formato, el signo y la ida y vuelta de importes de 0,01 a 50,00 €.

### Técnico — 2026-10-18

- Resueltos los dos avisos de `clippy`: condición anidada fusionada y funciones auxiliares movidas antes del módulo de pruebas.

### Añadido — 2026-10-17

- Documentada la lectura responsable del resumen local por categoría: alcance, comprobaciones previas y límites, sin convertirlo en asesoramiento financiero.

- Estructura documental inicial.
- Contrato de ejecución local sin red, puertos ni servicios residentes.
- Arquitectura prevista con lógica Rust separada de la interfaz Slint.
- Protección inicial de Git para impedir versionar bases de datos y secretos locales.
- Workspace Rust con capas `domain`, `application`, `infrastructure` y `desktop`.
- Tipo monetario exacto en céntimos y pruebas unitarias iniciales.
- Cadena de compilación Rust 1.93 y formateador `rustfmt` verificados en Ubuntu.
- Regla de publicación: no se creará ni enlazará un repositorio de GitHub antes de completar al menos el 90 % del proyecto y revisar seguridad y documentación.
- Movimientos, cuentas etiquetadas, suscripciones y fechas locales validados en el dominio, sin banco ni red.
- Puerto de persistencia separado y adaptador temporal en memoria para pruebas sin base de datos.
- Prueba de integración entre caso de uso y repositorio local temporal.
- Inventario y norma de revisión de dependencias antes de incorporarlas.
- Declaradas y descargadas las dependencias de interfaz `slint` y `slint-build` 1.18.1, pendientes de validación de compilación y revisión de su grafo transitivo.
- Dirección visual inicial documentada con una identidad propia inspirada en patrones públicos de paneles de finanzas.
- Base visual propia implementada con dos temas: oscuro elegante y claro de alto contraste.
- Botones de acción propios para mantener contraste y jerarquía coherentes, especialmente en modo claro.
- Corregido un conflicto de nombre interno de Slint en el componente de botones antes de compilar.
- Aumentado el espaciado y la anchura de los botones de cabecera.
- Formulario local para añadir gastos e ingresos manuales, con validación de importe y fecha y resumen actualizado en memoria.
- Contrato de persistencia cifrada, migraciones y copias de seguridad documentado antes de incorporar una biblioteca externa.
- Interfaz Slint compilada y arrancada correctamente en Ubuntu tras instalar las herramientas de desarrollo de Fontconfig.
- Verificación durante la ejecución: no apareció ningún puerto en escucha asociado a la aplicación.
- Seleccionado SQLCipher integrado mediante `rusqlite` para la futura persistencia cifrada, local y multiplataforma; no se incorpora ningún servidor de base de datos.
- Implementado `SqlCipherLedger`: crea o abre una base SQLCipher local, aplica la migración transaccional inicial y persiste movimientos y suscripciones mediante el contrato de aplicación.
- Añadidas pruebas de persistencia cifrada: reapertura correcta y rechazo de una clave distinta. Total actual: ocho pruebas automatizadas superadas.
- Añadido desbloqueo local en la interfaz y conexión del formulario de movimientos a `SqlCipherLedger`; los datos sobreviven al reinicio sin conservar la clave.
- Definida la ubicación privada de la base en Windows y Linux; no se crea ninguna carpeta de datos hasta validar la contraseña inicial.
- Aplicado temporalmente el nombre local «Finanzas con Snoopy». Antes de cualquier publicación deberá sustituirse por una marca propia o verificarse autorización de uso.
- Corregida la visibilidad de todos los campos en modo claro mediante componentes de entrada propios con contraste explícito.
- El panel ya muestra fecha, tipo, categoría, descripción e importe de todos los movimientos guardados al desbloquear la base.
- Añadida eliminación confirmada del último movimiento. El contrato de aplicación y los adaptadores en memoria y SQLCipher eliminan exclusivamente el identificador solicitado; prueba automatizada incluida. Total actual: nueve pruebas superadas.
- Añadidas copias de seguridad SQLCipher explícitas y coherentes mediante la API de backup de SQLite. Requieren introducir la contraseña, no sobrescriben ficheros y se comprueban abriendo una copia en las pruebas. Total actual: diez pruebas superadas.
- Añadido formulario local para suscripciones mensuales y anuales con próximo cobro, y listado de próximos pagos. La persistencia cifrada de suscripciones cuenta con prueba automática. Total actual: once pruebas superadas.
- Añadidas reglas puras para presupuestos por categoría y mes, y objetivos de ahorro. Incluyen pruebas para el filtrado mensual y el cálculo de objetivo completado. Total actual: trece pruebas superadas.
- Añadida migración SQLCipher 2 y adaptadores de repositorio para presupuestos y objetivos de ahorro. Las tablas se crean de forma transaccional y no alteran datos ya existentes.
- Añadida pantalla local «Presupuestos y ahorro»: registra presupuestos de categoría para octubre de 2026 y objetivos de ahorro, y muestra su progreso cifrado.
- El formulario de movimientos acepta una cuenta manual. La etiqueta se almacena localmente y se reutiliza; no se solicitan IBAN ni credenciales.
- Documentado el empaquetado local para Ubuntu y Windows 11, con comprobación de listeners y sin instaladores, servicios o publicación remota.
- Añadido resumen local de gastos por categoría, calculado solo desde los movimientos cifrados del dispositivo.
- Añadido contrato de actualización dirigida de movimientos y adaptadores SQLCipher/en memoria; la interfaz de selección se completará antes de exponerlo.
- El periodo de los presupuestos ya se elige con mes y año, en vez de quedar fijado a una fecha concreta.
- Añadida preparación para editar el último movimiento guardado desde la interfaz; la actualización mantiene el mismo identificador cifrado.
- Ajustados los espacios en los paneles «Movimientos guardados» y «Próximos pagos» para que los botones no queden pegados.
- Añadido el texto completo de licencia GPL-3.0-or-later al árbol local.
- Validada la compilación de distribución en Ubuntu: `cargo build --release -p finanzas-desktop` creó un binario local de aproximadamente 32 MiB y `cargo test --workspace` supera ahora catorce pruebas.
- La lista de movimientos ahora numera los registros y permite editar o eliminar el que se indique; el borrado conserva una confirmación que muestra el número seleccionado.
- Reconstruida y abierta la distribución actual de Ubuntu para la comprobación visual; su proceso no apareció asociado a ningún listener en `ss -lntup`.
- Añadida una prueba de interfaz para la selección uno-basada de un movimiento y el rechazo de números inválidos.
- Añadida una política local de divulgación responsable que prohíbe incluir claves, bases o datos personales en informes de seguridad.
- Añadidas cartera manual y comparación transparente de cuentas: sus datos se cifran en SQLCipher mediante migración 3, no realizan cotizaciones ni conexiones bancarias, y la comparación exige fuente HTTPS oficial y fecha de consulta.
- La suite suma dieciocho pruebas: incluye la reapertura SQLCipher de cartera y comparativas, y verifica que la migración 3 conserva movimientos existentes.
- Auditoría local final: no hay remoto Git configurado, el binario Linux release fue ejecutado sin listener asociado y el objetivo Windows no está instalado en este entorno, por lo que su validación sigue siendo una tarea de plataforma separada.
- Añadido `scripts/windows-verify.ps1` para que la validación pendiente de Windows 11 ejecute las mismas pruebas, genere la release y compruebe listeners del PID de la aplicación sin instalar servicios.
- La identidad pública pasa a ser «Saldo Nube», con icono original de monedas y progreso. La ruta de datos mantiene compatibilidad de lectura con el prototipo local anterior.
- Publicado el repositorio inicial de código revisado en GitHub, sin datos locales, copias cifradas, credenciales ni binarios.
- README público rediseñado: incorpora marca visual, explicación de privacidad, tabla de funciones, inicio rápido, estado verificable y límites explícitos del producto.
