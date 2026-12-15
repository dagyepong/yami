// Настройки → сеть: активные подключения, Wi-Fi (поиск, пароль, вход) и все сохранённые профили
// (Wi-Fi, кабель, VPN: подключить, автоподключение, забыть) — в стиле шелла, без nm-connection-editor.

use crate::app::State;
use crate::font::PX;
use crate::gfx::R;
use crate::net::SavedConn;
use crate::settings::title;
use crate::ui::{Act, Tone, Ui};

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.sys;
    let mut y = title(ui, b.x, b.y, b.w, "сейчас");

    // сводка сети: адрес и живая скорость
    let sr = R::new(b.x, y, b.w, 34);
    ui.cv.fill(sr, t.surface);
    ui.cv.fill(R::new(sr.x + 10, sr.cy() - 3, 6, 6), if s.online { t.ok } else { t.border });
    let addr = if s.online { s.ip.clone() } else { crate::i18n::tr("нет сети").to_string() };
    ui.text_in(PX, R::new(sr.x + 24, sr.y, 200, sr.h), &addr, if s.online { t.text_hi } else { t.text_faint });
    let rate = crate::tf!("↓ {}/с  ↑ {}/с", "↓ {}/s  ↑ {}/s", "↓ {}/s  ↑ {}/s", crate::sys::rate(s.rx), crate::sys::rate(s.tx));
    ui.text_right(PX, R::new(sr.x, sr.y, sr.w - 10, sr.h), &rate, t.text_dim);
    y += 40;

    if st.net.active.is_empty() {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), if st.net.loaded { "не подключено" } else { "смотрю…" }, t.text_faint);
        y += 26;
    } else {
        for (name, kind, dev) in &st.net.active {
            let r = R::new(b.x, y, b.w, 28);
            ui.cv.fill(r, t.surface_hi);
            ui.cv.fill(R::new(r.x + 10, r.cy() - 3, 6, 6), t.ok);
            ui.text_in(PX, R::new(r.x + 24, r.y, r.w - 160, r.h), name, t.text_hi);
            ui.text_right(PX, R::new(r.x, r.y, r.w - 10, r.h), &format!("{} · {dev}", crate::i18n::tr(kind)), t.text_faint);
            y += 32;
        }
        y += 6;
    }

    // Wi-Fi: переключатель, поиск, сети рядом и ввод пароля
    if st.net.wifi_present {
        y = title(ui, b.x, y, b.w, "wi-fi");
        let half = (b.w - 20) / 2;
        ui.toggle(R::new(b.x, y, half, 36), "wi-fi", if st.net.wifi_on { "включён" } else { "выключен" }, st.net.wifi_on, Act::Wifi(!st.net.wifi_on));
        if st.net.wifi_on {
            ui.button(R::new(b.x + half + 20, y + 4, 180, 28), "искать сети", "search", Tone::Plain, false, !st.net.busy, Act::WifiRescan);
        }
        y += 42;
        if !st.net.msg.is_empty() {
            let c = if st.net.busy { t.text_dim } else { t.warn };
            ui.text_in(PX, R::new(b.x, y, b.w, 20), &st.net.msg, c);
            y += 24;
        }
        if !st.net.wifi_on {
            ui.text_in(PX, R::new(b.x, y, b.w, 20), "выключен: сети появятся, когда включишь", t.text_faint);
            y += 28;
        } else if st.net.nets.is_empty() {
            ui.text_in(PX, R::new(b.x, y, b.w, 20), "сетей рядом не видно", t.text_faint);
            y += 28;
        } else {
            for n in &st.net.nets {
                let r = R::new(b.x, y, b.w, 34);
                ui.cv.fill(r, if n.active { t.surface_hi } else { t.surface });
                for k in 0..4 {
                    let on = n.signal as i32 > k * 25;
                    ui.cv.fill(R::new(r.x + 10 + k * 4, r.y + 22 - k * 3, 3, 3 + k * 3), if on { if n.active { t.ember } else { t.red } } else { t.border });
                }
                let label = if n.active { "отключить" } else { "подключить" };
                let bw = (ui.w(PX, label) + 20).max(116);
                let right = r.right() - bw - 14;
                ui.text_in(PX, R::new(r.x + 34, r.y, (right - r.x - 112).max(80), r.h), &n.ssid, if n.active { t.text_hi } else { t.text });
                if n.secure {
                    ui.cv.icon("lock", right - 64, r.cy() - 7, 2, if n.known { t.text_dim } else { t.text_faint });
                }
                ui.text_right(PX, R::new(r.x, r.y, right - r.x - 10, r.h), &format!("{}%", n.signal), t.text_faint);
                ui.button(R::new(r.right() - bw - 6, r.y + 4, bw, r.h - 8), label, "", if n.active { Tone::Ghost } else { Tone::Plain }, false, !st.net.busy, Act::WifiNet(n.ssid.clone()));
                y += 38;
                if st.wifi_target == n.ssid {
                    let focused = st.field_focus == Some("wifi");
                    ui.field(R::new(b.x + 34, y, b.w - 142, 30), &st.wifi_pass, "пароль", focused, true, Act::SField("wifi"));
                    ui.button(R::new(b.right() - 100, y + 2, 100, 26), "войти", "check", Tone::Primary, false, !st.net.busy, Act::WifiNet(n.ssid.clone()));
                    y += 42;
                }
            }
            y += 4;
        }
    }

    // сохранённые профили: Wi-Fi, кабель, VPN
    if !st.net.saved.is_empty() {
        y = title(ui, b.x, y, b.w, "сохранённые");
        for c in st.net.saved.iter().take(24) {
            saved_row(ui, st, c, R::new(b.x, y, b.w, 36));
            y += 40;
        }
    }
}

fn saved_row(ui: &mut Ui, st: &State, c: &SavedConn, r: R) {
    let t = ui.t;
    let busy = st.net.busy;
    ui.cv.fill(r, if c.active { t.surface_hi } else { t.surface });
    let icon = match c.kind.as_str() {
        "wi-fi" => "wifi",
        "vpn" => "lock",
        "bluetooth" => "bt",
        _ => "net",
    };
    ui.cv.icon(icon, r.x + 10, r.cy() - 7, 2, if c.active { t.ember } else { t.text_dim });
    let label = if c.active { "отключить" } else { "подключить" };
    let fw = 32;
    let bw = (ui.w(PX, label) + 20).max(112);
    let aw = (ui.w(PX, "авто") + 16).max(56);
    let right = r.right() - fw - bw - aw - 22;
    let nw = ui.text_in(PX, R::new(r.x + 34, r.y, (right - r.x - 90).max(70), r.h), &c.name, if c.active { t.text_hi } else { t.text });
    ui.text_in(PX, R::new(r.x + 34 + nw + 10, r.y, (right - r.x - 44 - nw).max(0), r.h), &c.kind, t.text_faint);
    ui.button(R::new(right + 6, r.y + 4, aw, r.h - 8), "авто", "", Tone::Ghost, c.auto, !busy, Act::NetAuto(c.uuid.clone(), !c.auto));
    ui.button(R::new(r.right() - bw - fw - 10, r.y + 4, bw, r.h - 8), label, "", if c.active { Tone::Ghost } else { Tone::Plain }, false, !busy, Act::NetConn(c.uuid.clone(), c.active));
    ui.button(R::new(r.right() - fw - 4, r.y + 4, fw - 2, r.h - 8), "", "trash", Tone::Ghost, false, !busy, Act::NetForget(c.uuid.clone()));
}
