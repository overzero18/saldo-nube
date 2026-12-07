# Estilo de código y pruebas

## Rust

- Rust 2024 y la versión mínima declarada en el `Cargo.toml` del workspace.
- Formatea con `cargo fmt`; no reformatees archivos ajenos a la tarea.
- Usa nombres en inglés para tipos, funciones, módulos y contratos. El texto de la interfaz puede estar en español.
- Representa cualquier importe mediante `Money` en céntimos. No introduzcas `f32` ni `f64` para cálculos financieros.
- Valida datos de entrada en el dominio o en el caso de uso y devuelve errores explícitos. Comprueba desbordamientos con operaciones verificadas cuando corresponda.
- Evita `unwrap()` y `expect()` en rutas que puedan recibir datos de usuario, archivos o base de datos. Un uso solo es aceptable si una invariante local está demostrada y se justifica.

## Capas

- `domain`: reglas puras, tipos de valor y validación; sin UI, SQL, sistema de archivos o red.
- `application`: casos de uso y puertos; coordina el dominio sin conocer Slint ni SQLCipher.
- `infrastructure`: adaptadores de SQLCipher, rutas de datos, migraciones y copias; no contiene reglas de negocio.
- `desktop`: presenta datos y recoge acciones; no calcula reglas financieras ni ejecuta SQL.

## Pruebas

- Añade o ajusta una prueba por cada cambio de comportamiento observable.
- Usa datos ficticios y temporales; nunca datos financieros reales, claves o archivos de la persona usuaria.
- Los cambios de persistencia deben probar reapertura, error con clave distinta y migración desde el esquema anterior pertinente.
- Ejecuta `cargo fmt --check`, `cargo test --workspace` y `cargo clippy --workspace --all-targets -- -D warnings` cuando estén disponibles.

## Documentación

- Añade al `docs/CHANGELOG.md` una entrada breve y verificable.
- Actualiza arquitectura, persistencia, seguridad o diseño solo cuando el cambio altere realmente ese contrato.
- Mantén una sola fuente de verdad: `PERSISTENCE.md` describe los datos y migraciones; `DESIGN.md`, el sistema visual; no los dupliques en documentos nuevos.
