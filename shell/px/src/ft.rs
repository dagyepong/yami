// Хинтинг обычных (не пиксельных) шрифтов через системный FreeType (libfreetype.so.6, dlopen):
// ab_glyph рисует контур как есть, и на 13–14 px вертикальные штрихи ложатся на два серых
// столбца, а верх строчных — на полупрозрачный ряд: текст «мылится». Автохинтер FreeType прижимает
// к целым пикселям высоты строчных и прописных, базовую линию и сами штрихи. Своего крейта нет:
// FreeType стоит везде, где есть fontconfig (он от него зависит).
// Нет библиотеки — шрифт рисуется по-старому, через ab_glyph.

use crate::font::Glyph;
use std::ffi::{c_char, c_int, c_long, c_short, c_uint, c_ulong, c_ushort, c_void};
use std::sync::{Mutex, OnceLock};

type P = *mut c_void;

// префиксы структур из freetype.h (ABI FreeType 2 не меняется с 2.0): поля после нужных не описаны,
// структуры только читаются по указателю FreeType, сами не создаются
#[repr(C)]
struct Generic {
    data: P,
    finalizer: P,
}

#[repr(C)]
struct FaceRec {
    num_faces: c_long,
    face_index: c_long,
    face_flags: c_long,
    style_flags: c_long,
    num_glyphs: c_long,
    family_name: *mut c_char,
    style_name: *mut c_char,
    num_fixed_sizes: c_int,
    available_sizes: P,
    num_charmaps: c_int,
    charmaps: P,
    generic: Generic,
    bbox: [c_long; 4],
    units_per_em: c_ushort,
    ascender: c_short,
    descender: c_short,
    height: c_short,
    max_advance_width: c_short,
    max_advance_height: c_short,
    underline_position: c_short,
    underline_thickness: c_short,
    glyph: *mut SlotRec,
    size: *mut SizeRec,
}

#[repr(C)]
struct SizeMetrics {
    x_ppem: c_ushort,
    y_ppem: c_ushort,
    x_scale: c_long,
    y_scale: c_long,
    ascender: c_long,
    descender: c_long,
    height: c_long,
    max_advance: c_long,
}

#[repr(C)]
struct SizeRec {
    face: P,
    generic: Generic,
    metrics: SizeMetrics,
}

#[repr(C)]
struct Bitmap {
    rows: c_uint,
    width: c_uint,
    pitch: c_int,
    buffer: *mut u8,
    num_grays: c_ushort,
    pixel_mode: u8,
    palette_mode: u8,
    palette: P,
}

#[repr(C)]
struct SlotRec {
    library: P,
    face: P,
    next: P,
    glyph_index: c_uint,
    generic: Generic,
    metrics: [c_long; 8],
    linear_hori_advance: c_long,
    linear_vert_advance: c_long,
    advance: [c_long; 2],
    format: c_uint,
    bitmap: Bitmap,
    bitmap_left: c_int,
    bitmap_top: c_int,
}

struct Lib {
    lib: P,
    new_memory_face: unsafe extern "C" fn(P, *const u8, c_long, c_long, *mut *mut FaceRec) -> c_int,
    set_char_size: unsafe extern "C" fn(*mut FaceRec, c_long, c_long, c_uint, c_uint) -> c_int,
    get_char_index: unsafe extern "C" fn(*mut FaceRec, c_ulong) -> c_uint,
    load_glyph: unsafe extern "C" fn(*mut FaceRec, c_uint, i32) -> c_int,
}

// SAFETY: все вызовы FreeType идут под одним замком (`LOCK`): библиотека и её лица не
// потокобезопасны, но и не привязаны к нити
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

static LOCK: Mutex<()> = Mutex::new(());

const LOAD_RENDER: i32 = 1 << 2;
const LOAD_NO_BITMAP: i32 = 1 << 3;
/// FT_LOAD_FORCE_AUTOHINT с обычной целью: автохинтер прижимает к пикселям и высоты, и вертикальные
/// штрихи (у лёгкого — только высоты, штрих так и остаётся двумя серыми столбцами; байткод шрифта
/// FreeType 2.7+ по горизонтали не слушает). Проверено на Noto, Open Sans, Cantarell, DejaVu
const HINT: i32 = 1 << 5;
const PIXEL_MODE_GRAY: u8 = 2;

fn lib() -> Option<&'static Lib> {
    static L: OnceLock<Option<Lib>> = OnceLock::new();
    L.get_or_init(|| {
        if std::env::var_os("YAMI_NO_FREETYPE").is_some() {
            return None;
        }
        let h = ["libfreetype.so.6\0", "libfreetype.so\0"].iter().find_map(|n| {
            // SAFETY: обычный dlopen системной библиотеки, имя с нулём на конце
            let h = unsafe { libc::dlopen(n.as_ptr().cast(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            (!h.is_null()).then_some(h)
        })?;
        let sym = |name: &str| -> Option<P> {
            // SAFETY: имя с нулём на конце, h — открытая библиотека
            let p = unsafe { libc::dlsym(h, name.as_ptr().cast()) };
            (!p.is_null()).then_some(p)
        };
        let load = || -> Option<Lib> {
            // SAFETY: типы — из freetype.h для этих символов
            unsafe {
                let init: unsafe extern "C" fn(*mut P) -> c_int = std::mem::transmute(sym("FT_Init_FreeType\0")?);
                let l = Lib {
                    lib: std::ptr::null_mut(),
                    new_memory_face: std::mem::transmute::<P, unsafe extern "C" fn(P, *const u8, c_long, c_long, *mut *mut FaceRec) -> c_int>(sym("FT_New_Memory_Face\0")?),
                    set_char_size: std::mem::transmute::<P, unsafe extern "C" fn(*mut FaceRec, c_long, c_long, c_uint, c_uint) -> c_int>(sym("FT_Set_Char_Size\0")?),
                    get_char_index: std::mem::transmute::<P, unsafe extern "C" fn(*mut FaceRec, c_ulong) -> c_uint>(sym("FT_Get_Char_Index\0")?),
                    load_glyph: std::mem::transmute::<P, unsafe extern "C" fn(*mut FaceRec, c_uint, i32) -> c_int>(sym("FT_Load_Glyph\0")?),
                };
                let mut lib: P = std::ptr::null_mut();
                if init(&mut lib) != 0 || lib.is_null() {
                    return None;
                }
                Some(Lib { lib, ..l })
            }
        };
        let res = load();
        if res.is_none() {
            // SAFETY: библиотека не используется, закрываем дескриптор
            unsafe { libc::dlclose(h) };
        }
        res
    })
    .as_ref()
}

/// лицо шрифта во FreeType; данные — отображённый файл, живущий до конца процесса (font.rs `load`)
pub struct Face {
    face: *mut FaceRec,
    /// текущий кегль в 1/64 px: ставится заново, только когда меняется
    size: std::sync::atomic::AtomicI64,
}

/// лица на всю жизнь процесса, по файлу и номеру: смена шрифта туда-обратно не плодит новых
static FACES: Mutex<Vec<(String, u32, &'static Face)>> = Mutex::new(Vec::new());

/// лицо файла (уже отображённого в память); None — FreeType нет или файл ему не по зубам
pub fn face(file: &str, data: &'static [u8], index: u32) -> Option<&'static Face> {
    let mut faces = FACES.lock().ok()?;
    if let Some(f) = faces.iter().find(|(f, i, _)| f == file && *i == index) {
        return Some(f.2);
    }
    let f: &'static Face = Box::leak(Box::new(Face::new(data, index)?));
    faces.push((file.to_string(), index, f));
    Some(f)
}

// SAFETY: лицо трогается только под `LOCK` (см. Lib)
unsafe impl Send for Face {}
unsafe impl Sync for Face {}

impl Face {
    /// index — как у fontconfig: номер в коллекции и, в старших 16 битах, именованный вариант
    fn new(data: &'static [u8], index: u32) -> Option<Face> {
        let len = c_long::try_from(data.len()).ok()?;
        let idx = (u64::from(index) <= c_long::MAX as u64).then_some(index as c_long)?;
        let l = lib()?;
        let _g = LOCK.lock().ok()?;
        let mut f: *mut FaceRec = std::ptr::null_mut();
        // SAFETY: данные живут до конца процесса и не меняются; f заполняет FreeType
        let e = unsafe { (l.new_memory_face)(l.lib, data.as_ptr(), len, idx, &mut f) };
        (e == 0 && !f.is_null()).then(|| Face { face: f, size: std::sync::atomic::AtomicI64::new(0) })
    }

    /// кегль em в пикселях; вызывается под замком
    fn set(&self, l: &Lib, em: f32) -> bool {
        let s = (em * 64.0).round().max(64.0) as c_long;
        if self.size.load(std::sync::atomic::Ordering::Relaxed) == s as i64 {
            return true;
        }
        // SAFETY: лицо живое, под замком
        let ok = unsafe { (l.set_char_size)(self.face, 0, s, 72, 72) } == 0;
        if ok {
            self.size.store(s as i64, std::sync::atomic::Ordering::Relaxed);
        }
        ok
    }

    /// подъём и спуск строки (px, уже прижатые к сетке) для кегля em
    pub fn metrics(&self, em: f32) -> Option<(i32, i32)> {
        let l = lib()?;
        let _g = LOCK.lock().ok()?;
        if !self.set(l, em) {
            return None;
        }
        // SAFETY: size заполнен после set_char_size; проверяем указатель перед разыменованием
        let sz = unsafe { (*self.face).size };
        if sz.is_null() {
            return None;
        }
        let m = unsafe { &(*sz).metrics };
        let asc = (m.ascender.saturating_add(32) >> 6).clamp(i32::MIN as c_long, i32::MAX as c_long) as i32;
        let desc = (m.descender.saturating_neg().saturating_add(32) >> 6).clamp(i32::MIN as c_long, i32::MAX as c_long) as i32;
        Some((asc, desc))
    }

    /// знак с хинтингом: покрытие 0…255, смещения от точки на базовой линии (верх — вверх отрицательный)
    pub fn glyph(&self, em: f32, ch: char) -> Option<Glyph> {
        let l = lib()?;
        let _g = LOCK.lock().ok()?;
        if !self.set(l, em) {
            return None;
        }
        // SAFETY: лицо живое, под замком; slot и bitmap читаются сразу после загрузки
        unsafe {
            let gi = (l.get_char_index)(self.face, ch as c_ulong);
            if gi == 0 || (l.load_glyph)(self.face, gi, LOAD_RENDER | LOAD_NO_BITMAP | HINT) != 0 {
                return None;
            }
            let sp = (*self.face).glyph;
            if sp.is_null() {
                return None;
            }
            let s = &*sp;
            let adv = (s.advance[0].saturating_add(32) >> 6).clamp(i32::MIN as c_long, i32::MAX as c_long) as i32;
            let b = &s.bitmap;
            let (w, h) = (b.width as usize, b.rows as usize);
            if b.pixel_mode == PIXEL_MODE_GRAY && w > 0 && h > 0 {
                if let (Ok(wi), Ok(hi), Some(cov)) = (i32::try_from(w), i32::try_from(h), copy_bitmap(b.buffer, w, h, b.pitch)) {
                    return Some(Glyph { w: wi, h: hi, left: s.bitmap_left, top: s.bitmap_top.saturating_neg(), adv, cov });
                }
            }
            Some(Glyph { w: 0, h: 0, left: 0, top: 0, adv, cov: vec![] })
        }
    }

    /// ширина знака (px, после хинтинга)
    pub fn advance(&self, em: f32, ch: char) -> Option<i32> {
        let l = lib()?;
        let _g = LOCK.lock().ok()?;
        if !self.set(l, em) {
            return None;
        }
        // SAFETY: как в glyph, без растра
        unsafe {
            let gi = (l.get_char_index)(self.face, ch as c_ulong);
            if gi == 0 || (l.load_glyph)(self.face, gi, LOAD_NO_BITMAP | HINT) != 0 {
                return None;
            }
            let sp = (*self.face).glyph;
            if sp.is_null() {
                return None;
            }
            Some((((*sp).advance[0].saturating_add(32) >> 6).clamp(i32::MIN as c_long, i32::MAX as c_long)) as i32)
        }
    }
}

/// копия растра FT_Bitmap в плотный буфер сверху вниз; при отрицательном pitch у FreeType
/// buffer указывает на нижнюю строку (младший адрес), а не на верхнюю
unsafe fn copy_bitmap(buf: *const u8, w: usize, h: usize, pitch: i32) -> Option<Vec<u8>> {
    const MAX_DIM: usize = 4096;
    let stride = pitch.unsigned_abs() as usize;
    if buf.is_null() || w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM || stride < w || stride > MAX_DIM * 4 {
        return None;
    }
    let span = h.checked_mul(stride)?;
    if span > isize::MAX as usize {
        return None;
    }
    let total = w.checked_mul(h)?;
    let mut cov = vec![0u8; total];
    for y in 0..h {
        let src_row = if pitch >= 0 { y } else { h - 1 - y };
        let row = buf.add(src_row * stride);
        std::ptr::copy_nonoverlapping(row, cov.as_mut_ptr().add(y * w), w);
    }
    Some(cov)
}

#[cfg(test)]
mod tests {
    use super::copy_bitmap;

    #[test]
    fn copy_bitmap_handles_positive_and_negative_pitch() {
        // 2×2 с шагом 3 байта (1 байт выравнивания)
        let raw = [10u8, 20, 99, 30, 40, 88];
        let top_down = unsafe { copy_bitmap(raw.as_ptr(), 2, 2, 3) }.unwrap();
        assert_eq!(top_down, vec![10, 20, 30, 40]);

        // отрицательный pitch: в буфере строки лежат снизу вверх от buffer[0]
        let bottom_up = unsafe { copy_bitmap(raw.as_ptr(), 2, 2, -3) }.unwrap();
        assert_eq!(bottom_up, vec![30, 40, 10, 20]);

        // шаг меньше ширины, нулевые или гигантские размеры — безопасно None
        assert!(unsafe { copy_bitmap(raw.as_ptr(), 4, 2, 3) }.is_none());
        assert!(unsafe { copy_bitmap(std::ptr::null(), 2, 2, 2) }.is_none());
        assert!(unsafe { copy_bitmap(raw.as_ptr(), 5000, 2, 5000) }.is_none());
    }
}
