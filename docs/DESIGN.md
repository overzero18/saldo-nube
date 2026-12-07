# Dirección visual

## Propuesta inicial

Una aplicación de escritorio serena, clara y densa en información útil, sin imitar una web bancaria ni añadir gráficos decorativos.

## Identidad

La identidad final es **Saldo Nube**. Su marca utiliza un icono propio de monedas apiladas y línea de progreso, en grafito, azul y verde; no contiene personajes, mascotas ni elementos de marcas de terceros. El icono se incluye como `assets/saldo-nube-mark.png` y el nombre se renderiza como texto nativo para mantener legibilidad.

```text
┌──────────────┬──────────────────────────────────────────────────────┐
│ Resumen      │ Octubre 2026                         + Movimiento    │
│ Movimientos  │ ┌─────────┐ ┌─────────┐ ┌──────────────────────────┐ │
│ Suscripciones│ │ Ingresos│ │ Gastos  │ │ Disponible este mes      │ │
│ Presupuestos │ └─────────┘ └─────────┘ └──────────────────────────┘ │
│ Cuentas      │                                                      │
│ Cartera      │ Movimientos recientes       Suscripciones próximas   │
│ Ajustes      │ Categorías y progreso de presupuesto                 │
└──────────────┴──────────────────────────────────────────────────────┘
```

- Barra lateral estrecha con texto e iconos; nunca muestra saldo sensible si la ventana no está desbloqueada.
- Cabecera con periodo actual y un único botón principal: `+ Movimiento`.
- Tres tarjetas: ingresos, gastos y disponible. Los porcentajes solo se mostrarán cuando exista comparación real con un periodo anterior.
- Movimientos y suscripciones tienen prioridad sobre gráficos. Los gráficos se añaden cuando haya datos suficientes.
- Paleta propuesta: grafito, superficies gris azulado, texto cálido, verde para ingresos, rojo suave para gastos y ámbar para avisos. El modo claro debe tener el mismo contraste y jerarquía.
- Temas confirmados: oscuro elegante por defecto y claro inspirado en Windows 11. Un selector permite alternar entre ambos sin modificar datos ni cálculos.
- Los botones son componentes propios: el principal usa azul de acción con texto blanco y el secundario usa la superficie del tema, borde visible y texto contrastado. No dependen del estilo de controles del sistema.
- La cabecera separa sus acciones 12 píxeles y reserva anchura adicional al selector de tema para evitar controles visualmente pegados.

## Referencias estudiadas

- [Budget Analytics Dashboard, Dimitri Honcharenko](https://dribbble.com/shots/21470736-Income-Analytics-Tool-Dashboard): buena jerarquía de resumen, movimientos y pagos próximos; se simplificará para evitar sobrecarga.
- [Personal Finance Dashboard](https://personalfinancedasboard.com/): navegación de escritorio clara y métricas separadas.
- [Onyx Workspace Expense Tracker](https://onyxworkspace.app/index.html): buen equilibrio entre tarjetas, categorías y lista de movimientos.

Las referencias son inspiración de estructura visual; no se reutilizarán sus iconos, imágenes, textos ni código.
## Campos de entrada

Los campos son componentes propios y no dependen del tema nativo. En modo claro usan fondo azul grisáceo suave, borde visible y texto oscuro; en modo oscuro, fondo profundo y texto claro. Así se mantiene contraste suficiente para contraseña, categoría, descripción, importe y fecha.

## Rediseño de diciembre de 2026

- **Navegación real:** la barra lateral cambia de página; las acciones de cada página están en su cabecera y los formularios son ventanas modales que se cierran con ✕.
- **Jerarquía:** primero los indicadores, después el desglose por categoría y los próximos pagos, y al final la lista. Los gráficos son barras sencillas: los porcentajes solo comparan partes del total, nunca periodos.
- **Color con significado:** verde para ingresos y presupuestos en regla, rojo para gastos y presupuestos superados, ámbar para el 80 % o más y azul para acciones y selección. El color nunca es la única señal: los importes llevan signo y los presupuestos muestran su porcentaje.
- **Tema:** colores centralizados en `Theme`; claro y oscuro comparten estructura y contraste.
- **Referencias estudiadas:** Actual Budget (reglas, programación e informes), HomeBank y Money Manager Ex (tablas, presupuesto y previsión con operaciones programadas), y las guías de paneles de Simplifi y Monarch (resumen primero, previsión etiquetada, datos incompletos señalados).
