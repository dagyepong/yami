// Панель управления (из yami-lite, центр управления #39): модуль бара `control`, Mod+A, ПКМ по пустому
// месту бара или `yami msg control`. Слева — часы и дата на обоях под вуалью, время работы системы
// (щелчок — выбор обоев); справа — два вертикальных ползунка клетками: громкость и яркость (подсветка
// ноутбука, bright.rs, иначе мониторы по DDC/CI, ddc.rs; нечем — погашен). Под ними — что играет (если
// играет), плитки на выбор (controlTiles, до MAX штук): каждая — уже существующее действие шелла (Wi-Fi,
// bluetooth, не беспокоить, ночной свет…). У Wi-Fi, bluetooth, звука и яркости есть страница — это та
// же всплывашка модуля бара, открытая на месте панели, со стрелкой назад (Popup.back). Внизу — бар:
// его край одним щелчком и «настроить» (настройки → бар → вид). Здесь же — всплывашка яркости (#38).

use crate::app::{App, SKind, State};
use crate::clock::{local_now, RU_DAY_FULL, RU_MON};
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Tone, Ui};

/// плитки: ключ, подпись (подсказка при наведении), значок
pub const TILES: &[(&str, &str, &str)] = &[
    ("wifi", "Wi-Fi", "wifi"),
    ("bt", "Bluetooth", "bt"),
    ("dnd", "не беспокоить", "bellx"),
    ("night", "ночной свет", "moon"),
    ("mic", "микрофон", "mic"),
    ("mute", "звук", "speaker"),
    ("theme", "светлая тема", "sun"),
    ("curtain", "шторка", "eye"),
    ("settings", "настройки", "gear"),
    ("lock", "заблокировать", "lock"),
    ("power", "питание", "power"),
];
/// плиток в ряду — сколько квадратов влезает
pub const MAX: usize = 6;
/// высота часов с ползунками, строки музыки и строки бара внизу
const TOP_H: i32 = 150;
const MEDIA_H: i32 = 46;
const FOOT_H: i32 = 26;

/// размер всплывашки: строка музыки — только пока что-то играет или стоит на паузе
pub fn size(st: &State) -> (i32, i32) {
    let media = if st.media.title.is_empty() { 0 } else { MEDIA_H + 10 };
    (480, 6 + 24 + TOP_H + 12 + media + 66 + 14 + FOOT_H + 2)
}

/// плитка горит
fn lit(st: &State, k: &str) -> bool {
    match k {
        "wifi" => st.net.wifi_present && st.net.wifi_on,
        "bt" => st.bt.powered,
        "dnd" => st.set.dnd,
        "night" => st.night.on,
        "mic" => !st.audio.mic_muted,
        "mute" => !st.audio.muted,
        "theme" => st.set.light,
        "curtain" => st.curtain.is_some(),
        _ => false,
    }
}

/// что делает плитка: действие шелла, которое уже есть у его панелей
fn act_of(st: &State, k: &str) -> Act {
    match k {
        "wifi" => Act::Wifi(!st.net.wifi_on),
        "bt" => Act::BtPower(!st.bt.powered),
        "dnd" => Act::Dnd,
        "night" => Act::NightToggle,
        "mic" => Act::MicMute,
        "mute" => Act::VolMute,
        "theme" => Act::SCycle(if st.set.light { "theme_dark" } else { "theme_light" }),
        "curtain" => Act::Curtain,
        "settings" => Act::Settings,
        "lock" => Act::LockNow,
        "power" => Act::Power,
        _ => Act::Block,
    }
}

/// страница плитки: подробности — всплывашка того же модуля бара
fn page_of(k: &str) -> Option<&'static str> {
    match k {
        "wifi" => Some("net"),
        "bt" => Some("bt"),
        "mute" | "mic" => Some("sound"),
        _ => None,
    }
}

/// значок по состоянию: колокольчик и звук — перечёркнуты
fn icon_of(st: &State, k: &str, icon: &'static str) -> &'static str {
    match k {
        "dnd" if !st.set.dnd => "bell",
        "mute" if st.audio.muted => "mute",
        _ => icon,
    }
}

/// время работы системы из /proc/uptime (читается при отрисовке панели — она открыта недолго)
fn uptime() -> String {
    let s = std::fs::read_to_string("/proc/uptime").ok().and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.0) as u64;
    let (d, h, m) = (s / 86400, s / 3600 % 24, s / 60 % 60);
    if d > 0 {
        crate::tf!("работает {} д {} ч {} мин", "up {} d {} h {} min", "ligado há {} d {} h {} min", d, h, m)
    } else {
        crate::tf!("работает {} ч {} мин", "up {} h {} min", "ligado há {} h {} min", h, m)
    }
}

/// вертикальный ползунок: клетки снизу вверх, значок и процент под ними (щелчок по ним — страница);
/// off — погашен
fn vslider(ui: &mut Ui, r: R, icon: &str, v: f32, off: bool, act: Act, page: &'static str) {
    let t = ui.t;
    let hov = act != Act::Block && ui.hover(r);
    ui.cv.pxbox(r, &BoxStyle::new(t.surface, if hov { t.red } else { t.border }));
    let track = R::new(r.x + 12, r.y + 10, r.w - 24, r.h - 62);
    let cells = 12;
    let ch = (track.h - (cells - 1) * 2) / cells;
    let on = if off { 0 } else { (v.clamp(0.0, 1.0) * cells as f32).round() as i32 };
    for i in 0..cells {
        let y = track.y + track.h - (i + 1) * ch - i * 2;
        ui.cv.fill(R::new(track.x, y, track.w, ch), if i < on { t.red } else { t.surface_hi.lerp(t.border, 0.45) });
    }
    ui.cv.icon(icon, r.x + r.w / 2 - 7, r.bottom() - 46, 2, if off { t.text_faint } else { t.red });
    let pct = if off { "—".to_string() } else { format!("{}%", (v * 100.0).round()) };
    ui.text_center(PX, R::new(r.x, r.bottom() - 26, r.w, 20), &pct, if off { t.text_faint } else { t.text });
    // без звука ползунок тянуть можно; без подсветки (Act::Block) — нечего
    if act != Act::Block {
        ui.zone(R::new(r.x, track.y - 4, r.w, track.h + 8), act, Cur::Pointer);
    }
    // низ (значок и процент) — страница: выходы и программы, мониторы по одному
    let foot = R::new(r.x, track.bottom() + 4, r.w, r.bottom() - track.bottom() - 4);
    if ui.hover(foot) {
        ui.cv.icon("right", r.right() - 13, r.bottom() - 44, 1, t.text_dim);
    }
    ui.zone(foot, Act::CtlPage(page), Cur::Pointer);
}

pub fn draw(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    const GAP: i32 = 10;
    let side = (b.w - (MAX as i32 - 1) * GAP) / MAX as i32;
    let top_h = TOP_H;
    let sw = 60;
    // часы на обоях: щелчок — выбор обоев
    let card = R::new(b.x, b.y, b.w - 2 * sw - GAP - 12, top_h);
    ui.cv.pxbox(card, &BoxStyle::new(t.code_bg, t.border));
    let inner = card.inset(2);
    ui.cv.push_clip(inner);
    if let Some(img) = &st.wall {
        let k = (inner.w as f32 / img.w.max(1) as f32).max(inner.h as f32 / img.h.max(1) as f32);
        let (dw, dh) = ((img.w as f32 * k).ceil() as i32, (img.h as f32 * k).ceil() as i32);
        ui.cv.image_scaled(img, R::new(inner.x + (inner.w - dw) / 2, inner.y + (inner.h - dh) / 2, dw, dh), 1.0);
    }
    ui.cv.fill(inner, yami_px::face::veil(&t, Some(0.45)));
    ui.cv.pop_clip();
    if ui.hover(card) {
        ui.cv.icon("image", card.right() - 26, card.y + 10, 2, t.text);
    }
    ui.zone(card, Act::SWall("browse"), Cur::Pointer);
    let tm = local_now();
    let face = font::px(48);
    let time = if st.set.clock_seconds { format!("{:02}:{:02}:{:02}", tm.hour, tm.min, tm.sec) } else { format!("{:02}:{:02}", tm.hour, tm.min) };
    let (lx, ty) = (card.x + 16, card.y + 14);
    ui.text(face, lx, ty, &time, t.text_hi);
    let date = yami_px::i18n::long_date(crate::i18n::tr(RU_DAY_FULL[tm.wday as usize]), tm.day as u32, (tm.mon - 1) as usize, crate::i18n::tr(RU_MON[(tm.mon - 1) as usize]));
    let ly = ty + ui.f.line(face) + 4;
    ui.cv.text_in(ui.f, PX, R::new(lx, ly, card.w - 32, 18), &date, t.text);
    // низ карточки: время работы, а под мышью на плитке — её название (у плиток одни значки)
    let tiles: Vec<&(&str, &str, &str)> = st.set.control_tiles.iter().filter_map(|k| TILES.iter().find(|x| x.0 == k)).take(MAX).collect();
    let n = tiles.len() as i32;
    let mut y = b.y + top_h + 12;
    // что играет: обложка, трек, три кнопки
    if !st.media.title.is_empty() {
        media_row(ui, st, R::new(b.x, y, b.w, MEDIA_H));
        y += MEDIA_H + 10;
    }
    let x0 = b.x + (b.w - n * side - (n - 1).max(0) * GAP) / 2;
    let tile_y = y;
    let at = |i: usize| R::new(x0 + i as i32 * (side + GAP), tile_y, side, side);
    match (0..tiles.len()).find(|i| ui.hover(at(*i))) {
        Some(i) => ui.text_in(PX, R::new(lx, card.bottom() - 30, card.w - 32, 18), tiles[i].1, t.text),
        None => ui.cv.text_in(ui.f, PX, R::new(lx, card.bottom() - 30, card.w - 32, 18), &uptime(), t.text_dim.lerp(t.text, 0.5)),
    };
    // ползунки во всю высоту часов
    let sx = card.right() + 12;
    let a = &st.audio;
    vslider(ui, R::new(sx, b.y, sw, top_h), if a.muted { "mute" } else { "speaker" }, a.volume as f32, a.muted, Act::CtlVol, "sound");
    let lv = crate::ddc::level(st, "");
    vslider(ui, R::new(sx + sw + GAP, b.y, sw, top_h), "sun", lv.unwrap_or(0.0), lv.is_none(), if lv.is_some() { Act::CtlBright } else { Act::Block }, "bright");
    // плитки: квадраты по центру ряда, одни значки
    for (i, (k, _, icon)) in tiles.into_iter().enumerate() {
        let rr = at(i);
        let on = lit(st, k);
        let hov = ui.hover(rr);
        ui.cv.pxbox(rr, &BoxStyle::new(if on { t.red } else if hov { t.surface_hi } else { t.surface }, if on { t.ember } else if hov { t.red } else { t.border }).bevel(true));
        ui.cv.icon(icon_of(st, k, icon), rr.x + (rr.w - 28) / 2, rr.y + (rr.h - 28) / 2, 4, if on { t.on_accent } else { t.text });
        ui.zone(rr, act_of(st, k), Cur::Pointer);
        // уголок со стрелкой — страница плитки (сети, устройства, выходы звука)
        if let Some(pg) = page_of(k) {
            let c = R::new(rr.right() - 18, rr.bottom() - 18, 16, 16);
            let ch = ui.hover(c);
            ui.cv.fill(c, if ch { t.ember } else if on { t.ember.fade(0.5) } else { t.surface_hi.lerp(t.border, 0.5) });
            ui.cv.icon("right", c.x + 5, c.y + 4, 1, if on || ch { t.on_accent } else { t.text });
            ui.zone(c, Act::CtlPage(pg), Cur::Pointer);
        }
    }
    y += side + 14;
    bar_row(ui, st, R::new(b.x, y, b.w, FOOT_H));
}

/// строка музыки: обложка (или эквалайзер), исполнитель и трек, назад · играть · дальше
fn media_row(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let m = &st.media;
    ui.cv.pxbox(r, &BoxStyle::new(t.surface, t.border));
    let a = R::new(r.x + 4, r.y + 4, r.h - 8, r.h - 8);
    match st.art.get(&m.art).cloned().flatten() {
        Some(img) => {
            ui.cv.image_scaled(&img, a, 1.0);
            ui.cv.outline(a, t.border, 1);
        }
        None => {
            ui.cv.fill(a, t.code_bg);
            for i in 0..5 {
                let v = st.viz.get(i * 4 + 2).copied().unwrap_or(0.0);
                let hh = if m.playing() { (3.0 + v * 22.0).round() as i32 } else { 3 };
                ui.cv.fill(R::new(a.x + 6 + i as i32 * 5, a.bottom() - 6 - hh, 3, hh), t.red);
            }
        }
    }
    let bw = 26;
    let tx = a.right() + 10;
    let tw = r.right() - tx - 3 * (bw + 4) - 8;
    let text = R::new(tx, r.y + 4, tw, r.h - 8);
    let hov = ui.hover(text);
    ui.cv.text_in(ui.f, PX, R::new(tx, r.y + 5, tw, 18), &m.title, if hov { t.text_hi } else { t.text });
    let sub = if m.artist.is_empty() { crate::i18n::tr(if m.playing() { "играет" } else { "пауза" }).to_string() } else { m.artist.clone() };
    ui.cv.text_in(ui.f, PX, R::new(tx, r.y + 23, tw, 18), &sub, t.text_dim);
    // щелчок по треку — вся всплывашка музыки
    ui.zone(text, Act::Popup("media"), Cur::Pointer);
    let mut bx = r.right() - 3 * (bw + 4) - 4;
    for (icon, act) in [("prev", Act::MediaPrev), (if m.playing() { "pause" } else { "play" }, Act::MediaPlay), ("next", Act::MediaNext)] {
        let br = R::new(bx, r.y + (r.h - bw) / 2, bw, bw);
        let main = matches!(act, Act::MediaPlay);
        let h = ui.hover(br);
        ui.cv.pxbox(br, &BoxStyle::new(if main { t.red } else if h { t.surface_hi } else { t.panel }, if h { t.ember } else { t.border }).bevel(true));
        ui.cv.icon(icon, br.x + 6, br.y + 6, 2, if main { t.on_accent } else { t.text });
        ui.zone(br, act, Cur::Pointer);
        bx += bw + 4;
    }
}

/// строка бара: край экрана четырьмя стрелками и «настроить» — настройки → бар → вид
fn bar_row(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    ui.cv.fill(R::new(r.x, r.y - 7, r.w, 1), t.border.fade(0.6));
    let lw = ui.w(PX, "бар") + 10;
    ui.text_in(PX, R::new(r.x, r.y, lw, r.h), "бар", t.text_faint);
    let mut x = r.x + lw;
    for ((k, name), icon) in crate::bar::EDGES.iter().zip(["up", "down", "left", "right"]) {
        let br = R::new(x, r.y, 30, r.h);
        let on = st.set.bar_pos == *k;
        let h = ui.hover(br);
        ui.cv.pxbox(br, &BoxStyle::new(if on { t.red } else if h { t.surface_hi } else { t.surface }, if on { t.ember } else if h { t.red } else { t.border }));
        ui.cv.icon(icon, br.x + 8, br.y + (br.h - 14) / 2, 2, if on { t.on_accent } else { t.text });
        ui.zone(br, if on { Act::Block } else { Act::SPlace("bar_pos", k) }, Cur::Pointer);
        if h {
            ui.text_in(PX, R::new(r.x + lw + 4 * 34 + 4, r.y, 120, r.h), name, t.text_dim);
        }
        x += 34;
    }
    let label = "настроить бар";
    let bw = ui.w(PX, label) + 44;
    ui.button(R::new(r.right() - bw, r.y, bw, r.h), label, "gear", Tone::Ghost, false, true, Act::OpenTab("bar"));
}

// ── всплывашка яркости (#38): подсветка ноутбука и каждый монитор по DDC/CI ───────────────────
const ROW: i32 = 46;

/// подсказка вместо мониторов: ddcutil нет, шин нет, никто не ответил
fn bright_hint(st: &State) -> &'static str {
    if st.ddc.mons.is_empty() {
        crate::ddc::hint(st.ddc.why)
    } else {
        ""
    }
}

pub fn bright_size(st: &State) -> (i32, i32) {
    let rows = st.bright.is_some() as i32 + st.ddc.mons.len() as i32;
    let hint = if bright_hint(st).is_empty() { 0 } else { 44 };
    (400, 44 + 36 + rows * ROW + hint + if rows == 0 && hint == 0 { 30 } else { 0 } + 40)
}

pub fn bright(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let mut y = crate::popups::head(ui, b, "sun", "яркость", "");
    let pct = |v: f32| format!("{}%", (v * 100.0).round());
    if let Some(v) = st.bright {
        ui.slider(R::new(b.x, y, b.w, 40), "экран ноутбука", v, &pct(v), 20, Act::Bright(-1));
        y += ROW;
    }
    for (i, m) in st.ddc.mons.iter().enumerate() {
        let name = if m.out.is_empty() || m.name == m.out { m.name.clone() } else { format!("{} · {}", m.name, m.out) };
        ui.slider(R::new(b.x, y, b.w, 40), &name, m.val, &pct(m.val), 20, Act::Bright(i as i32));
        y += ROW;
    }
    let h = bright_hint(st);
    if !h.is_empty() {
        ui.wrap(PX, R::new(b.x, y + 2, b.w, 40), h, t.text_faint, 2);
        y += 44;
    } else if st.bright.is_none() && st.ddc.mons.is_empty() {
        ui.text_in(PX, R::new(b.x, y + 2, b.w, 20), "яркостью здесь управлять нечем", t.text_faint);
        y += 30;
    }
    // ночной свет — та же забота о глазах, рядом
    ui.cv.fill(R::new(b.x, y + 2, b.w, 1), t.border);
    ui.toggle(R::new(b.x, y + 8, b.w, 24), "ночной свет", "", st.night.on, Act::NightToggle);
}

impl App {
    /// ползунки панели: громкость — системе сразу (pactl), яркость — через logind (bright::set), без
    /// подсветки — всем мониторам по DDC/CI; на экране — тут же, не дожидаясь их событий
    pub fn control_drag(&mut self, act: &Act, frac: f32) {
        match act {
            Act::CtlVol => {
                self.st.audio.volume = frac as f64;
                crate::audio::set_volume(frac as f64);
            }
            Act::CtlBright if self.st.bright.is_some() => {
                self.st.bright = Some(frac.max(0.01));
                crate::bright::set(frac);
            }
            Act::CtlBright => self.ddc_all(frac),
            _ => return,
        }
        self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Bar));
    }

    /// страница панели (#39): та же всплывашка, другой вид на месте панели; «назад» вернёт панель
    pub fn control_page(&mut self, kind: &'static str) {
        let Some(p) = self.st.popup.as_mut() else { return };
        if !crate::popups::KINDS.contains(&kind) {
            return;
        }
        let back = if p.kind == "control" { Some("control") } else { p.back };
        p.kind = kind;
        p.back = back;
        match kind {
            "net" => crate::net::refresh_wifi(self.tx.clone()),
            "bt" => crate::net::refresh_bt(self.tx.clone()),
            "bright" => self.ddc_want(true),
            _ => {}
        }
        self.popup_moved();
    }

    /// со страницы — обратно в панель
    pub fn control_back(&mut self) {
        let Some(p) = self.st.popup.as_mut() else { return };
        let Some(back) = p.back.take() else { return };
        p.kind = back;
        self.st.field_focus = None;
        self.st.wifi_target.clear();
        self.ddc_want(true);
        self.popup_moved();
    }

    /// вид всплывашки сменился на месте: размер, плеер и эквалайзер, модули бара (рисуют, чья открыта)
    fn popup_moved(&mut self) {
        self.lyrics_want();
        self.viz_sync();
        self.resize_popup();
        self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Bar));
    }

    /// ПКМ по пустому месту бара: открыть панель (открыта она или её страница — закрыть)
    pub fn toggle_control(&mut self, out: &str, at: (i32, i32)) {
        if self.st.popup_is("control") || self.st.popup.as_ref().is_some_and(|p| p.back.is_some()) {
            self.close_popup();
        } else {
            self.open_popup("control", out, at);
        }
    }
}
