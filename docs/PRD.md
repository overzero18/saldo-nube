# Especificación de producto — Saldo Nube

## Problema

Registrar finanzas personales suele exigir entregar información sensible a una nube, conectar una cuenta bancaria o aceptar seguimiento. Saldo Nube permite registrar y comprender datos financieros manuales desde un escritorio local, sin transferirlos a terceros.

## Público y propuesta de valor

Personas que quieren controlar gastos, ingresos y planificación financiera sin crear una cuenta ni compartir sus datos. La aplicación mantiene una única base SQLCipher local, protegida mediante una contraseña que no se conserva.

## Objetivos

- Registrar ingresos, gastos, suscripciones, presupuestos y objetivos de ahorro.
- Consultar movimientos, próximos pagos y resúmenes locales por categoría.
- Mantener cuentas, cartera y comparativas como anotaciones manuales y cifradas.
- Importar, conciliar, buscar y exportar datos de forma explícita y local.
- Ofrecer copias cifradas que no sobrescriban las anteriores.
- Funcionar en Ubuntu y Windows 11, con lógica financiera comprobable sin interfaz gráfica.

## Alcance actual

| Área | Resultado esperado |
| --- | --- |
| Movimientos | Alta, edición, división en categorías, categorización en bloque con reglas, borrado confirmado, filtros, búsqueda, conciliación, importación de CSV, QIF y OFX y exportación CSV local. |
| Planificación | Suscripciones, movimientos recurrentes con confirmación de vencidos, presupuestos por categoría con reparto del mes tipo sobres, objetivos y reglas de categorización locales. |
| Datos | SQLCipher, migraciones transaccionales, reapertura y copias cifradas explícitas. |
| Interfaz | Escritorio Slint con temas claro y oscuro, contraste suficiente y ventanas sin contenido sensible antes del desbloqueo. |
| Análisis | Resúmenes reproducibles desde los datos introducidos; no son asesoramiento financiero. |

## Fuera de alcance

- Conexión con bancos, IBAN, credenciales bancarias, pagos o ejecución de operaciones.
- Nube, cuentas de usuario, sincronización, telemetría, anuncios, actualización automática o servicios en segundo plano.
- Cotizaciones automáticas, recomendaciones de inversión o asesoramiento financiero personalizado.
- API pública, servidor, puertos abiertos o integración remota.

## Criterios de calidad

- Los importes se representan en céntimos, sin punto flotante.
- Los datos y las copias se cifran localmente y la clave no se persiste.
- Una migración conserva los datos anteriores o falla de forma atómica.
- Las acciones destructivas requieren confirmación y una exportación no sobrescribe un fichero existente.
- Dominio, aplicación, infraestructura y UI se mantienen desacoplados.
- Cada cambio de comportamiento incluye pruebas y una entrada en el registro de cambios.

## Métricas de aceptación antes de una versión distribuible

- Pruebas del workspace correctas en Ubuntu y Windows 11 reales.
- Verificación del binario final: no abre listeners ni instala servicios.
- Revisión de dependencias, documentación de seguridad y empaquetado completadas.
- Prueba manual de desbloqueo, migración, copia/restauración y legibilidad en ambos temas.

## Documentos relacionados

- [Arquitectura](ARCHITECTURE.md)
- [Persistencia local](PERSISTENCE.md)
- [Seguridad técnica](SECURITY.md)
- [Dirección de diseño](DESIGN.md)
- [Estilo de código](CODE_STYLE.md)
