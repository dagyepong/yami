// Немедленный UI: каждый кадр рисуем заново и записываем зоны (прямоугольник → действие).
// Клик ищет верхнюю зону под курсором и выполняет её действие; наведение — просто
// «курсор внутри прямоугольника» в момент рисования, без анимаций, а значит без мерцания.

use crate::font::{self, Face, Fonts};
use crate::gfx::{BoxStyle, Canvas, C, R};
use crate::icons::Icons;
use crate::theme::{Theme, CLEAR};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cur {
    Default,
    Pointer,
    Grab,
    Text,
    /// угол окна: тянуть — размер
    Resize,
}

#[derive(Clone, Debug)]
pub struct Zone<A> {
    pub r: R,
    pub act: A,
    pub cur: Cur,
}

/// однострочное поле ввода. Выделение — от `anchor` до курсора (Shift со стрелками, Home, End, Ctrl+A,
/// мышь): ввод заменяет выделенное, стирание убирает его, Ctrl+C/X берут его (`selected`, `cut`)
#[derive(Default, Clone)]
pub struct Field {
    pub text: String,
    pub cur: usize,
    /// второй край выделения (в символах); None — выделения нет
    anchor: Option<usize>,
}

impl Drop for Field {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl Field {
    pub fn set(&mut self, s: &str) {
        wipe(&mut self.text);
        self.text.push_str(s);
        self.cur = self.len();
        self.anchor = None;
    }
    fn len(&self) -> usize {
        self.text.chars().count()
    }
    /// выделить всё (пустое поле выделять нечего)
    pub fn select_all(&mut self) {
        self.cur = self.len();
        self.anchor = (!self.text.is_empty()).then_some(0);
    }
    /// выделение в символах: начало и конец, пустое — None
    pub fn sel(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        (a != self.cur).then(|| (a.min(self.cur), a.max(self.cur)))
    }
    /// выделенный текст (для копирования)
    pub fn selected(&self) -> Option<&str> {
        let (a, b) = self.sel()?;
        Some(&self.text[self.byte(a)..self.byte(b)])
    }
    /// вырезать выделенное (Ctrl+X): текст уходит из поля и возвращается
    pub fn cut(&mut self) -> Option<String> {
        let s = self.selected()?.to_string();
        self.take_sel();
        Some(s)
    }
    /// убрать выделенный текст; true — было что убирать
    fn take_sel(&mut self) -> bool {
        let Some((a, b)) = self.sel() else {
            self.anchor = None;
            return false;
        };
        let (ba, bb) = (self.byte(a), self.byte(b));
        self.text.replace_range(ba..bb, "");
        self.cur = a;
        self.anchor = None;
        true
    }
    fn byte(&self, ci: usize) -> usize {
        self.text.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(self.text.len())
    }
    pub fn insert(&mut self, s: &str) {
        self.take_sel();
        let b = self.byte(self.cur);
        let add_bytes: usize = s.chars().filter(|c| !c.is_control()).map(char::len_utf8).sum();
        if add_bytes == 0 {
            return;
        }
        // при росте буфера затираем старую аллокацию, чтобы префиксы пароля не оставались в куче
        if self.text.len() + add_bytes > self.text.capacity() {
            let new_cap = (self.text.len() + add_bytes).max(self.text.capacity().saturating_mul(2)).max(64);
            let mut next = String::with_capacity(new_cap);
            next.push_str(&self.text[..b]);
            for c in s.chars().filter(|c| !c.is_control()) {
                next.push(c);
            }
            next.push_str(&self.text[b..]);
            wipe(&mut self.text);
            self.text = next;
        } else {
            let mut pos = b;
            for c in s.chars().filter(|c| !c.is_control()) {
                let mut buf = [0u8; 4];
                let enc = c.encode_utf8(&mut buf);
                self.text.insert_str(pos, enc);
                pos += enc.len();
            }
        }
        self.cur += s.chars().filter(|c| !c.is_control()).count();
    }
    pub fn backspace(&mut self, word: bool) {
        if self.take_sel() || self.cur == 0 {
            return;
        }
        let total = self.len();
        let cur = self.cur.min(total);
        if cur == 0 {
            self.cur = 0;
            return;
        }
        let mut from = cur - 1;
        if word {
            let b_cur = self.byte(cur);
            let before = &self.text[..b_cur];
            let mut it = before.chars().rev();
            let mut skipped = 0usize;
            while let Some(c) = it.next() {
                if c == ' ' {
                    skipped += 1;
                } else {
                    skipped += 1;
                    for c2 in it {
                        if c2 == ' ' {
                            break;
                        }
                        skipped += 1;
                    }
                    break;
                }
            }
            from = cur.saturating_sub(skipped);
        }
        let (a, b) = (self.byte(from), self.byte(cur));
        self.text.replace_range(a..b, "");
        self.cur = from;
    }
    pub fn delete(&mut self) {
        if self.take_sel() {
            return;
        }
        if self.cur < self.len() {
            let (a, b) = (self.byte(self.cur), self.byte(self.cur + 1));
            self.text.replace_range(a..b, "");
        }
    }
    /// курсор в позицию ci; extend — выделение тянется от прежнего места (Shift, мышь с зажатой кнопкой)
    pub fn place(&mut self, ci: usize, extend: bool) {
        let ci = ci.min(self.len());
        if extend {
            self.anchor.get_or_insert(self.cur);
        } else {
            self.anchor = None;
        }
        self.cur = ci;
    }
    pub fn left(&mut self) {
        // как в любом поле: стрелка снимает выделение и встаёт к его левому краю
        if let Some((a, _)) = self.sel() {
            self.place(a, false);
            return;
        }
        self.place(self.cur.saturating_sub(1), false);
    }
    pub fn right(&mut self) {
        if let Some((_, b)) = self.sel() {
            self.place(b, false);
            return;
        }
        self.place(self.cur + 1, false);
    }
    pub fn home(&mut self) {
        self.place(0, false);
    }
    pub fn end(&mut self) {
        self.place(self.len(), false);
    }
    /// Shift+стрелка, Shift+Home, Shift+End: выделение растёт от того места, где оно началось
    pub fn select_left(&mut self) {
        self.place(self.cur.saturating_sub(1), true);
    }
    pub fn select_right(&mut self) {
        self.place(self.cur + 1, true);
    }
    pub fn select_home(&mut self) {
        self.place(0, true);
    }
    pub fn select_end(&mut self) {
        self.place(self.len(), true);
    }
    /// слово под символом ci (двойной щелчок): буквы, цифры и всё, кроме пробела и разделителей пути
    pub fn select_word(&mut self, ci: usize) {
        let stop = |c: char| c.is_whitespace() || "/\\.,;:=".contains(c);
        let total = self.len();
        let ci = ci.min(total);
        let b_ci = self.byte(ci);
        let mut a = ci;
        for c in self.text[..b_ci].chars().rev() {
            if stop(c) {
                break;
            }
            a -= 1;
        }
        let mut b = ci;
        for c in self.text[b_ci..].chars() {
            if stop(c) {
                break;
            }
            b += 1;
        }
        if a == b {
            return;
        }
        self.anchor = Some(a);
        self.cur = b;
    }
    pub fn clear(&mut self) {
        self.text.clear();
        self.cur = 0;
        self.anchor = None;
    }

    /// стереть (пароль): байты затираются нулями, а не просто отпускаются
    pub fn wipe(&mut self) {
        wipe(&mut self.text);
        self.cur = 0;
        self.anchor = None;
    }

    /// сдвиг текста поля с внутренней шириной w: прокрутка держит курсор на виду (как его рисует field)
    pub fn shift(&self, fonts: &mut font::Fonts, face: font::Face, w: i32) -> i32 {
        let before: String = self.text.chars().take(self.cur).collect();
        (fonts.width(face, &before) - (w - 10)).max(0)
    }

    /// какой символ под точкой x поля, текст которого начинается в x0 (с учётом прокрутки): ближайшая
    /// граница между буквами
    pub fn char_at(&self, fonts: &mut font::Fonts, face: font::Face, x0: i32, x: i32) -> usize {
        let mut prev = 0;
        let mut acc = String::new();
        for (i, c) in self.text.chars().enumerate() {
            acc.push(c);
            let w = fonts.width(face, &acc);
            if x - x0 < (prev + w) / 2 {
                return i;
            }
            prev = w;
        }
        self.len()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Plain,
    Primary,
    Danger,
    Ghost,
}

pub struct Ui<'a, 'b, A> {
    pub cv: Canvas<'b>,
    pub f: &'a mut Fonts,
    pub ic: &'a mut Icons,
    pub t: Theme,
    pub zones: Vec<Zone<A>>,
    pub ptr: Option<(f64, f64)>,
    pub down: bool,
    /// нужен ещё кадр (идёт анимация)
    pub anim: bool,
    /// мигание курсора ввода
    pub blink: bool,
    /// перевод надписей приложения (у каждого своя таблица)
    pub tr: fn(&str) -> &str,
}

/// действие зоны: каждое приложение со своим набором; `block` глушит клики по фону рамки
pub trait Action: Clone {
    fn block() -> Self;
}

impl<'a, 'b, A: Action> Ui<'a, 'b, A> {
    pub fn hover(&self, r: R) -> bool {
        let r = R::new(r.x + self.cv.ox, r.y + self.cv.oy, r.w, r.h);
        self.ptr.map(|(x, y)| r.contains(x, y)).unwrap_or(false)
    }
    /// зона щелчка; её часть за обрезкой холста не ловит ничего: строка, прокрученная под шапку
    /// списка, не перехватывает щелчки шапки
    pub fn zone(&mut self, r: R, act: A, cur: Cur) {
        self.cv.reach = self.cv.reach.max(r.y + r.h);
        let r = R::new(r.x + self.cv.ox, r.y + self.cv.oy, r.w, r.h).inter(&self.cv.clip_rect());
        if r.w > 0 && r.h > 0 {
            self.zones.push(Zone { r, act, cur });
        }
    }

    pub fn text(&mut self, face: Face, x: i32, y: i32, s: &str, c: C) -> i32 {
        let s = (self.tr)(s);
        self.cv.text(self.f, face, x, y, s, c)
    }
    pub fn text_in(&mut self, face: Face, r: R, s: &str, c: C) -> i32 {
        let s = (self.tr)(s);
        self.cv.text_in(self.f, face, r, s, c)
    }
    pub fn text_center(&mut self, face: Face, r: R, s: &str, c: C) -> i32 {
        let s = (self.tr)(s);
        self.cv.text_center(self.f, face, r, s, c)
    }
    pub fn text_right(&mut self, face: Face, r: R, s: &str, c: C) -> i32 {
        let s = (self.tr)(s);
        self.cv.text_right(self.f, face, r, s, c)
    }
    pub fn wrap(&mut self, face: Face, r: R, s: &str, c: C, lines: usize) -> i32 {
        let s = (self.tr)(s);
        self.cv.text_wrap(self.f, face, r, s, c, lines)
    }
    pub fn w(&mut self, face: Face, s: &str) -> i32 {
        let s = (self.tr)(s);
        self.f.width(face, s)
    }

    pub fn app_icon(&mut self, name: &str, x: i32, y: i32, size: i32, k: f32) {
        if let Some(img) = self.ic.app(name, size) {
            self.cv.image(&img, x, y, k);
        }
    }

    /// кнопка с фаской (px.rs Button): светлая грань сверху-слева, тёмная снизу-справа,
    /// жёсткая тень; при нажатии вдавливается на пиксель
    #[allow(clippy::too_many_arguments)]
    pub fn button(&mut self, r: R, text: &str, icon: &str, tone: Tone, selected: bool, enabled: bool, act: A) -> bool {
        let t = self.t;
        let hov = enabled && self.hover(r);
        let down = hov && self.down;
        let h = if hov { 1.0 } else { 0.0 };
        let mut base = match tone {
            Tone::Primary => t.red,
            Tone::Danger => t.blood,
            Tone::Ghost => CLEAR,
            Tone::Plain => t.surface,
        };
        if selected {
            base = t.blood;
        }
        if !enabled {
            base = base.lerp(t.surface, 0.7);
        }
        let fill = if tone == Tone::Ghost && !selected {
            t.selection.alpha(0.6 * h)
        } else if tone == Tone::Primary && !selected {
            base.lerp(t.ember, h * 0.45)
        } else {
            base.lerp(t.surface_hi, h)
        };
        // на глубоком акценте (выбранное, «опасные») — белый в обеих темах
        let on_deep = if crate::theme::lightness(fill) > 0.6 { crate::gfx::C::hex(0x0b0909) } else { crate::theme::WHITE };
        let fg = if !enabled {
            t.text_faint
        } else if tone == Tone::Ghost && !selected {
            t.text_dim.lerp(t.text_hi, h)
        } else if tone == Tone::Plain && !selected {
            t.text
        } else if tone == Tone::Primary && !selected {
            t.on_accent
        } else {
            on_deep
        };
        let d = if down { 1 } else { 0 };
        if tone != Tone::Ghost || selected || hov {
            let solid = tone != Tone::Ghost || selected;
            let outline = if tone == Tone::Plain && !selected { t.border.lerp(t.red, h) } else { CLEAR };
            let st = BoxStyle::new(fill, outline).shadow(if solid { 2 } else { 0 }).bevel(solid).pressed(down);
            self.cv.pxbox(R::new(r.x + d, r.y + d, r.w, r.h), &st);
        }
        // содержимое по центру
        let face = font::PX;
        let tw = if text.is_empty() { 0 } else { self.w(face, text) };
        // длинная надпись (другой язык) важнее значка: значок уступает ей место
        let iw = if icon.is_empty() || (tw > 0 && tw + 21 + 8 > r.w) { 0 } else { 14 };
        let gap = if tw > 0 && iw > 0 { 7 } else { 0 };
        let total = tw + iw + gap;
        let mut x = (r.x + (r.w - total) / 2).max(r.x + 4) + d;
        if iw > 0 {
            self.cv.icon(icon, x, r.y + (r.h - 14) / 2 + d, 2, fg);
            x += iw + gap;
        }
        if tw > 0 {
            let avail = r.right() - x - 4;
            self.text_in(face, R::new(x, r.y + d, avail.max(0), r.h), text, fg);
        }
        if enabled {
            self.zone(r, act, Cur::Pointer);
        }
        hov
    }

    /// маленькая кнопка-иконка без подложки
    pub fn ghost(&mut self, r: R, icon: &str, act: A) -> bool {
        self.button(r, "", icon, Tone::Ghost, false, true, act)
    }

    /// пиксельный флажок: квадрат с «лампочкой» внутри и подпись
    pub fn toggle(&mut self, r: R, text: &str, hint: &str, on: bool, act: A) {
        let t = self.t;
        let hov = self.hover(r);
        let b = R::new(r.x, r.y + 4, 16, 16);
        self.cv.pxbox(b, &BoxStyle::new(t.code_bg, if hov { t.red } else { t.border }));
        if on {
            self.cv.fill(R::new(b.x + 4, b.y + 4, 8, 8), t.ember);
        }
        self.text_in(font::PX, R::new(r.x + 26, r.y + 2, r.w - 26, 20), text, if hov { t.text_hi } else { t.text });
        if !hint.is_empty() {
            self.text_in(font::PX, R::new(r.x + 26, r.y + 22, r.w - 26, 16), hint, t.text_faint);
        }
        self.zone(r, act, Cur::Pointer);
    }

    /// ползунок из клеток: подпись, значение справа, шкала под ними
    #[allow(clippy::too_many_arguments)]
    pub fn slider(&mut self, r: R, text: &str, v: f32, vtext: &str, segments: i32, act: A) {
        let t = self.t;
        self.text_in(font::PX, R::new(r.x, r.y, r.w - 80, 20), text, t.text);
        self.text_right(font::PX, R::new(r.x, r.y, r.w, 20), vtext, t.red);
        let g = R::new(r.x, r.y + 24, r.w, 12);
        let hov = self.hover(R::new(r.x, r.y + 18, r.w, 22));
        self.cv.gauge(g, segments, v, if hov { t.ember } else { t.red }, if hov { t.surface_hi } else { t.surface.lerp(t.border, 0.3) }, 2);
        self.zone(R::new(r.x, r.y + 18, r.w, 22), act, Cur::Pointer);
    }

    /// поле ввода: тёмное, рамка, при фокусе — акцент, курсор-уголь
    pub fn field(&mut self, r: R, f: &Field, placeholder: &str, focused: bool, masked: bool, act: A) {
        let t = self.t;
        self.cv.pxbox(r, &BoxStyle::new(t.code_bg, if focused { t.red } else { t.border }));
        let inner = R::new(r.x + 10, r.y, r.w - 20, r.h);
        let face = font::PX;
        let shown: String = if masked { "■".repeat(f.text.chars().count()) } else { f.text.clone() };
        let before: String = shown.chars().take(f.cur).collect();
        // введённое — как есть, без перевода интерфейса (набранное «сон» не станет «sleep»)
        let bw = self.f.width(face, &before);
        // прокрутка: курсор всегда виден
        let shift = (bw - (inner.w - 10)).max(0);
        self.cv.push_clip(inner);
        if shown.is_empty() {
            // в фокусе подсказка начинается за курсором, иначе он закрывает её первую букву
            let off = if focused { 12 } else { 0 };
            self.text_in(face, R::new(inner.x + off, inner.y, inner.w - off, inner.h), placeholder, t.text_faint);
        } else {
            let y = inner.y + (inner.h - self.f.line(face)) / 2;
            self.cv.text(self.f, face, inner.x - shift, y, &shown, t.text);
            if let Some((a, b)) = f.sel() {
                // выделение: подложка цвета выделения и светлые буквы поверх — только под выделенным
                let xa = self.f.width(face, &shown.chars().take(a).collect::<String>());
                let mid: String = shown.chars().skip(a).take(b - a).collect();
                let xb = xa + self.f.width(face, &mid);
                self.cv.fill(R::new(inner.x - shift + xa - 1, y - 1, xb - xa + 2, self.f.line(face) + 2), t.selection);
                self.cv.text(self.f, face, inner.x - shift + xa, y, &mid, t.text_hi);
            }
        }
        if focused && self.blink {
            let lh = self.f.line(face);
            self.cv.fill(R::new(inner.x - shift + bw, r.y + (r.h - lh) / 2, 8, lh), t.ember);
        }
        self.cv.pop_clip();
        self.zone(r, act, Cur::Text);
    }

    /// шапка панели: квадрат-маркер, заголовок, справа — кнопки
    pub fn header(&mut self, r: R, icon: &str, title: &str, sub: &str) {
        let t = self.t;
        self.cv.header(&t, r);
        let mut x = r.x + 10;
        if icon.is_empty() {
            self.cv.fill(R::new(x, r.cy() - 3, 6, 6), t.red);
            x += 14;
        } else {
            self.cv.icon(icon, x, r.cy() - 7, 2, t.red);
            x += 22;
        }
        let w = self.text_in(font::PX, R::new(x, r.y, r.w - x - 40, r.h - 1), title, t.text);
        if !sub.is_empty() {
            self.text_in(font::PX, R::new(x + w + 8, r.y, r.w / 2, r.h - 1), sub, t.text_faint);
        }
    }

    /// рамка окна шелла: стекло, контур, тень
    pub fn frame(&mut self, r: R, accent: bool) {
        let t = self.t;
        self.cv.pxbox(r, &BoxStyle::new(t.glass_bg(), if accent { t.red } else { t.border }).shadow(6));
        self.zone(r, A::block(), Cur::Default);
    }
}

/// затереть байты нулями так, что компилятор не выбросит запись: память дальше никто не читает,
/// и обычная запись (write_bytes) перед освобождением — «мёртвая», её вправе убрать оптимизатор
pub fn wipe_bytes(b: &mut [u8]) {
    for p in b.iter_mut() {
        // SAFETY: p — ссылка на живой байт среза
        unsafe { std::ptr::write_volatile(p, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// затереть строку нулями (включая хвост в capacity после Backspace/clear) и очистить
pub fn wipe(s: &mut String) {
    // SAFETY: длина Vec обнуляется до записи нулей, инвариант UTF-8 не нарушается
    let v = unsafe { s.as_mut_vec() };
    v.clear();
    for b in v.spare_capacity_mut() {
        // SAFETY: b указывает на выделенный буфер Vec в пределах capacity
        unsafe { std::ptr::write_volatile(b.as_mut_ptr(), 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// текст из буфера обмена для поля ввода: не дольше секунды и не больше 64 КБ — зависшая
/// программа-владелец буфера не должна замораживать окно
pub fn paste() -> Option<String> {
    use std::io::Read;
    let mut ch = std::process::Command::new("wl-paste").args(["-n", "-t", "text"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().ok()?;
    let mut out = ch.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = (&mut out).take(64 * 1024).read_to_end(&mut b);
        if tx.send(b).is_err() {
            // приёмник уже ушёл по таймауту: буфер освобождается здесь
        }
    });
    let r = rx.recv_timeout(std::time::Duration::from_secs(1)).ok();
    let _ = ch.kill();
    let _ = ch.wait();
    r.map(|mut b| {
        let mut cow = String::from_utf8_lossy(&b);
        let out = cow.replace(['\n', '\r'], " ");
        if let std::borrow::Cow::Owned(ref mut owned) = cow {
            wipe(owned);
        }
        wipe_bytes(&mut b);
        out
    })
}

#[cfg(test)]
mod tests {
    use super::Field;

    fn f(s: &str) -> Field {
        let mut f = Field::default();
        f.set(s);
        f
    }

    /// выделение Shift-ом, Ctrl+A и словом; ввод и стирание заменяют выделенное; Ctrl+X забирает его
    #[test]
    fn selection() {
        let mut a = f("~/Видео/кот.mp4");
        assert_eq!(a.selected(), None);
        a.select_left();
        a.select_left();
        a.select_left();
        assert_eq!(a.selected(), Some("mp4"));
        a.insert("mkv");
        assert_eq!(a.text, "~/Видео/кот.mkv");
        a.select_all();
        assert_eq!(a.selected(), Some("~/Видео/кот.mkv"));
        a.left();
        assert_eq!((a.cur, a.selected()), (0, None));
        a.select_word(4);
        assert_eq!(a.selected(), Some("Видео"));
        assert_eq!(a.cut().as_deref(), Some("Видео"));
        assert_eq!(a.text, "~//кот.mkv");
        a.select_end();
        a.backspace(false);
        assert_eq!(a.text, "~/");
        // выделение тянется от места, где началось, в обе стороны
        let mut b = f("abcdef");
        b.place(3, false);
        b.select_right();
        b.select_home();
        assert_eq!(b.selected(), Some("abc"));
        b.right();
        assert_eq!((b.cur, b.selected()), (3, None));
        b.select_all();
        b.delete();
        assert_eq!(b.text, "");
        b.select_all();
        assert_eq!(b.sel(), None);
    }

    #[test]
    fn wipe_zeros_spare_capacity() {
        let mut s = String::from("super-secret-password");
        let cap = s.capacity();
        s.truncate(5);
        super::wipe(&mut s);
        assert!(s.is_empty());
        // SAFETY: проверка через Vec::spare_capacity_mut (корректный provenance на 0..cap)
        let v = unsafe { s.as_mut_vec() };
        assert_eq!(v.spare_capacity_mut().len(), cap);
        assert!(v.spare_capacity_mut().iter().all(|b| unsafe { b.assume_init() } == 0));
    }
}
