// Экран блокировки (ext-session-lock): лицо экрана входа (yami_px::face: обои под вуалью, часы,
// дата), поле пароля. Ошибка — поле вздрагивает ступенями. Остальные
// мониторы — только часы.

use crate::app::{App, State};
use crate::font::PX;
use crate::gfx::BoxStyle;
use std::time::Instant;
use crate::app::*;
use crate::gfx::{Canvas, R};
use crate::ui::{Act, Cur, Ui};

use smithay_client_toolkit::{
    seat::keyboard::{KeyEvent, Keysym},
    shm::slot::SlotPool,
};
use wayland_client::protocol::wl_shm;


pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32, main: bool) {
    let t = ui.t;
    // то же лицо, что у экрана входа (yami-greet): обои под вуалью, часы, дата, 闇
    yami_px::face::backdrop(ui, st.wall.as_deref(), w, h);
    let dy = yami_px::face::clock(ui, w, h) - 30;
    yami_px::face::kanji(ui, w, h);
    if !main {
        return;
    }
    // поле пароля
    let fw = 380;
    let mut fx = (w - fw) / 2;
    if let Some(s) = st.lock_shake {
        let e = s.elapsed().as_millis() as i32;
        if e < 420 {
            fx += [8, -8, 6, -6, 4, -4, 0][(e / 60) as usize % 7];
            ui.anim = true;
        }
    }
    let fy = dy + 70;
    let user = std::env::var("USER").unwrap_or_default();
    ui.cv.icon("lock", fx, fy - 26, 2, t.red);
    ui.text_in(PX, R::new(fx + 22, fy - 30, fw - 22, 20), &user, t.text);
    let fr = R::new(fx, fy, fw, 36);
    ui.cv.pxbox(R::new(fr.x - 6, fr.y - 6, fr.w + 12, fr.h + 12), &BoxStyle::new(t.glass_panel(), t.border).shadow(4));
    ui.field(fr, &st.lock_field, "пароль", true, true, Act::LockField);
    let status = if !st.lock_status.is_empty() {
        st.lock_status.clone()
    } else if st.lock_fails > 0 {
        crate::tf!("неверно ×{}", "wrong ×{}", "incorreta ×{}", st.lock_fails)
    } else {
        "enter — войти".to_string()
    };
    let sc = if st.lock_fails > 0 && st.lock_status.is_empty() { t.ember } else { t.text_faint };
    ui.text_center(PX, R::new(fx, fy + 48, fw, 20), &status, sc);
    ui.zone(R::new(0, 0, w, h), Act::Block, Cur::Default);
    ui.zone(fr, Act::LockField, Cur::Text);
}

/// метка «экран заперт» для других программ сеанса: yami-agents не подключает под ней чужие флешки.
/// Внутри — ключ сеанса (сокет niri с его pid, подпись Hyprland): по нему шелл после перезапуска узнаёт свой же замок
pub fn flag(on: bool) {
    let Some(d) = std::env::var_os("XDG_RUNTIME_DIR") else { return };
    let p = std::path::PathBuf::from(d).join("yami-locked");
    if on {
        let key = crate::comp::session_key();
        let body = if key.is_empty() { format!("pid:{}", std::process::id()) } else { key };
        let _ = std::fs::write(p, body);
    } else {
        let _ = std::fs::remove_file(p);
    }
}

/// шелл перезапустился (обновление, msg restart) или упал, пока экран был заперт: niri держит сеанс
/// запертым, но поверхностей замка больше нет, и отпереть нечем. Метка того же niri — запереть снова
pub fn was_locked() -> bool {
    let Some(d) = yami_px::paths::runtime_dir() else { return false };
    let Ok(s) = std::fs::read_to_string(d.join("yami-locked")) else { return false };
    let s = s.trim();
    let key = crate::comp::session_key();
    if key.is_empty() {
        // композитор без IPC-ключа (wlroots): после msg restart PID остаётся тем же
        return s == format!("pid:{}", std::process::id());
    }
    // пустая — от шелла до 3.0: тогда верим ей (обновление под замком тоже должно запереть снова)
    s.is_empty() || s == key
}

impl App {
    pub fn lock_key(&mut self, e: &KeyEvent) {
        if self.st.lock_status == "проверяю…" {
            return;
        }
        match e.keysym {
            Keysym::Return | Keysym::KP_Enter => {
                if self.st.lock_field.text.is_empty() {
                    return;
                }
                let mut pass = self.st.lock_field.text.clone();
                self.st.lock_field.wipe();
                self.st.lock_status = "проверяю…".into();
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let ok = crate::pam::check(&pass);
                    yami_px::ui::wipe(&mut pass);
                    let _ = tx.send(crate::app::Msg::Pam(ok));
                });
            }
            Keysym::Escape => self.st.lock_field.wipe(),
            _ => {
                let mods = self.mods;
                App::edit_secret(&mut self.st.lock_field, e, &mods);
            }
        }
        for l in self.lock_surfs.iter_mut() {
            l.dirty = true;
        }
    }

    pub fn on_pam(&mut self, ok: bool) {
        self.st.lock_status.clear();
        if ok {
            self.st.lock_fails = 0;
            self.unlock();
            self.sync_widgets();
            self.sync_titles();
            self.sync_dock();
        } else {
            self.st.lock_fails += 1;
            self.st.lock_field.wipe();
            self.st.lock_shake = Some(Instant::now());
            for l in self.lock_surfs.iter_mut() {
                l.dirty = true;
            }
        }
    }
}

impl App {
    // ── блокировка ──────────────────────────────────────────────────────────
    pub fn lock_now(&mut self) {
        if self.lock.is_some() || self.st.locked {
            return;
        }
        self.close_all();
        self.st.locked = true;
        flag(true);
        // первый кадр — на копии обоев, полная догонит
        self.wall_need();
        self.st.lock_field.wipe();
        self.st.lock_status.clear();
        match self.lock_state.lock(&self.qh) {
            Ok(l) => {
                self.lock = Some(l);
                self.sync_lock_surfs();
            }
            Err(_) => {
                self.st.locked = false;
                flag(false);
            }
        }
    }

    /// экран блокировки на каждом мониторе, и на подключённом уже под блокировкой. Номера
    /// поверхностей — индексы в lock_surfs, поэтому ушедшие мониторы не вынимаются до разблокировки
    pub(crate) fn sync_lock_surfs(&mut self) {
        let Some(l) = self.lock.as_ref() else { return };
        for o in self.outputs.outputs().collect::<Vec<_>>() {
            if self.lock_surfs.iter().any(|ls| ls.wl == o) || self.lock_surfs.len() >= 64 {
                continue;
            }
            let name = self.outputs.info(&o).and_then(|i| i.name.clone()).unwrap_or_default();
            let surface = self.compositor.create_surface(&self.qh);
            let sid = LOCK_BASE + self.lock_surfs.len() as u32;
            let frac = self.frac_mgr.as_ref().map(|m| m.get_fractional_scale(&surface, &self.qh, sid));
            let vp = self.viewporter.as_ref().map(|v| v.get_viewport(&surface, &self.qh, ()));
            let ls = l.create_lock_surface(surface, &o, &self.qh);
            self.lock_surfs.push(LockSurf { s: ls, wl: o, output: name, w: 0, h: 0, pool: None, zones: vec![], dirty: false, scale: 1.0, frac, vp });
        }
    }
    pub fn unlock(&mut self) {
        if let Some(l) = self.lock.take() {
            l.unlock();
        }
        self.drop_lock_surfs();
        self.st.locked = false;
        crate::lock::flag(false);
        self.st.lock_field.wipe();
        let _ = self.conn.roundtrip();
        self.dirty_all();
    }

    /// поверхности блокировки — со своими масштабом и viewport
    pub(crate) fn drop_lock_surfs(&mut self) {
        for l in self.lock_surfs.drain(..) {
            if let Some(f) = l.frac {
                f.destroy();
            }
            if let Some(v) = l.vp {
                v.destroy();
            }
        }
    }

    pub(crate) fn draw_lock(&mut self, i: usize) {
        let focus = self.focus_out();
        let has_focus = self.lock_surfs.iter().any(|l| l.output == focus && self.outputs.outputs().any(|o| o == l.wl));
        let first_live = self.lock_surfs.iter().position(|l| self.outputs.outputs().any(|o| o == l.wl)).unwrap_or(0);
        let main = self.lock_surfs.len() == 1 || (has_focus && self.lock_surfs[i].output == focus) || (!has_focus && i == first_live);
        let ls = &mut self.lock_surfs[i];
        ls.dirty = false;
        let (w, h) = (ls.w, ls.h);
        if w <= 0 || h <= 0 {
            return;
        }
        let (pw, ph) = if ls.vp.is_none() || ls.scale == 1.0 { (w, h) } else { crate::gfx::phys(w, h, ls.scale) };
        if pw <= 0 || ph <= 0 {
            return;
        }
        let up = (pw, ph) != (w, h);
        let Some(need) = (pw as usize).checked_mul(ph as usize).and_then(|n| n.checked_mul(4)) else { return };
        if ls.pool.as_ref().map(|p| p.len() < need).unwrap_or(true) {
            let Some(cap) = need.checked_mul(2) else { return };
            ls.pool = SlotPool::new(cap, &self.shm).ok();
        }
        let Some(pool) = ls.pool.as_mut() else { return };
        let Some(stride) = pw.checked_mul(4) else { return };
        let Ok((buffer, bytes)) = pool.create_buffer(pw, ph, stride, wl_shm::Format::Argb8888) else { return };
        if bytes.as_ptr().align_offset(std::mem::align_of::<u32>()) != 0 {
            return;
        }
        let (out_ptr, out_len) = (bytes.as_mut_ptr() as *mut u32, bytes.len() / 4);
        let Some(log_len) = (w as usize).checked_mul(h as usize) else { return };
        let mut scratch: Vec<u32> = if up { vec![0; log_len] } else { vec![] };
        let buf: &mut [u32] = if up { &mut scratch } else { unsafe { std::slice::from_raw_parts_mut(out_ptr, out_len) } };
        let sid = LOCK_BASE + i as u32;
        let ptr = self.ptr.filter(|p| p.0 == sid).map(|p| (p.1, p.2));
        let mut ui = Ui {
            cv: Canvas::new(buf, w, h),
            f: &mut self.res.fonts,
            ic: &mut self.res.icons,
            t: self.st.t,
            zones: vec![],
            ptr,
            down: false,
            anim: false,
            blink: self.st.blink,
            tr: crate::i18n::tr,
        };
        crate::lock::draw(&mut ui, &self.st, w, h, main);
        let anim = ui.anim;
        ls.zones = std::mem::take(&mut ui.zones);
        drop(ui);
        if up {
            crate::gfx::upscale(&scratch, w, h, unsafe { std::slice::from_raw_parts_mut(out_ptr, out_len) }, pw, ph);
        }
        let surf = ls.s.wl_surface().clone();
        if let Some(vp) = &ls.vp {
            vp.set_destination(w, h);
        }
        surf.damage_buffer(0, 0, pw, ph);
        if anim {
            surf.frame(&self.qh, surf.clone());
        }
        let _ = buffer.attach_to(&surf);
        surf.commit();
    }
}
