#[cfg(feature = "wayland")]
pub mod wayland;
pub mod x11;

use image::RgbImage;

pub struct Frame {
    pub pixels: RgbImage,
    /// Posición física del monitor de origen en el escritorio X11.
    pub monitor: Option<Area>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Copy, Debug)]
pub enum Target {
    Desktop,
    Cursor,
    Monitor(usize),
    Region(Area),
}

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("No se pudo conectar con X11: {0}")]
    Display(#[from] x11rb::errors::ConnectError),
    #[error("Conexión X11 interrumpida: {0}")]
    Connection(#[from] x11rb::errors::ConnectionError),
    #[error("Error de captura X11: {0}")]
    Reply(#[from] x11rb::errors::ReplyError),
    #[error("Monitor o región no disponible")]
    Geometry,
    #[error("Formato de imagen no admitido o datos incompletos")]
    Format,
}
