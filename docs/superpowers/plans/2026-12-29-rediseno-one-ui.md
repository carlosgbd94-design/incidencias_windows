# Rediseño One UI y velocidad: plan de implementación

**Spec:** `docs/superpowers/specs/2026-12-29-rediseno-one-ui-design.md`. Ejecución en esta sesión.

**Restricciones:** JS sin librerías; no tocar reglas, PDF, base de datos ni actualizador;
un solo acento `#0A84FF`; tarjetas 28 px; desenfoque solo en barra, menús y diálogos;
tras editar `web/`, correr `python scripts/bundle_web.py`.

1. **Línea base.** Guardar el exe 1.9.1; medir arranque (5 veces) y cambio de sección.
2. **Diseño.** `web/css/tokens.css` (radios, superficies), `web/css/glass.css` (barra flotante,
   encabezado, tarjetas, píldoras), `web/index.html` (barra abajo; panel "Acerca de" con
   versión, institución y buscar actualizaciones, conservando los mismos `id`).
   Comprobar con capturas en claro, oscuro, ventana mínima y sin transparencia.
3. **Mica y velocidad.** `src-tauri/src/ventana.rs`: ventana transparente con efecto Mica en
   Windows 11 (liso en Windows 10 o sin transparencia); borrar la caché de WebView2 solo si
   cambió la versión. Cambio de sección sin parpadeo.
4. **Pruebas.** Alta, edición y borrado con datos de prueba; PDF idéntico al de 1.9.1; medir de nuevo.
5. **Versión 2.0.0**, instalar en el equipo con respaldo previo. Sin publicar hasta el visto bueno.
