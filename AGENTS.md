# Instrucciones para agentes — Saldo Nube

## Contexto y fuentes de verdad

Lee primero `README.md` y después, según el cambio, la documentación aplicable:

- `docs/PRD.md`: propósito, alcance y límites del producto.
- `docs/ARCHITECTURE.md`: capas y contratos.
- `docs/PERSISTENCE.md`: datos, SQLCipher, migraciones y copias.
- `docs/SECURITY.md` y `SECURITY.md`: controles técnicos y divulgación responsable.
- `docs/DESIGN.md`: dirección visual y accesibilidad de la interfaz.
- `docs/CODE_STYLE.md`: convenciones de código y pruebas.

No hay API ni servicio remoto: no crear ni documentar endpoints ficticios.

## Restricciones no negociables

- La aplicación es local: no incorporar red, puertos, telemetría, cuentas, sincronización, anuncios ni procesos residentes.
- No solicitar, guardar, registrar ni versionar credenciales, contraseñas, bases SQLCipher, copias, movimientos reales o datos personales.
- Mantener la contraseña solo el tiempo imprescindible en memoria; no mostrarla en interfaz, errores o registros.
- No conectar con bancos ni emitir recomendaciones financieras personalizadas.
- La lógica de dominio no puede depender de Slint, SQLCipher ni de la interfaz.
- No añadir dependencias, modificar el esquema, las migraciones, el cifrado o el empaquetado sin actualizar antes su documentación y sus pruebas.

## Forma de trabajar

- Conserva los cambios locales que no pertenezcan a la tarea; nunca los reviertas ni los reformatees de forma masiva.
- Mantén cambios pequeños y por capa: `domain` → `application` → `infrastructure` → `desktop`.
- Antes de integrar una función que toque datos, define el contrato, valida entradas y comprueba la compatibilidad con bases existentes.
- Actualiza `docs/CHANGELOG.md` con todo cambio funcional, técnico o de seguridad y actualiza los documentos afectados.
- No cambies el contenido de `LICENSE` ni publiques, etiquetes o subas código sin una petición explícita.

## Verificación mínima

Desde la raíz del workspace, ejecuta lo que corresponda al cambio:

```bash
cargo fmt --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Si una herramienta no está disponible, indícalo claramente; no la sustituyas por una comprobación no equivalente. Los cambios en persistencia requieren además pruebas de reapertura, clave incorrecta y migración, cuando apliquen.
