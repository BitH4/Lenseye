<p align="center">
  <img src="assets/lenseye-banner.svg" width="100%" alt="Lenseye">
</p>

---

<p align="center"><strong>Copia texto de cualquier parte de tu pantalla, incluso donde no puedes seleccionarlo.</strong></p>

<p align="center">
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Versi%C3%B3n-0.1.0-7954B3" alt="Versión 0.1.0"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/Licencia-GPL%203.0-58438A" alt="Licencia GPL 3.0"></a>
  <a href="#compatibilidad"><img src="https://img.shields.io/badge/Linux-X11%20%7C%20Wayland-30204F?logo=linux&amp;logoColor=white" alt="Linux: X11 y Wayland"></a>
</p>

<p align="center">
  <a href="#instalación">Instalación</a> ·
  <a href="#primera-captura">Primera captura</a> ·
  <a href="#atajos">Atajos</a> ·
  <a href="#terminal">Terminal</a> ·
  <a href="#configuración">Configuración</a> ·
  <a href="#privacidad">Privacidad</a>
</p>

**Lenseye** reconoce texto en tu escritorio Linux mediante OCR local. Puedes copiar un comando de un tutorial en pausa, buscar una palabra en un documento escaneado o extraer una tabla de una imagen. Hazlo directamente sobre la pantalla, sin guardar una captura ni subirla a un servicio externo.

## Instalación

### Debian 13 y Parrot 7

Si tienes el paquete `.deb` para **amd64**, abre una terminal en la carpeta que lo contiene y ejecuta:

```sh
sudo apt install ./lenseye_0.1.0_amd64.deb
```

El paquete incluye el lanzador de escritorio, el manual y el autocompletado para Bash y Zsh. APT instala los modelos de reconocimiento en español e inglés.

<details>
<summary><strong>Instalar desde el código fuente</strong></summary>

Necesitas [Rust estable](https://rustup.rs/) 1.92 o posterior y Cargo. Desde la raíz del repositorio:

```sh
sudo apt update
sudo sh packaging/debian/dependencies.sh build
sh packaging/debian/build.sh
sudo apt install "./target/debian/lenseye_0.1.0_$(dpkg --print-architecture).deb"
```

</details>

## Primera captura

Abre **Lenseye** desde el menú de aplicaciones o ejecuta `lenseye capture`. La pantalla queda fija mientras seleccionas el texto.

1. Haz **clic** sobre una frase, **doble clic** sobre una palabra o arrastra para seleccionar un fragmento.
2. Pulsa **Ctrl+C** para copiar. La captura sigue abierta para que puedas seleccionar y copiar otro fragmento.
3. Pulsa **Esc** para volver al escritorio y pega el texto en la aplicación de destino.

Si solo necesitas una zona, ejecuta `lenseye capture --quick` y dibuja un rectángulo. Lenseye copia el texto que encuentre y cierra la captura.

<p align="center">
  <img src="assets/overlay.png" width="100%" alt="Captura de Lenseye con texto resaltado y el panel de atajos abierto en la esquina superior derecha">
</p>

## Atajos

Abre **Atajos** en la esquina superior derecha o pulsa <kbd>F1</kbd> para consultar las teclas activas durante la captura.

| Acción | Atajo predeterminado |
| --- | --- |
| Seleccionar una línea | Triple clic |
| Seleccionar un rectángulo | <kbd>Alt</kbd> + arrastrar |
| Seleccionar todo el texto reconocido | <kbd>Ctrl</kbd> + <kbd>A</kbd> |
| Copiar y seguir seleccionando | <kbd>Ctrl</kbd> + <kbd>C</kbd> |
| Copiar conservando los saltos de línea | <kbd>Ctrl</kbd> + <kbd>Mayús</kbd> + <kbd>C</kbd> |
| Copiar y salir | <kbd>Intro</kbd> |
| Reconocer solo una región | <kbd>R</kbd> |
| Buscar texto | <kbd>Ctrl</kbd> + <kbd>F</kbd> |
| Editar antes de copiar | <kbd>Ctrl</kbd> + <kbd>E</kbd> |
| Leer un código QR o de barras | <kbd>Q</kbd> |
| Cerrar el panel activo o salir | <kbd>Esc</kbd> |

Con **clic derecho** puedes elegir el formato de copia: original, párrafo, una línea, código o tabla separada por tabulaciones (TSV). Usa TSV para pegar los datos en una hoja de cálculo.

## Terminal

| Quiero… | Comando |
| --- | --- |
| Delimitar una zona antes del reconocimiento | `lenseye capture --region` |
| Copiar código con su sangría | `lenseye capture --region --profile code` |
| Leer texto pequeño | `lenseye capture --region --profile accurate` |
| Reconocer español e inglés | `lenseye capture --language spa+eng` |
| Capturar el segundo monitor en X11 | `lenseye capture --monitor 1` |
| Abrir una imagen guardada | `lenseye open "mi captura.png"` |
| Comprobar idiomas, pantallas y permisos | `lenseye doctor` |

Lenseye admite PNG, JPEG, WebP, BMP y TIFF. Para consultar todas las opciones, ejecuta `lenseye capture --help` o `man lenseye`.

**Si el texto sale incompleto**, pulsa <kbd>R</kbd> y encuadra solo las líneas que necesitas. Si el análisis tarda más de tres segundos, Lenseye te permite delimitar una zona más pequeña. Para revisar un comando antes de pegarlo, abre el editor con <kbd>Ctrl</kbd> + <kbd>E</kbd> y confirma con <kbd>Ctrl</kbd> + <kbd>Intro</kbd>.

## Configuración

`lenseye config` muestra la configuración actual y su ubicación. Para crear el archivo por primera vez, ejecuta `lenseye config --init`. La ruta predeterminada es `~/.config/lenseye/config.toml`.

En `[ocr]` puedes elegir los idiomas instalados y el perfil: `fast`, `balanced` (predeterminado), `accurate` o `code`. En `[keys]` puedes cambiar las teclas de la captura y en `[shortcuts]`, las combinaciones globales.

### Atajos globales

Para tener Lenseye disponible desde cualquier aplicación, activa el servicio de usuario:

```sh
systemctl --user enable --now lenseye.service
```

| Atajo | Acción |
| --- | --- |
| <kbd>Super</kbd> + <kbd>Mayús</kbd> + <kbd>T</kbd> | Capturar la pantalla |
| <kbd>Super</kbd> + <kbd>Mayús</kbd> + <kbd>R</kbd> | Elegir una región |
| <kbd>Super</kbd> + <kbd>Mayús</kbd> + <kbd>C</kbd> | Copiar una región y salir |

Tras cambiar los atajos, ejecuta `systemctl --user restart lenseye.service`. Para desactivarlos, usa `systemctl --user disable --now lenseye.service`.

## Compatibilidad

- **X11:** captura el monitor donde está el puntero. Si usas bspwm con sxhkd, también puedes asignar `lenseye capture` directamente a una combinación libre.
- **Wayland:** el portal del escritorio te pide elegir la fuente que quieres compartir. Necesitas PipeWire y un proveedor de `xdg-desktop-portal` compatible con tu sesión. Si el escritorio no admite atajos globales mediante el portal, asígnalos desde sus ajustes.

## Privacidad

El reconocimiento se realiza en tu equipo. Lenseye procesa las capturas en memoria y no guarda un historial. El modo residente mantiene el motor preparado y espera tus atajos sin analizar la pantalla en segundo plano.

Al copiar, el texto pasa al portapapeles del sistema. En X11, Lenseye puede seguir activo después de cerrar la captura para que puedas pegar el texto hasta que otra aplicación reemplace el contenido.

## Licencia

Lenseye se distribuye bajo la [Licencia Pública General de GNU, versión 3](LICENSE).
