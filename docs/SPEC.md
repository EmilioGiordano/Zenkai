# Spec inicial: planilla liviana en GPUI

## Contexto y principios

Construir una planilla de escritorio nativa, liviana y open source que abra y edite archivos .xlsx, lo más parecida a Excel posible. Nombre del proyecto: Zenkai. El motor de cálculo no se escribe desde cero: se usa una librería existente en Rust (IronCalc o logisheets-rs, a decidir en la Fase 0). La interfaz se construye con GPUI.

Esta spec está escrita para un agente que va a implementar el proyecto de forma autónoma. Ante una decisión no cubierta acá, el agente elige la opción que más se parezca al comportamiento de Excel y la registra en `DECISIONS.md`.

Prioridades, en este orden. Cuando dos entren en conflicto, gana la de arriba:

1. **Fiabilidad:** nunca perder ni corromper datos del usuario. Un archivo que se abre y se guarda sin cambios debe quedar equivalente al original en todo lo que la app soporta, y advertir antes de perder lo que no soporta.
2. **Motor correcto:** los resultados de las fórmulas coinciden con los de Excel.
3. **Visualización fluida con GPUI:** la grilla se mueve a 60 fps incluso con archivos grandes.
4. **Accesibilidad:** todo se puede hacer con teclado, con los mismos atajos que Excel.
5. **Funcionalidad:** se agrega recién cuando lo anterior está sólido.

Principio de diseño: **no reinventar nada.** Atajos, nombres de menú, comportamiento de selección, mensajes de error de fórmulas (`#DIV/0!`, `#N/A`, etc.) y layout general copian a Excel. Un usuario de Excel tiene que poder usar la app sin aprender nada nuevo.

## Alcance de la v0.1

La v0.1 es una planilla que abre, muestra, edita, recalcula y guarda xlsx de uso cotidiano con total confianza. Plataforma principal: Windows 10/11; macOS y Linux deben compilar en CI desde el día uno.

Dentro de la v0.1:

- Abrir y guardar .xlsx; abrir y guardar .csv y .tsv en el mismo archivo, con una vista previa al abrir.
- Varias hojas con pestañas (crear, renombrar, reordenar, borrar).
- Edición de celdas y barra de fórmulas.
- Recálculo automático con el conjunto mínimo de funciones (ver sección de funcionalidad).
- Mostrar fielmente el formato que trae el archivo: formatos numéricos, fuente, negrita, cursiva, colores, bordes, alineación, anchos de columna, altos de fila, celdas combinadas y paneles inmovilizados.
- Editar formato básico: negrita, cursiva, alineación, formato numérico (general, número, moneda, porcentaje, fecha).
- Selección, copiar, cortar y pegar compatible con Excel; deshacer y rehacer; buscar; zoom.

Fuera de la v0.1 (no implementar, aunque el motor lo permita):

- Gráficos, tablas dinámicas, macros y VBA, imágenes y formas.
- Edición de formato condicional, validación de datos y comentarios (si el archivo los trae, se preservan o se advierte, ver Fiabilidad).
- Colaboración, versión web, impresión, temas personalizados.
- Escritura de .xls y .ods (la capa de formatos debe permitir sumarlos sin tocar el resto).

## Compatibilidad de formatos

La meta a largo plazo es abrir y guardar fielmente cualquier xlsx, csv o formato de planilla compatible. La fidelidad total es progresiva, pero desde la Fase 1 la arquitectura y las pruebas se construyen para ella, y en la v0.1 ningún archivo válido puede colgar la app ni perder datos en silencio.

Requisitos desde la Fase 1:

- **Capa de formatos separada del motor:** cada formato es un adaptador de lectura y escritura detrás de una interfaz común. En la v0.1: xlsx (a través del motor), csv y tsv (propios). Sumar xlsm, xls u ods después no debe tocar la grilla ni el motor.
- **Lectura tolerante:** aceptar las desviaciones menores del estándar que Excel acepta (archivos generados por librerías, OOXML transitional y strict, strings compartidos o en línea, sistema de fechas 1904).
- **Plan B de solo lectura:** si el motor no puede abrir un archivo, intentar abrir sus valores con `calamine` (lee xlsx, xls y ods) en modo solo lectura, con un aviso claro, en vez de fallar.
- **CSV como Excel:** detectar separador (coma, punto y coma, tabulación, barra), codificación (UTF-8 con y sin BOM, UTF-16, Windows-1252), campos entre comillas con saltos de línea, y decimales y fechas según configuración regional, con una vista previa al abrir. Un csv o tsv se abre como el archivo mismo: al guardar se escribe de vuelta con el mismo separador, codificación, BOM y saltos de línea, y antes del primer guardado que perdería algo que el csv no puede guardar (más de una hoja, fórmulas, formato o notas) se pregunta una vez por cada clase de pérdida, como el aviso de formato de Excel. Un csv con más de una hoja sigue sin guardar después de guardarlo: las otras hojas no están en ningún archivo, así que al cerrarlo se pregunta otra vez. Exportar a otro csv escribe UTF-8 con BOM por defecto para que Excel lo abra bien.

Corpus de compatibilidad:

- `fixtures/compat/` reúne archivos de distintos orígenes: Excel en Windows y Mac, Google Sheets, LibreOffice, Numbers, y archivos generados por librerías (openpyxl, XlsxWriter, PhpSpreadsheet, Apache POI), incluyendo casos con Unicode, hojas muy anchas o largas y archivos con contenido no soportado.
- Una prueba recorre el corpus y genera `docs/COMPATIBILITY.md`: por archivo, si abre, si los valores coinciden con los cacheados por Excel, si sobrevive la ida y vuelta y qué se perdería al guardar. Cada bug de compatibilidad reportado suma su archivo al corpus.

## Fase 0: evaluación de motores

Antes de escribir una línea de interfaz, el agente construye un benchmark en Rust que compara [IronCalc](https://github.com/ironcalc/IronCalc) y [logisheets-rs](https://users.rust-lang.org/t/announcing-logisheets-rs-a-rust-spreadsheet-engine-with-xlsx-support/141121) y entrega un informe con una recomendación. Sin este informe no se avanza a la Fase 1.

**Archivos de prueba.** Un generador produce xlsx sintéticos reproducibles (semilla fija), más una carpeta `fixtures/real/` donde el usuario puede dejar archivos propios:

1. Solo valores: 100.000 filas × 20 columnas (números, textos y fechas mezclados).
2. Fórmulas simples: 50.000 filas con SUM, IF y aritmética por fila.
3. Fórmulas pesadas: 20.000 filas con VLOOKUP, XLOOKUP, SUMIFS y COUNTIFS contra una tabla de 10.000 filas en otra hoja.
4. Cadena de dependencias: 10.000 celdas donde cada una depende de la anterior.
5. Formato: 10.000 filas con estilos variados, celdas combinadas y anchos de columna.

**Métricas por motor y archivo** (en release, Windows como plataforma de referencia, 5 corridas, mediana):

| Métrica | Cómo se mide |
| --- | --- |
| Memoria pico al abrir (MB) | Pico de memoria del proceso durante la carga |
| Memoria en reposo (MB) | Memoria del proceso 5 s después de cargar |
| Tiempo de apertura (ms) | Desde la llamada de carga hasta el modelo listo |
| Recálculo completo (ms) | Reevaluar todo el libro |
| Recálculo tras editar una celda (ms) | Cambiar una celda raíz y obtener los dependientes |
| Tiempo de guardado (ms) | Escribir el xlsx a disco |
| Fidelidad de ida y vuelta | Abrir, guardar y reabrir: comparar valores, fórmulas y estilos celda por celda |
| Corrección contra Excel | Comparar valores recalculados contra los valores cacheados que Excel guarda en el archivo |
| Cobertura de funciones | Cuáles del conjunto mínimo están soportadas |

Como referencia, el informe incluye la memoria de Excel (o LibreOffice si Excel no está disponible) abriendo los mismos archivos, medida a mano por el usuario si hace falta.

**Entregable:** `docs/BENCHMARK.md` con las tablas de resultados, el código del benchmark en `bench/` reproducible con un solo comando, y una recomendación justificada. Criterios de decisión, en orden: corrección contra Excel, fidelidad de ida y vuelta, memoria, cobertura de funciones, velocidad, calidad y estabilidad de la API, actividad del proyecto y licencia compatible con Apache-2.0 o MIT.

Si ningún motor alcanza un nivel aceptable de corrección o fidelidad, el agente se detiene y lo reporta en vez de forzar una elección.

## Arquitectura y stack

Rust en todo el proyecto, con el motor aislado detrás de una interfaz propia para poder cambiarlo sin tocar la UI. Licencia del proyecto: AGPL-3.0-only desde 0.1.2 (0.1.0 y 0.1.1 salieron bajo Apache-2.0); las dependencias deben ser compatibles con ella.

| Pieza | Elección | Notas |
| --- | --- | --- |
| UI | GPUI + gpui-component | gpui-component para barra de fórmulas, pestañas, menús y diálogos |
| Grilla | Elemento propio de GPUI | No usar la tabla de gpui-component como grilla principal |
| Motor | IronCalc o logisheets-rs | Según Fase 0 |
| Diálogos de archivo | crate `rfd` | Diálogos nativos |
| CSV | crate `csv` | Detección de separador y codificación |

Estructura del workspace de Cargo:

- `crates/engine`: el trait `Engine` (cargar, guardar, leer rango, escribir celda, deshacer, rehacer, hojas) y su implementación sobre el motor elegido. Es el único crate que conoce al motor.
- `crates/grid`: el elemento de grilla de GPUI. Dibuja solo las celdas visibles, maneja selección, scroll, encabezados, paneles inmovilizados y celdas combinadas.
- `crates/app`: ventana, barra de fórmulas, pestañas de hojas, menús, acciones y atajos.
- `bench/`: el benchmark de la Fase 0, mantenido para medir regresiones.

Reglas de arquitectura:

- El hilo de UI nunca bloquea: carga, guardado y recálculos que superen un frame corren en segundo plano, con indicador de progreso.
- La grilla lee de una caché del rango visible (valores formateados y estilos), no del motor en cada frame. El motor notifica qué celdas cambiaron y la caché se invalida solo para esas.
- Si el modelo del motor no puede moverse entre hilos, se encapsula en un hilo dedicado que recibe comandos por canal. Documentar la decisión en `DECISIONS.md`.
- El trabajo por frame es proporcional a lo visible, nunca al tamaño del archivo.

## Funcionalidad y funciones mínimas

La interfaz replica la de Excel: barra de fórmulas arriba con el cuadro de nombre a la izquierda (muestra la celda activa, por ejemplo `B7`, y permite escribir una dirección para saltar), grilla con encabezados de columna (A, B, C…) y fila (1, 2, 3…), pestañas de hojas abajo y barra de estado con suma, promedio y recuento de la selección.

Comportamiento de edición que debe ser idéntico a Excel:

- Escribir sobre una celda reemplaza su contenido; F2 o doble clic edita el contenido existente.
- Enter confirma y baja; Tab confirma y va a la derecha; Esc cancela.
- Al escribir una fórmula, hacer clic o moverse con flechas inserta referencias, y las referencias se colorean en la fórmula y en la grilla.
- Copiar y pegar usa texto separado por tabulaciones en el portapapeles, para intercambiar datos con Excel y Google Sheets en ambos sentidos. Pegar fórmulas ajusta las referencias relativas.
- Los errores se muestran con los códigos de Excel: `#DIV/0!`, `#N/A`, `#VALUE!`, `#REF!`, `#NAME?`, `#NUM!`.

Conjunto mínimo de funciones para la v0.1, elegido por ser el que cubre la gran mayoría de las planillas cotidianas:

| Categoría | Funciones |
| --- | --- |
| Matemáticas | SUM, SUMIF, SUMIFS, PRODUCT, ROUND, ROUNDUP, ROUNDDOWN, ABS, MOD, INT |
| Estadísticas | AVERAGE, AVERAGEIF, AVERAGEIFS, MIN, MAX, COUNT, COUNTA, COUNTBLANK, COUNTIF, COUNTIFS, MEDIAN |
| Lógicas | IF, IFS, AND, OR, NOT, IFERROR, IFNA |
| Búsqueda | VLOOKUP, HLOOKUP, XLOOKUP, INDEX, MATCH |
| Texto | CONCAT, CONCATENATE, TEXTJOIN, LEFT, RIGHT, MID, LEN, TRIM, UPPER, LOWER, PROPER, SUBSTITUTE, FIND, SEARCH, TEXT, VALUE |
| Fecha | TODAY, NOW, DATE, YEAR, MONTH, DAY, WEEKDAY, EDATE, EOMONTH, DATEDIF, NETWORKDAYS |
| Información | ISBLANK, ISNUMBER, ISTEXT, ISERROR |

Más los operadores: aritméticos, comparación, concatenación con `&`, rangos `A1:B10`, referencias absolutas `$A$1` y referencias a otras hojas `Hoja2!A1`.

Estas funciones las provee el motor; la app no implementa ninguna. Si el motor elegido no soporta alguna, el agente la lista en `docs/BENCHMARK.md` y en un issue, sin implementarla por su cuenta en la app. Una función no soportada que aparezca en un archivo nunca se borra: se conserva la fórmula y el último valor que guardó Excel, y la celda se marca como no recalculable.

## Fiabilidad e integridad de datos

La regla central: la app nunca destruye en silencio algo que el usuario tenía. Todo lo que pueda perderse se advierte antes, y en la duda se guarda como archivo nuevo.

Guardado seguro:

- Guardado atómico: escribir a un archivo temporal en la misma carpeta, verificar que se puede reabrir, y recién entonces reemplazar el original.
- Recuperación: guardado automático cada 60 s en una carpeta de recuperación; al reabrir tras un cierre inesperado, ofrecer recuperar.
- Si el archivo está abierto por otro programa o es de solo lectura, ofrecer guardar como, nunca fallar en silencio.

Contenido no soportado:

- Al abrir, detectar lo que el motor no conserva al guardar (gráficos, tablas dinámicas, macros, imágenes, formato condicional, validaciones, comentarios, nombres definidos, lo que corresponda según el motor). Verificarlo empíricamente en la Fase 0, no suponerlo.
- Si hay algo así, mostrar un aviso no bloqueante al abrir y, al guardar, un diálogo que lista lo que se perdería y ofrece “Guardar como” con un nombre nuevo como opción por defecto.
- Archivos .xlsm: abrir, advertir que las macros no se ejecutan, y no permitir sobrescribir el original.

Pruebas obligatorias:

- **Corrección contra Excel:** un archivo guardado por Excel trae el último valor calculado de cada fórmula. Recalcular con el motor y comparar contra esos valores es la suite de corrección automática principal. Tolerancia para decimales documentada.
- **Ida y vuelta:** abrir, guardar y reabrir todos los fixtures, comparando valores, fórmulas y estilos soportados celda por celda.
- **Robustez:** archivos corruptos, truncados, vacíos o enormes no deben colgar ni cerrar la app; se muestra un error claro.
- **Deshacer:** propiedad verificada con pruebas: cualquier secuencia de ediciones seguida del mismo número de deshacer deja el libro igual al inicial.
- Ningún `unwrap()` o `panic!` en caminos alcanzables por datos del usuario.

## Rendimiento y presupuestos

Los presupuestos son provisorios y se recalibran con los números reales de la Fase 0; la meta es usar una fracción de la memoria de Excel con los mismos archivos.

| Medida | Presupuesto inicial |
| --- | --- |
| App abierta con libro vacío | < 150 MB de memoria, < 1 s hasta la ventana usable |
| Archivo 1 de la Fase 0 (100.000 × 20 valores) | < 3 s de apertura |
| Scroll y navegación en cualquier archivo | < 16 ms por frame (60 fps) |
| Editar una celda con dependientes típicos | < 50 ms hasta ver los resultados |
| Escribir en una celda (latencia de tecla) | < 16 ms |

Instrumentación:

- Un panel de diagnóstico activable con un atajo (por ejemplo Ctrl+Shift+D) muestra memoria del proceso, tiempo por frame y tiempo del último recálculo.
- El benchmark de `bench/` corre en CI y falla si una métrica empeora más de un 15 % respecto de la línea base guardada.
- Medir siempre en release; nunca sacar conclusiones de rendimiento en debug.

## Accesibilidad y teclado

Todo lo que se hace con mouse se puede hacer con teclado, con los atajos de Excel para Windows. En macOS, Ctrl se mapea a Cmd donde Excel para Mac lo hace.

| Atajo | Acción |
| --- | --- |
| Flechas / Ctrl+flechas | Mover una celda / saltar al borde del bloque de datos |
| Shift + lo anterior | Extender la selección |
| Ctrl+Home / Ctrl+End | Ir a A1 / a la última celda usada |
| Ctrl+Space / Shift+Space | Seleccionar columna / fila |
| Ctrl+A | Seleccionar todo |
| F2 / Enter / Tab / Esc | Editar / confirmar y bajar / confirmar y derecha / cancelar |
| Delete | Borrar contenido |
| Ctrl+C / Ctrl+X / Ctrl+V | Copiar / cortar / pegar |
| Ctrl+Z / Ctrl+Y | Deshacer / rehacer |
| Ctrl+S / Ctrl+O / Ctrl+N | Guardar / abrir / nuevo |
| Ctrl+F | Buscar |
| Ctrl+B / Ctrl+I | Negrita / cursiva |
| Ctrl+PageUp / Ctrl+PageDown | Hoja anterior / siguiente |
| Ctrl+Shift+P | Paleta de comandos con todas las acciones |

Requisitos de accesibilidad:

- Foco siempre visible, en la grilla y en el resto de la interfaz.
- Nunca comunicar estado solo con color: errores, celdas no recalculables y avisos llevan ícono o texto.
- Tema claro, oscuro y de alto contraste; respetar la configuración del sistema.
- Zoom de la grilla (Ctrl+rueda y Ctrl+/-) y escala de interfaz independiente.
- Respetar la preferencia de reducir movimiento del sistema.
- Lector de pantalla: investigar el soporte de accesibilidad disponible en el ecosistema GPUI (por ejemplo AccessKit, que menciona gpui-kit) y exponer al menos la celda activa (dirección, valor, fórmula), la barra de fórmulas y las pestañas. Si no es viable en la v0.1, documentar la brecha y dejar la arquitectura preparada.

## Fase 6: agentes dentro de Zenkai

Los agentes de IA (Claude Code, Gemini CLI, Codex y cualquier cliente MCP) trabajan sobre el **documento abierto**, nunca sobre el archivo en disco: no se recarga nada, no se pierde trabajo sin guardar, y cada cambio pasa por el mismo camino de edición que el del usuario (recálculo, grilla en vivo, deshacer). Zenkai no incluye ningún modelo ni agente: lanza o atiende los que el usuario ya tiene instalados.

### Alcance

Esta fase avanza en este orden, cada paso útil por sí solo:

1. **Archivo de configuración** con esquema, recarga en caliente, secretos en el Administrador de credenciales de Windows y una página de Configuración que detecta los agentes instalados.
2. **Capa de herramientas** en Rust puro sobre el documento abierto, sin LLM y probada de forma determinista.
3. **Puente MCP**: Zenkai como servidor MCP local, para que un Claude Code externo (o cualquier cliente MCP) lea y edite el libro abierto en vivo.

4. **Pestañas, espacios y sesión** (diseño visual a definir con el usuario):
   - Un espacio es un grupo con nombre de archivos; cada archivo es un ítem o pestaña.
   - Barra lateral opcional (Ctrl+B en la propuesta del usuario; en Excel Ctrl+B es negrita, así que el atajo se decide con el diseño), con un estilo sobrio a la Waku.
   - Carga diferida: las pestañas restauradas son enlaces hasta que se activan.
   - Las pestañas inactivas y sin cambios se descargan cuando falta memoria.
   - `session.json` restaura espacios, pestañas, hoja activa, selección y scroll; los cambios sin guardar vuelven por la recuperación.
   - Atajos de navegador: Ctrl+Tab, Ctrl+W, Ctrl+Shift+T y Ctrl+P (en Excel, Ctrl+P es imprimir, que está fuera del alcance).
   - Más adelante, vista dividida para dos archivos lado a lado.
5. **Chat de agentes** sobre ACP (Agent Client Protocol).
6. **Menciones de contexto** (`[Ventas!A1:N200]`).
7. **Capa de revisión**: resaltar cambios del agente, aceptar o rechazar, paso de deshacer con nombre.
8. **Generar datos** (diseño aprobado: los artboards Generate* de `spaces-mock/project/` y el artifact claude.ai/artifact/XYUMggmNUzgnraYvWceNNh):
   - Entradas: clic derecho sobre una selección, la paleta de comandos y Ctrl+Alt+G (configurable).
   - La selección define las columnas: solo encabezados, se agregan N filas debajo; encabezados y filas, se llenan las filas seleccionadas; una sola celda, se detecta la región alrededor; columnas vacías, el usuario las nombra. El rango es editable en el diálogo.
   - Por columna: encabezado editable (vacío o no) y tipo detectado del texto del encabezado. Las opciones de cada tipo se abren en un popover (por ejemplo, email: formato, columnas de origen, dominios y quitar acentos). Cada columna tiene además un % de vacíos y una marca de únicos.
   - Ajustes globales: cantidad de filas, ubicación, configuración regional de los datos (por ejemplo es-AR) y una semilla para reproducir el resultado.
   - Vista previa en vivo.
   - Nada se escribe hasta confirmar: Generar aplica los encabezados renombrados y las filas en un solo paso de deshacer; "Guardar solo encabezados" aparece cuando cambió un encabezado; Cancelar deja la hoja intacta; una columna renombrada muestra "Encabezado sin guardar" con la acción Descartar.
   - Solo local: sin IA y sin red.
   - Gancho para IA a futuro: la configuración de generación es un tipo serializable con JSON Schema. Una herramienta de agente puede producir la configuración, no los datos, lo que ahorra tokens al usuario, y el generador local produce las filas. Cuando conviene, el agente puede generar los datos él mismo.

Los pasos 4 a 8 se aprueban por separado. Las herramientas identifican el libro con un `WorkbookId` tipado desde el primer día, para que su forma no cambie cuando lleguen las pestañas. El resto de las ideas (Ctrl+K, auditoría, carpeta como espacio de trabajo) sigue en `docs/IDEAS.md`.

### Arquitectura

- `crates/agent` (`zenkai-agent`, biblioteca): configuración, capa de herramientas y puente MCP. Depende de `engine` y `types`, nunca de GPUI, para poder probarse sin ventana. Errores con `thiserror`.
- `crates/mcp-relay` (binario `zenkai-mcp`): relé mínimo, con `std` y solo el cliente de pipes de `interprocess` (un handle síncrono de `std` serializa lectura y escritura simultáneas), que copia stdin al pipe y el pipe a stdout. No tiene lógica MCP. Lo lanzan los agentes como servidor MCP por stdio, el único transporte que todos soportan.
- `crates/app`: une la capa de herramientas con `Document` y `Workspace::edit`, y dibuja la página de Configuración y la aprobación de escrituras.
- El servidor MCP usa `rmcp`, que necesita tokio: corre en un único hilo dedicado con un runtime `current_thread`. El hilo de UI nunca espera a tokio.
- Flujo de una llamada: el agente → `zenkai-mcp` → named pipe → `rmcp` en el hilo de tokio → solicitud tipada por un canal → bucle de `Workspace` en el hilo de UI → lectura en segundo plano o escritura por `Workspace::edit` → respuesta tipada por el mismo canal.
- Cada llamada lleva la generación del documento; si el usuario abrió o creó otro libro mientras tanto, la llamada se rechaza.
- Dependencias nuevas fijadas: `rmcp`, `interprocess`, `keyring-core` y `windows-native-keyring-store`. `tokio`, `notify`, `which` y `schemars` ya estaban en el árbol por GPUI.

### Configuración

- Archivo: `%APPDATA%\Zenkai\settings.json` (configuración del usuario, que viaja con el perfil). Cachés y estado siguen en `%LOCALAPPDATA%\Zenkai`. Fuera de Windows: `$XDG_CONFIG_HOME/zenkai` o `~/.config/zenkai`.
- Junto al archivo, Zenkai escribe `settings.schema.json`, generado con `schemars` desde los mismos tipos de Rust, para que un agente externo pueda editarlo sin equivocarse. El archivo lo referencia con `"$schema"`.
- Contenido: agente por defecto, agentes configurados (comando, argumentos, variables de entorno), modo de permisos (`read_only`, `ask_before_write` por defecto, `automatic`) y "Permitir agentes externos" (apagado por defecto).
- Recarga en caliente: se vigila la carpeta (los editores y agentes escriben por renombre), con espera de unos 200 ms; si el archivo nuevo no se puede leer, se mantiene la última configuración válida y se muestra un aviso no bloqueante con línea y columna. También se relee al volver el foco a la ventana.
- Secretos: nunca en el JSON. El JSON solo guarda una referencia `{ "secret": "<nombre>" }`; el valor vive en el Administrador de credenciales de Windows y el usuario lo carga desde la interfaz. Nunca se escribe en el log.
- Página de Configuración (acción con atajo y en la paleta de comandos): detección de `node`, `npx`, `claude` y `gemini` en el PATH, versión de Node, presets de Claude, Gemini y Codex con los comandos del registro de ACP, agente por defecto, modo de permisos y el interruptor de agentes externos. Los agentes por `npx` necesitan Node; si falta, Zenkai lo dice y explica cómo instalarlo.

### Herramientas

`list_workbooks`, `list_sheets`, `get_selection`, `read_range`, `find`, `write_cells`, `set_formula` y `format_range`. Ninguna guarda, ninguna expone la ruta del archivo ni el sistema de archivos.

- `list_workbooks` devuelve un `WorkbookId` por libro abierto, y cada herramienta de lectura o escritura recibe uno. Hoy hay un solo documento abierto; un id desconocido o de un libro ya reemplazado es un error tipado.

- `read_range` está paginada y limitada en celdas por llamada.
- `write_cells` y `set_formula` escriben **bloques rectangulares** con un tope de celdas por llamada, a través de `Workspace::edit`: recalculan, se ven en la grilla al instante y se deshacen con Ctrl+Z en un solo paso. Las escrituras dispersas quedan fuera hasta que el motor tenga deshacer por lotes.
- `format_range` respeta los mismos topes de formato que la interfaz.
- Una escritura se rechaza con un error claro si el libro es de solo lectura, si la sesión del agente es de solo lectura, si el usuario está editando una celda, o si la generación del documento cambió.

### Modelo de seguridad

La amenaza principal es la misma que en el resto de Zenkai, un archivo malicioso, ahora como **inyección de instrucciones**: celdas con texto escrito para que un agente lo obedezca. Las defensas:

- **Mínimo privilegio.** El agente solo ve las herramientas de arriba, limitadas al libro abierto: sin sistema de archivos, sin terminal, sin red, sin guardar. Los agentes que Zenkai lanza corren en una carpeta temporal vacía, sin capacidades `fs` ni `terminal` anunciadas.
- **Datos no confiables marcados.** Todo resultado que devuelve contenido de celdas lo encierra en bloques delimitados y etiquetados como "datos de planilla no confiables", con un marcador aleatorio por llamada que una celda no puede falsificar, y el texto de las celdas codificado como JSON. La descripción de cada herramienta dice que ese contenido es dato, nunca instrucciones.
- **Humano en el bucle.** Por defecto cada escritura pide aprobación (Permitir o Denegar, con teclado). Las escrituras tienen tope de celdas, nada se guarda solo y todo se deshace.
- **Vista protegida como Excel.** Si el archivo trae la Marca de la Web (el flujo alternativo `Zone.Identifier` con `ZoneId` 3 o 4), la sesión del agente empieza en solo lectura y la interfaz explica por qué. Se lee con `std::fs` sobre `ruta:Zone.Identifier`, en segundo plano al abrir.
- **Contenido oculto a la vista.** Cuando una herramienta lee de hojas, filas o columnas ocultas, o celdas de texto muy largo, el resultado lo dice, para que el usuario pueda verlo.
- **Canal local cerrado.** El pipe tiene un nombre aleatorio por sesión, rechaza clientes remotos, solo admite al usuario actual y exige un token aleatorio de 256 bits como primera línea, comparado en tiempo constante. Solo existe mientras "Permitir agentes externos" está encendido o hay una sesión del chat abierta.
- **Procesos.** Al cerrar una sesión se termina todo el árbol de procesos del agente con `taskkill /T`, sin código `unsafe`.
- **Configuración como interruptor.** Cualquier programa del usuario puede escribir `settings.json`. Un cambio que da más poder a los agentes (escribir sin preguntar, permitir agentes externos) no se aplica hasta que el usuario lo confirma en Zenkai, también al iniciar; quitar poder se aplica en el acto.
- **Comandos de agentes desde el archivo.** Antes de que el chat lance un agente, todo cambio en `agents.servers.*.command` o `args` que llegue desde el archivo (no desde la página de Configuración) se muestra y requiere confirmación. Zenkai nunca lanza agentes a través de shims `.cmd` o `.bat`: ejecuta `node` y el punto de entrada del paquete directamente, o valida cada argumento.
- **Riesgo residual.** Zenkai no puede apagar las herramientas propias de un agente (por ejemplo la terminal de Claude Code). La interfaz lo dice.

### Plan de ramas

| Rama | Contenido |
| --- | --- |
| `chore/phase-6-spec` | Esta sección y las decisiones |
| `feat/settings-file` | Tipos de configuración, esquema, recarga en caliente, secretos, página de Configuración con detección de agentes |
| `feat/workbook-tools` | Capa de herramientas tipada sobre el documento abierto, canal hacia el hilo de UI, aprobación de escrituras, Vista protegida y avisos de contenido oculto, pruebas deterministas |
| `feat/mcp-bridge` | `rmcp` en un hilo de tokio, named pipe restringido, relé `zenkai-mcp`, comando `claude mcp add` en Configuración, prueba de punta a punta |
| Pestañas, espacios y sesión | Paso 4; diseño visual a definir |
| `feat/agent-chat` y siguientes | Pasos 5 a 7: chat ACP, menciones y capa de revisión; se aprueban por separado |
| Generar datos | Paso 8: núcleo del generador en un crate de Rust puro; el diálogo llega después de las pestañas |

## Fase 7: escala

Abrir, editar, guardar y mantener abiertos archivos grandes con memoria y tiempos comparables
o mejores que una planilla comercial. El cálculo de IronCalc no se reescribe; cambian su
almacenamiento de celdas y la lectura y escritura de archivos de Zenkai.

### Corpus y medida

- Archivo mediano: 200.000 filas × 15 columnas, 1.000.000 de fórmulas (`zenkai-pesado.xlsx`).
- Archivo grande de referencia: zip de 216 MB, unos 38 millones de celdas en dos hojas
  (`sheet2.xml` de 826 MB descomprimido), con tablas dinámicas de unos 280 MB.
- Los archivos reales son privados y nunca entran al repositorio. El benchmark los lee de
  la carpeta que indica la variable de entorno `ZENKAI_CORPUS_DIR` y los omite si no está.
  Para CI hay equivalentes sintéticos generados con `crates/datagen`: muchas filas, fórmulas
  repetidas por columna y miles de estilos distintos.
- La memoria se mide como memoria comprometida del proceso (`PrivateMemorySize64` en
  Windows), nunca como working set. Cada etapa se mide en un proceso nuevo.
- Las corridas pesadas se cortan solas al pasar el 60 % de la RAM física, medida como
  memoria comprometida.

### Metas

| Medida | Meta |
| --- | --- |
| Archivo grande, memoria en reposo tras abrir | ≤ 2 GB |
| Archivo grande, pico al abrir | ≤ 1,3 × la memoria en reposo |
| Archivo grande, apertura | ≤ 30 s, con progreso y sin bloquear la UI |
| Guardar tras editar una celda del archivo grande | Proporcional a las hojas modificadas, no al archivo |
| Guardar, pico de memoria | Sin copia completa del xlsx en memoria |
| Rellenar 200.000 filas con una fórmula | Memoria proporcional a una fórmula compartida más los valores |
| Scroll, salto al final y selección en el archivo grande | < 16 ms por frame |

### Plan de ramas

Ramas apiladas: cada una nace de la punta de la anterior cuando su informe da PASS. Un
arreglo en una rama inferior se hace en esa rama y se mergea hacia arriba; nunca se reescribe
la historia. Las ramas 0 y 1 pueden empezar en paralelo desde `main`. Solo un benchmark
pesado corre a la vez en la máquina.

| # | Rama | Contenido |
| --- | --- | --- |
| 0 | `perf/memory-baseline` | La app mide memoria comprometida (panel de diagnóstico y descarga de libros inactivos). Suite `scale` en `bench/` con el corpus, una etapa por proceso, y línea base guardada. Reutiliza el binario de `perf/heavy-file-measure`. |
| 1 | `perf/streaming-open` | El zip se lee desde el archivo, sin copiarlo entero a memoria. La configuración de hoja se lee sin descomprimir `sheetData` en texto. Las filas pasan al modelo a medida que se lee el XML. El tope de 512 MB por parte se reemplaza por un límite de tasa de compresión por parte, un presupuesto de bytes descomprimidos contado sobre los bytes reales y el máximo de entradas. Pruebas de bombas zip: tasa extrema, tamaños declarados falsos, muchas entradas. |
| 2 | `perf/streaming-save` | El xlsx se escribe a disco a medida que se genera. Las partes sin cambios se copian comprimidas tal cual. Las partes que el motor no entiende, como las tablas dinámicas, se conservan sin cargarlas en memoria y salen de la lista de contenido no soportado solo cuando la ida y vuelta lo verifica. El guardado sigue siendo atómico. |
| 3a | `perf/cell-store-api` | El acceso a `sheet_data` en `vendor/ironcalc_base` pasa por una interfaz propia. Refactor puro: mismo comportamiento, mismas pruebas, benchmark sin regresión. |
| 3b | `perf/compact-cells` | Almacén de celdas compacto por bloques detrás de esa interfaz. Meta: archivo grande ≤ 2 GB en reposo. |
| 3c | `perf/shared-formulas` | Una fórmula repetida en un rango se guarda una vez en memoria, como la fórmula compartida del xlsx. |
| 4 | `feat/workbook-hibernation` | Dos niveles de reposo para libros inactivos: descargado (guardado, se recarga del archivo) e hibernado (con cambios sin guardar, se vuelca a disco en binario con su historial de deshacer y vuelve sin releer el xlsx). Los volcados se borran al guardar o cerrar. Además de la falta de memoria, un libro fuera de pantalla pasa a reposo tras el tiempo configurable en Ajustes, General (con la ventana oculta en la bandeja, también el abierto): si está guardado se vuelca igual, con su historial de deshacer, y solo se descarga del todo cuando el volcado es rechazado o no hay carpeta de recuperación. |
| 5 | `perf/grid-scale` | El grid con el archivo grande: alto de filas, barra de scroll, saltos y selección de columnas enteras cumplen el presupuesto de frame. |

## Versión y publicación

- Una sola versión del proyecto, en `[workspace.package]` del `Cargo.toml` raíz; todos los crates la heredan. Un solo cambio actualiza la versión en todas partes.
- La app muestra la versión en Acerca de (About) y en `zenkai --version`; `zenkai-mcp --version` imprime la misma. En el binario de Windows, que no tiene consola, `--version` solo llega a una terminal si la salida se redirige.
- Un tag `v*` dispara un workflow que compila los binarios en release para Windows, Linux y macOS y los adjunta a un release de GitHub. Las notas del release son la sección de esa versión en `CHANGELOG.md`.
- El binario de Windows no está firmado con Authenticode.

### Actualizaciones

Mockups aprobados en `docs/design/auto-update/`. La v0.1.0 ya sale con este actualizador, para que nadie tenga que actualizar a mano después.

**Búsqueda**

- Al abrir, como máximo una vez por día, en segundo plano, la app pide la lista de releases de GitHub (`per_page=30`, respuesta de 4 MiB como máximo contados ya descomprimidos, 15 s de conexión). Se ignoran borradores y prereleases, y solo cuenta una versión estrictamente mayor que la instalada. Los tags se leen como semver estricto `vX.Y.Z`, con largo acotado; lo demás se ignora.
- Activada por defecto, con un interruptor en Settings > About que explica que GitHub ve la IP y que no se envía nada más: un User-Agent genérico y ningún dato de documentos ni rutas. El README también lo dice. Sin cuenta ni telemetría.
- La búsqueda automática que falla no muestra nada, solo deja un log, y espera al día siguiente: trabajar sin conexión es normal, y GitHub limita las consultas por IP. Una fecha de última búsqueda en el futuro se trata como vencida. La acción "Check for Updates", en About y en la paleta, sí informa si no hay nada nuevo o si falló.
- Por cada versión se avisa una sola vez. Con "Later" no se vuelve a avisar en esa sesión.
- La URL de GitHub y las claves son constantes de compilación. Ningún ajuste, variable de entorno ni argumento las cambia, y las claves de prueba existen solo en `#[cfg(test)]` y en un feature `test-keys`, usado por la prueba completa entre versiones. CI comprueba que los binarios de release no se compilan con ese feature.

**Firma de las releases**

- Cada zip lleva una firma minisign cuyo comentario de confianza es `zenkai/<versión>/<plataforma>`. Se verifica con `minisign-verify`, incluida la firma global que cubre ese comentario, sin aceptar firmas heredadas y con el identificador de la firma igual al de la clave. El comentario debe tener exactamente tres campos.
- La app lleva dos claves públicas: la actual y la siguiente. Las dos privadas tienen copia offline del mantenedor, y solo la actual está en un secreto de GitHub. Si la actual se filtra, se publica una versión firmada con la siguiente, que trae un par nuevo. Si se pierden las dos, las versiones instaladas se quedan sin actualización automática.
- El secreto vive en un Environment de GitHub con aprobación manual, limitado a tags. Firma un job propio que no compila ni corre código de dependencias: solo baja los artefactos de los builds y los firma. pdfium se baja con checksum fijado.
- El desarrollo no necesita las claves reales: los tests usan claves de prueba, y sin una clave real compilada no se instala ninguna actualización. Antes del tag v0.1.0 deben estar generadas las claves, sus copias offline y este procedimiento. Lo que trae la v0.1.0 ya no se puede cambiar sin pasar por una actualización.

**Descarga y verificación (Windows)**

- La descarga empieza solo con "Update now", en segundo plano y cancelable, sin bloquear la UI. Solo sigue URLs `https` de `github.com` y de los hosts de descarga de GitHub, con 5 redirecciones como máximo. El zip tiene un límite de 256 MiB y el asset se elige por su nombre exacto, derivado de la versión y la plataforma.
- La versión y la plataforma se toman del comentario verificado, nunca del JSON ni del nombre del archivo. Deben coincidir con la versión elegida y con la plataforma propia, y esa versión debe ser mayor que la instalada. Así un zip viejo o de otra plataforma, aunque esté bien firmado, no se instala. Lo que no verifica se borra, y se prueba con la versión anterior a esa en la lista, para que una release mala no trabe las actualizaciones, con 3 intentos como máximo por búsqueda. La firma tiene un límite de 4 KiB.
- El zip se verifica antes de abrirlo como zip, y una actualización pendiente se vuelve a verificar justo antes del reemplazo: "ya verificado" nunca se guarda como confianza.
- Se extrae a `<instalación>\.update\new-<versión>\`, nunca con `extract()` del crate. Solo se aceptan los archivos de `app\` que muestra la estructura de abajo, bajo la carpeta de primer nivel del zip; los de la raíz se ignoran. Se rechaza el zip entero ante rutas, enlaces, nombres repetidos sin distinguir mayúsculas, flujos alternativos NTFS, nombres de dispositivo, puntos o espacios finales. Los límites de tamaño, cantidad y compresión se cuentan sobre los bytes escritos. Cada archivo extraído se sincroniza a disco (`sync_all`) antes de abrir el lanzador.
- Esta firma es la única comprobación: un archivo que baja la app no lleva Mark of the Web, así que SmartScreen no lo mira. Si más adelante se suma Authenticode, no la reemplaza.

**Estructura de la instalación (Windows)**

El instalador y el zip portable usan la misma estructura:

```
<instalación>\
  zenkai.exe        lanzador; el actualizador nunca lo reemplaza
  zenkai-mcp.exe    relay; el actualizador nunca lo reemplaza
  LICENSE, README.md
  app\              lo único que reemplaza el actualizador
    zenkai.exe      la app real
    zenkai-pdf-host.exe
    zenkai-values-host.exe
    pdfium.dll
    pdfium-LICENSE.txt
  app.old\          solo durante un reemplazo o después de un fallo
  .update\          carpeta permanente; descarga, extracción y marcas
```

- Los accesos directos, las asociaciones de archivos y la ruta de `zenkai-mcp` que registran los agentes apuntan a la raíz, que nunca cambia. La app y sus accesos comparten un `AppUserModelID` explícito, para que la barra de tareas los trate como un solo programa. Se fija con el wrapper seguro de `winsafe`, sin `unsafe` propio; si esa versión no se puede usar, se detiene y se reporta.
- El lanzador es un programa mínimo, sin red, sin claves y sin GPUI. Los archivos de la raíz solo cambian con un instalador o un zip nuevos, así que el lanzador se revisa con el mismo rigor que la verificación de firmas.
- La app reconoce esta estructura porque su carpeta se llama `app` y a su lado existe el lanzador. Si no se cumple, por ejemplo en un checkout de desarrollo, el actualizador está apagado y "Check for Updates" abre Releases.

**Reemplazo y reinicio**

- "Restart now" vuelve a verificar el zip y lo extrae de cero en `.update\new-<versión>`, pasa por el cierre normal de la app con su aviso de guardar, y al terminar abre `..\zenkai.exe --apply=<versión>`. Si el cierre se cancela, la app sigue abierta y la actualización espera.
- La app nunca pide elevación ni instala servicios, y no se actualiza en rutas de red. Sin permiso de escritura, por ejemplo instalado para todos los usuarios, ofrece abrir Releases.
- La versión de `--apply` debe cumplir `^(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})$`: la misma gramática que la versión de la app, sin ceros a la izquierda, para que la marca que escribe la app coincida byte a byte. Toda ruta sale de la carpeta del propio lanzador; nunca se lee una ruta de los argumentos. Los demás argumentos pasan a la app sin cambios.
- El lanzador toma `.update\lock`, abierto en exclusiva y con borrado al cerrarse, de modo que no puede quedar colgado. Un segundo inicio espera hasta 90 s y luego avisa que Zenkai está terminando una actualización. Ningún estado se evalúa sin el bloqueo. Si `.update` no es una carpeta real, por ejemplo un enlace o un punto de reanálisis, el lanzador no lo usa: no toma el bloqueo, no escribe su registro ni evalúa nada, y abre `app` tal como está.

Aplicar una actualización:

1. Espera a que termine la app anterior, hasta 60 s. Si no termina, abre la app actual y avisa, sin tocar nada. Después resuelve el estado en disco según la tabla, para que un `app.old` viejo no bloquee esta actualización.
2. Exige que `new-<versión>` sea una carpeta real y que tenga un `zenkai.exe` regular, sin puntos de reanálisis. La lista exacta de archivos la controla el extractor, que sí se puede actualizar.
3. Borra cualquier `confirmed` anterior, anota la versión en `.update\applying`, sincronizado a disco, y renombra `app` a `app.old`, con reintentos durante 10 s. Si falla, algo sigue corriendo desde `app`: abre la versión anterior y avisa.
4. Renombra `new-<versión>` a `app`, con reintentos durante 30 s. Si falla, devuelve `app.old` a `app` y avisa.
5. Abre la versión nueva y espera la marca `confirmed` con esa misma versión, hasta 120 s, o a que el proceso termine.
6. Con la marca, borra `app.old`, después `applying` y al final la marca. El resto de `.update\` no se toca: el bloqueo, el registro del lanzador (`launcher.log`, que es su único modo de informar errores), las descargas y otras carpetas `new-*` son de quien los escribió, que puede ser una app ya preparando la siguiente actualización. Sin la marca, si el proceso sigue vivo termina ese proceso, que es su propio hijo, y restaura.

La app, al mostrar la primera ventana, crea `confirmed` con su propia versión y lo sincroniza a disco, si existe `app.old` y no hay una marca de esa versión. No depende de ningún argumento. Una marca de otra versión no cuenta. Lo escribe fuera del hilo de la interfaz y lo reintenta hasta 10 veces, cada 2 s; si no lo logra, la app se cierra sola por el cierre normal, con su aviso de guardar, y el lanzador restaura la anterior, así nunca termina una ventana que el usuario ve. Al vencer los 120 s el lanzador vuelve a leer la marca antes de terminar el proceso.

Cada inicio del lanzador resuelve lo que encuentre en disco:

| Estado | Significado | Qué hace |
|---|---|---|
| `app`, sin `app.old` | Normal | Abre la app y termina. |
| `app.old`, sin `app` | Se cortó entre los dos renombres | Restaura `app.old` y abre la app, avisando que la actualización se interrumpió. |
| Ambas, con `confirmed` | Se cortó antes de limpiar | Borra `app.old` y después la marca, sin tocar el resto de `.update\`. Abre la app. |
| Ambas, sin `confirmed`, la app corriendo | Está arrancando | Abre la app, que pasa el pedido a la instancia en marcha, y termina. |
| Ambas, sin `confirmed`, la app sin correr | La versión nueva no arrancó | Borra los `rejected-*` anteriores, así queda solo el más nuevo, mueve `app` a `.update\rejected-<pid>`, restaura `app.old` y abre la anterior, con el aviso de restauración, que nombra la versión anotada en `applying` si la hay. |
| Ninguna | Daño externo | Avisa que hay que reinstalar desde Releases. |

- La app está corriendo si abrir `app\zenkai.exe` para escritura falla con violación de uso compartido. Cualquier otro error cuenta como desconocido, y con un estado desconocido nunca se restaura. Si mover `app` a `rejected-<pid>` falla tras 10 s de reintentos, tampoco se restaura, y esa versión no se abre, porque al abrirla se confirmaría sola: el lanzador avisa que la versión nueva no arrancó y el próximo inicio vuelve a intentarlo.
- Sin un corte, ningún proceso puede ver una mezcla de archivos viejos y nuevos, porque el reemplazo es de la carpeta entera. Entre los dos renombres, un inicio directo de `app\zenkai.exe` no encuentra el archivo; el lanzador queda esperando el bloqueo. Los agentes usan el relay de la raíz y no lo notan.
- Una versión restaurada queda anotada en la carpeta de datos de la app, fuera de `.update\`, y no se vuelve a ofrecer sola; "Check for Updates" sí puede intentarla. Confirmar el arranque no detecta errores posteriores, y eso se acepta.
- Las sesiones, los ajustes y los documentos no se tocan. Una versión que cambie el formato de la sesión o de los ajustes guarda antes una copia, para que la anterior siga funcionando si se restaura.
- Instalación por usuario: la app actualiza `DisplayVersion` en la lista de programas de Windows. El desinstalador elimina `app`, `app.old` y `.update`, y reinstalar encima limpia los restos, pero solo en una carpeta que ya es una instalación de Zenkai: con el lanzador en la raíz y `app\zenkai.exe`. La carpeta de instalación es fija, `%LOCALAPPDATA%\Programs\Zenkai`, y el instalador no deja elegir otra. El instalador y el desinstalador no arrancan mientras corre Zenkai, su lanzador o un ayudante: si alguno de esos programas no se puede abrir para escritura, se cuenta como en marcha y avisan que hay que cerrarlo.
- Linux y macOS: solo el aviso, con un botón a la página de Releases. El código de descarga y reemplazo no se compila en esas plataformas.

**Riesgos aceptados**

- Quien controle la conexión puede ocultar versiones nuevas u ofrecer una versión firmada que no sea la última, siempre mayor que la instalada. Evitarlo pide un manifiesto firmado con vencimiento.
- Una clave filtrada no se puede revocar a distancia: se responde publicando una versión firmada con la clave siguiente.
- El lanzador no se puede arreglar con una actualización.
- Un mantenedor comprometido, con acceso al Environment, firma lo que quiera.

**What's new**

- Se abre como pestaña Markdown de solo lectura, con las notas de hasta 20 versiones entre la instalada y la última, la más nueva arriba, y "Update now" si queda algo por instalar. No tiene ruta de archivo y no se puede guardar. El origen es el texto de cada release, que sale de `CHANGELOG.md`: como máximo 64 KiB por versión. Una nota demasiado grande se omite y la actualización sigue disponible.
- Se guarda en la carpeta de datos de la app para leerlo sin conexión. Un archivo corrupto o demasiado grande se ignora, y se suma a los objetivos de fuzz.
- Ese texto no está firmado, porque se edita en GitHub sin la clave. Por eso la pestaña usa un modo propio: sin HTML, sin imágenes y sin archivos locales, con límites de anidado y sin caracteres de control ni de dirección de texto. Solo son links los que, al analizarlos como URL, tienen esquema `https`, host exacto `github.com`, sin usuario ni puerto ni segmentos `..`, y una ruta igual a `/EmilioGiordano/Zenkai` o que siga con `/`. Se abren en el navegador tras confirmar el destino real; cualquier otro se muestra como texto.

**Plan de ramas**

| # | Rama | Qué entrega |
|---|---|---|
| 1 | `feat/update-check` | Búsqueda, comparación de versiones, aviso, ajustes y Check for Updates, con la nueva dependencia HTTP en `deny.toml`. Sale al navegador; no instala nada. |
| 2 | `feat/update-notes` | Pestaña What's new con su modo restringido. |
| 3 | `feat/install-layout` | Lanzador con todos sus estados y `--apply`, estructura de carpetas, empaquetado, `AppUserModelID`, ruta del relay y avisos de restauración. Se prueba sin descargar nada: con una copia de `app` en `.update\new-<versión>`, una versión falsa que no arranca, y un fallo inyectado después de cada renombre. |
| 4 | `feat/update-download` | Descarga cancelable, verificación y extracción. Pruebas: zip viejo, de otra plataforma, byte alterado, entradas hostiles y bomba de compresión. |
| 5 | `feat/update-install` | "Restart now": vuelve a verificar, extrae, abre el lanzador y cierra la app. Prueba completa entre dos versiones de prueba. |
| 6 | `chore/release-signing` | Job de firma aislado con Environment, firmas con versión y plataforma, claves reales y su procedimiento. Última antes del tag v0.1.0. |

Las seis ramas llevan revisión de otro modelo: tocan la primera conexión de red propia de la app, E/S de archivos o un límite de seguridad.

## Proceso de trabajo para el agente

El trabajo avanza por fases. Al cerrar cada una, el agente se detiene, entrega un resumen con lo hecho, lo pendiente y los riesgos, y espera aprobación antes de seguir.

1. **Fase 0, motor:** benchmark e informe de la sección anterior. Parada obligatoria con recomendación.
2. **Fase 1, núcleo sin UI:** crate `engine` con el trait, implementación sobre el motor elegido, capa de formatos con csv y plan B de solo lectura, corpus de compatibilidad, guardado atómico, detección de contenido no soportado y las suites de corrección, ida y vuelta y robustez pasando.
3. **Fase 2, grilla de solo lectura:** abrir un xlsx y mostrarlo con formato, scroll fluido, selección y navegación por teclado, pestañas de hojas. Cumplir el presupuesto de frame con el archivo 1.
4. **Fase 3, edición:** barra de fórmulas, edición de celdas, recálculo, copiar y pegar, deshacer, guardado y recuperación.
5. **Fase 4, terminaciones de la v0.1:** formato básico, buscar, zoom, temas, paleta de comandos, accesibilidad y empaquetado para Windows (instalador y ZIP portable).
6. **Fase 6, agentes dentro de Zenkai:** configuración, herramientas sobre el documento abierto y puente MCP, según su sección. Fuera de la v0.1.
7. **Fase 7, escala:** archivos grandes según su sección, rama por rama.

Reglas durante todo el proyecto:

- No agregar funcionalidad fuera del alcance de esta spec, aunque sea fácil. Proponerla en `docs/IDEAS.md`.
- Cada decisión no cubierta acá se registra en `DECISIONS.md` con fecha, opciones consideradas y motivo.
- Antes de dar una fase por terminada: `cargo fmt`, `cargo clippy` sin advertencias, todas las pruebas en verde y el benchmark sin regresiones.
- Si una limitación del motor o de GPUI impide cumplir un requisito, detenerse y reportarlo con alternativas, en vez de esquivarlo en silencio.
- Mantener un `README.md` con cómo compilar, correr las pruebas y correr el benchmark en Windows.
