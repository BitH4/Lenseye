use super::screen::{self, Word};
use super::{OcrEngine, OcrError, Preprocessing, Profile, languages, prepare};
use image::RgbImage;
use lenseye_core::{Document, Path, Rect, Transform, Unit};
use std::{
    ffi::{CStr, CString, c_void},
    ptr,
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};
use tesseract_sys as api;
use unicode_segmentation::UnicodeSegmentation;

pub struct Tesseract(*mut api::TessBaseAPI, Preprocessing);

impl Drop for Tesseract {
    fn drop(&mut self) {
        // El constructor solo conserva punteros propios no nulos.
        unsafe { api::TessBaseAPIDelete(self.0) }
    }
}

pub fn version() -> String {
    // TessVersion devuelve una cadena estática terminada en NUL.
    unsafe {
        CStr::from_ptr(api::TessVersion())
            .to_string_lossy()
            .into_owned()
    }
}

impl Tesseract {
    pub fn new(models: &str) -> Result<Self, OcrError> {
        let installed = languages();
        for name in models.split('+') {
            if !installed.iter().any(|s| s == name) {
                return Err(OcrError::Model(name.into()));
            }
        }
        let lang = CString::new(models).map_err(|_| OcrError::Model(models.into()))?;
        // Init3 copia la lista de idiomas; Drop cubre también los fallos de inicio.
        unsafe {
            let raw = api::TessBaseAPICreate();
            if raw.is_null() {
                return Err(OcrError::Failed);
            }
            let engine = Self(raw, Preprocessing::Auto);
            if api::TessBaseAPIInit3(raw, ptr::null(), lang.as_ptr()) != 0 {
                return Err(OcrError::Model(models.into()));
            }
            api::TessBaseAPISetVariable(raw, c"debug_file".as_ptr(), c"/dev/null".as_ptr());
            Ok(engine)
        }
    }

    pub fn set_preprocessing(&mut self, filter: Preprocessing) {
        self.1 = filter;
    }
}

unsafe extern "C" fn cancelled(data: *mut c_void, _words: i32) -> bool {
    // El préstamo del indicador dura hasta que termina la llamada síncrona a Recognize.
    unsafe { (*data.cast::<AtomicBool>()).load(Ordering::Relaxed) }
}

impl OcrEngine for Tesseract {
    fn recognize(
        &mut self,
        frame: &RgbImage,
        region: Option<Rect>,
        profile: Profile,
        cancel: &AtomicBool,
    ) -> Result<Document, OcrError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(OcrError::Cancelled);
        }
        let (gray, map) = prepare(frame, region, profile, self.1)?;
        if cancel.load(Ordering::Relaxed) {
            return Err(OcrError::Cancelled);
        }
        let (w, h) = (gray.width() as i32, gray.height() as i32);
        let mode = if profile == Profile::Code {
            api::TessPageSegMode_PSM_SINGLE_BLOCK
        } else if h < 90 && w > h * 4 {
            api::TessPageSegMode_PSM_SINGLE_LINE
        } else if profile == Profile::Fast {
            api::TessPageSegMode_PSM_SPARSE_TEXT
        } else {
            api::TessPageSegMode_PSM_AUTO
        };
        let start = Instant::now();
        // El búfer L8 es contiguo y permanece vivo durante el OCR. Clear invalida
        // los iteradores, por lo que se ejecuta solo después de extraer los datos.
        let result = unsafe {
            let monitor = api::TessMonitorCreate();
            if monitor.is_null() {
                return Err(OcrError::Failed);
            }
            api::TessMonitorSetCancelThis(monitor, ptr::from_ref(cancel).cast_mut().cast());
            api::TessMonitorSetCancelFunc(monitor, Some(cancelled));
            api::TessBaseAPISetPageSegMode(self.0, mode);
            // Tesseract 5 ofrece Sauvola (2) para iluminación irregular.
            let threshold = if self.1 == Preprocessing::Adaptive {
                c"2"
            } else {
                c"0"
            };
            api::TessBaseAPISetVariable(
                self.0,
                c"thresholding_method".as_ptr(),
                threshold.as_ptr(),
            );
            let linguistic = if profile == Profile::Code { c"0" } else { c"1" };
            api::TessBaseAPISetVariable(
                self.0,
                c"tessedit_enable_dict_correction".as_ptr(),
                c"0".as_ptr(),
            );
            api::TessBaseAPISetVariable(
                self.0,
                c"tessedit_enable_bigram_correction".as_ptr(),
                linguistic.as_ptr(),
            );
            api::TessBaseAPISetVariable(
                self.0,
                c"preserve_interword_spaces".as_ptr(),
                if profile == Profile::Code { c"1" } else { c"0" }.as_ptr(),
            );
            api::TessBaseAPISetImage(self.0, gray.as_ptr(), w, h, 1, w);
            api::TessBaseAPISetSourceResolution(self.0, (96. / map.scale) as i32);
            let status = api::TessBaseAPIRecognize(self.0, monitor);
            api::TessMonitorDelete(monitor);
            let result = if cancel.load(Ordering::Relaxed) {
                Err(OcrError::Cancelled)
            } else if status != 0 {
                Err(OcrError::Failed)
            } else {
                Ok(self.extract(map, (profile != Profile::Code).then_some(frame)))
            };
            api::TessBaseAPIClear(self.0);
            api::TessBaseAPIClearAdaptiveClassifier(self.0);
            result
        };
        tracing::info!(ms = start.elapsed().as_millis(), "OCR");
        let start = Instant::now();
        let mut units = result?;
        super::glyphs::refine(&gray, map, &mut units);
        super::punctuation::refine(&gray, map, &mut units);
        let doc = Document::new(units);
        tracing::info!(us = start.elapsed().as_micros(), "índice espacial");
        Ok(doc)
    }
}

const WORD: api::TessPageIteratorLevel = api::TessPageIteratorLevel_RIL_WORD;
const SYMBOL: api::TessPageIteratorLevel = api::TessPageIteratorLevel_RIL_SYMBOL;

impl Tesseract {
    fn extract(&mut self, map: Transform, screen: Option<&RgbImage>) -> Vec<Unit> {
        let mut units = vec![];
        let mut words = vec![];
        let mut path = Path::default();
        // El iterador de página es prestado por el de resultados. Ninguno
        // sobrevive a esta lectura exclusiva del resultado de Recognize.
        unsafe {
            let it = api::TessBaseAPIGetIterator(self.0);
            if it.is_null() {
                return units;
            }
            let page = api::TessResultIteratorGetPageIterator(it);
            let mut fallback = None;
            let mut start = 0;
            let mut line = String::new();
            let mut offset = 0;
            let mut spaces = 1;
            loop {
                let begins = |level| api::TessPageIteratorIsAtBeginningOf(page, level) != 0;
                if begins(WORD) {
                    path.block += usize::from(begins(api::TessPageIteratorLevel_RIL_BLOCK));
                    path.paragraph += usize::from(begins(api::TessPageIteratorLevel_RIL_PARA));
                    if begins(api::TessPageIteratorLevel_RIL_TEXTLINE) {
                        path.line += 1;
                        line = read_text(it, api::TessPageIteratorLevel_RIL_TEXTLINE)
                            .unwrap_or_default();
                        offset = 0;
                    }
                    path.word += 1;
                    start = units.len();
                    fallback = read_unit(it, page, WORD, path, map);
                    spaces = 1;
                    // La API C no expone BlanksBefore. Alinea la palabra completa
                    // con la línea original sin dividir secuencias UTF-8.
                    if let Some(word) = &mut fallback {
                        let remaining = &line[offset..];
                        let trimmed = remaining.trim_start();
                        if trimmed.starts_with(&word.text) {
                            spaces = remaining[..remaining.len() - trimmed.len()].chars().count();
                            offset = line.len() - trimmed.len() + word.text.len();
                        }
                        word.spaces_before = spaces;
                    }
                }
                if let Some(mut unit) = read_unit(it, page, SYMBOL, path, map) {
                    if units.len() == start {
                        unit.spaces_before = spaces
                    }
                    units.push(unit)
                }
                if api::TessPageIteratorIsAtFinalElement(page, WORD, SYMBOL) != 0
                    && let Some(word) = fallback.take()
                {
                    // No dividas un grafema compuesto ni inventes límites de caracteres.
                    let bounds = word.bounds;
                    let confidence = word.confidence;
                    let mut graphemes = word.text.graphemes(true);
                    if !units[start..]
                        .iter()
                        .all(|u| graphemes.next() == Some(&u.text))
                        || graphemes.next().is_some()
                    {
                        units.truncate(start);
                        units.push(word);
                    }
                    if screen.is_some() {
                        words.push(Word {
                            range: start..units.len(),
                            bounds,
                            confidence,
                            line: path.line,
                        });
                    }
                }
                if api::TessResultIteratorNext(it, SYMBOL) == 0 {
                    break;
                }
            }
            api::TessResultIteratorDelete(it);
        }
        if let Some(frame) = screen {
            screen::clean(frame, &words, &mut units);
        }
        units
    }
}

/// El iterador debe apuntar a un resultado válido del nivel solicitado.
unsafe fn read_text(
    it: *mut api::TessResultIterator,
    level: api::TessPageIteratorLevel,
) -> Option<String> {
    // La cadena sigue siendo propiedad del llamador hasta TessDeleteText.
    unsafe {
        let raw = api::TessResultIteratorGetUTF8Text(it, level);
        if raw.is_null() {
            return None;
        }
        let text = CStr::from_ptr(raw).to_string_lossy().into_owned();
        api::TessDeleteText(raw);
        Some(text)
    }
}

/// Ambos punteros deben pertenecer a la misma página activa y posición.
unsafe fn read_unit(
    it: *mut api::TessResultIterator,
    page: *mut api::TessPageIterator,
    level: api::TessPageIteratorLevel,
    path: Path,
    map: Transform,
) -> Option<Unit> {
    let (mut l, mut t, mut r, mut b) = (0, 0, 0, 0);
    // Las cuatro salidas son enteros independientes válidos durante la llamada.
    unsafe {
        if api::TessPageIteratorBoundingBox(page, level, &mut l, &mut t, &mut r, &mut b) == 0
            || r <= l
            || b <= t
        {
            return None;
        }
        let text = read_text(it, level)?;
        if text.trim().is_empty() {
            return None;
        }
        let bounds = map.map(Rect::between((l as f64, t as f64), (r as f64, b as f64)));
        Some(Unit {
            path,
            bounds,
            text,
            confidence: api::TessResultIteratorConfidence(it, level),
            spaces_before: 1,
        })
    }
}
