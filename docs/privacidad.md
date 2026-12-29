# Política de privacidad: Control de Pases e Incidencias

Última actualización: 29 de diciembre de 2026.

Esta aplicación es una herramienta personal para registrar pases de salida,
vacaciones e incidencias, y generar sus formatos en PDF. No es un servicio en
línea y no tiene cuentas de usuario.

## Datos que capturas

Tu nombre, número de empleado, centro de trabajo, horario y los registros que
capturas se guardan **únicamente en tu computadora**. La aplicación no los envía
a ningún servidor. Los PDF y respaldos se guardan donde tú elijas.

## Datos que la aplicación envía

**Reportes de error.** Cuando ocurre un fallo, la aplicación envía un reporte a
[Sentry](https://sentry.io/privacy/), un servicio de registro de errores, con:

- el mensaje del error y la bitácora técnica de arranque;
- la versión de la aplicación y de Windows;
- un número al azar que distingue una instalación de otra.

El reporte no incluye tu nombre, número de empleado, nombre del equipo ni tus
registros. La carpeta de tu usuario de Windows se sustituye por
`%USERPROFILE%` antes de enviarlo. Como en cualquier conexión a internet, el
servicio puede ver la dirección IP desde la que llega el reporte y deducir de
ella la ciudad aproximada.

**Actualizaciones.** La versión instalada fuera de Microsoft Store consulta
GitHub para saber si hay una versión nueva. La versión de Microsoft Store no lo
hace: la actualiza la propia tienda.

La aplicación no tiene publicidad, no vende datos y no rastrea tu actividad.

## Borrar tus datos

Tus datos están en la carpeta `%LOCALAPPDATA%\ControlPasesSESEQ`. Puedes
borrarla para eliminarlos. Haz antes un respaldo desde la pestaña Respaldo si
quieres conservarlos.

## Contacto

Dudas o solicitudes:
<https://github.com/carlosgbd94-design/incidencias_windows/issues>
