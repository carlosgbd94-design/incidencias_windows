# Rediseño estilo One UI y mejora de velocidad (v2.0.0)

## Qué se busca y por qué

Una interfaz bonita y actual (estilo One UI: píldoras, tarjetas muy
redondeadas, vidrio) y una app que se sienta más rápida.

**No cambia:** reglas de negocio, textos legales, PDF, base de datos,
respaldos ni el actualizador.

**No se quiere:** neón, degradados de colores, ni que vuelva la lentitud en
computadoras modestas.

## Opciones consideradas

| Opción | A favor | En contra |
|---|---|---|
| **Rehacer el estilo sobre la interfaz actual (elegida, propuesta mía)** | Poco riesgo, las pantallas siguen funcionando igual, sin librerías nuevas | La estructura de cada pantalla se ajusta, no se reinventa |
| Reescribir la interfaz con un framework | Componentes más ordenados | Semanas de trabajo, riesgo de romper cosas y no la hace más rápida |
| Interfaz nativa en Rust, sin WebView2 | Arranque más ligero | El vidrio y el acabado cuestan mucho más; se rehace todo |

Desenfoque: **ligero** (elegido por ti).

## Diseño visual

- **Navegación:** la barra lateral pasa a una barra flotante en píldora, abajo
  y centrada, con icono y nombre de las seis secciones. En ventanas angostas
  solo la sección activa muestra su nombre.
- **Encabezado:** título grande con la información de contexto encima (mes o
  año). Los selectores van a la derecha, en píldora.
- **Tarjetas:** radio de 28 px, mucho aire, una cifra principal grande por
  tarjeta (horas disponibles, días restantes).
- **Controles:** botones, campos, selectores y segmentados en píldora. El
  segmentado activo en gris claro o blanco, no en color.
- **Color:** un solo azul (`#0A84FF`) para acción principal, sección activa y
  progreso. Rojo, verde y naranja solo para estados.
- **Claro y oscuro:** ambos, según Windows, como hoy.
- **Pie de la barra lateral** (institución, versión, buscar actualizaciones):
  se mueve a una píldora pequeña arriba a la derecha que abre un panel
  "Acerca de".

## Vidrio y desenfoque

- **Fondo de la ventana:** efecto Mica de Windows 11. Lo dibuja Windows, no la
  app. En Windows 10, o con la transparencia apagada, fondo liso.
- **Desenfoque de la app:** solo en la barra flotante, menús desplegables y
  diálogos. Nunca en tarjetas ni listas.
- Con la transparencia apagada en Windows, todo es sólido (ya existe).

## Velocidad

Primero se mide, luego se cambia, y se vuelve a medir.

1. **Medición:** arranque (de abrir a pantalla lista, 5 veces) y cambio entre
   secciones.
2. **Caché de WebView2:** hoy se borra en cada arranque para que no quede una
   interfaz vieja. Borrarla solo cuando cambia la versión.
3. **Arranque:** dibujar la primera pantalla sin esperas y revisar
   actualizaciones después.
4. **Cambio de sección:** pintar la estructura de inmediato y no reconstruir
   los selectores que no cambian.
5. **Animaciones:** cortas (150 a 200 ms), solo de posición y opacidad, y
   ninguna si Windows pide menos movimiento.

Criterio: ninguna medición empeora frente a la 1.9.1. No prometo una cifra de
mejora: el arranque normal ya tarda menos de un segundo y casi todo es el
motor WebView2.

## Cómo se comprueba

- Capturas de las seis pantallas, en claro, oscuro, ventana mínima y sin
  transparencia, para que las veas antes de publicar.
- Registrar, editar y borrar pases, vacaciones y festivos con datos de prueba.
- El PDF generado es idéntico al de la 1.9.1.
- Instalador probado en tu equipo, con respaldo previo.

## Queda a mi criterio

Tamaños exactos, iconos, transiciones y la distribución fina de cada pantalla.
No se publica en GitHub hasta que lo apruebes viéndolo instalado.
