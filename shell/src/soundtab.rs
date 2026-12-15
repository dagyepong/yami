// Настройки → звук: свой пиксельный микшер вместо pavucontrol — громкость, выходы и разъёмы,
// микрофон и входы, все звучащие программы с выбором выхода для каждой.

use crate::app::State;
use crate::audio;
use crate::font::PX;
use crate::gfx::R;
use crate::settings::title;
use crate::ui::{Act, Tone, Ui};

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let a = &st.audio;
    let mut y = title(ui, b.x, b.y, b.w, "выход");

    // главный ползунок вывода
    ui.button(R::new(b.x, y + 18, 28, 22), "", if a.muted { "mute" } else { "speaker" }, Tone::Ghost, a.muted, true, Act::VolMute);
    let v = if a.muted { "тишина".to_string() } else { format!("{:.0}%", a.volume * 100.0) };
    ui.slider(R::new(b.x + 36, y, b.w - 36, 40), "громкость", a.volume.min(1.0) as f32, &v, 24, Act::VolSlider);
    y += 50;

    // список устройств вывода
    if a.sinks.is_empty() {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "выходов звука нет (pipewire не запущен?)", t.text_faint);
        y += 28;
    } else {
        for d in &a.sinks {
            let on = d.name == a.sink;
            let r = R::new(b.x, y, b.w, 32);
            ui.cv.fill(r, if on { t.surface_hi } else { t.surface });
            ui.button(r, "", "", Tone::Ghost, on, true, Act::Sink(d.name.clone()));
            ui.cv.fill(R::new(r.x + 10, r.cy() - 3, 6, 6), if on { t.on_accent } else { t.border });
            let name = audio::label(&st.set, d);
            let pct = if d.muted { crate::i18n::tr("тишина").to_string() } else { format!("{:.0}%", d.vol * 100.0) };
            ui.text_in(PX, R::new(r.x + 24, r.y, r.w - 110, r.h), &name, if on { t.on_accent } else { t.text });
            ui.text_right(PX, R::new(r.x, r.y, r.w - 10, r.h), &pct, if on { t.on_accent.fade(0.8) } else { t.text_faint });
            y += 36;
        }
        y += 4;
    }

    // разъёмы активного выхода (наушники / колонки)
    if let Some(s) = a.sinks.iter().find(|s| s.name == a.sink).filter(|s| s.ports.len() > 1) {
        y = title(ui, b.x, y, b.w, "разъём");
        for p in &s.ports {
            let on = p.name == s.port;
            let r = R::new(b.x, y, b.w, 30);
            ui.cv.fill(r, if on { t.surface_hi } else { t.surface });
            ui.button(r, "", "", Tone::Ghost, on, true, Act::SinkPort(s.name.clone(), p.name.clone()));
            ui.cv.fill(R::new(r.x + 10, r.cy() - 3, 6, 6), if on { t.on_accent } else { t.border });
            ui.text_in(PX, R::new(r.x + 24, r.y, r.w - 34, r.h), &p.desc, if on { t.on_accent } else { t.text });
            y += 34;
        }
        y += 4;
    }

    // микрофон и входы
    y = title(ui, b.x, y, b.w, "микрофон");
    ui.button(R::new(b.x, y + 18, 28, 22), "", if a.mic_muted { "mute" } else { "mic" }, Tone::Ghost, a.mic_muted, true, Act::MicMute);
    let mv = if a.mic_muted { "выкл".to_string() } else { format!("{:.0}%", a.mic * 100.0) };
    ui.slider(R::new(b.x + 36, y, b.w - 36, 40), "микрофон", a.mic.min(1.0) as f32, &mv, 24, Act::MicSlider);
    y += 50;

    for d in &a.sources {
        let on = d.name == a.source;
        let r = R::new(b.x, y, b.w, 32);
        ui.cv.fill(r, if on { t.surface_hi } else { t.surface });
        ui.button(r, "", "", Tone::Ghost, on, true, Act::Source(d.name.clone()));
        ui.cv.fill(R::new(r.x + 10, r.cy() - 3, 6, 6), if on { t.on_accent } else { t.border });
        let name = audio::label(&st.set, d);
        let pct = if d.muted { crate::i18n::tr("выкл").to_string() } else { format!("{:.0}%", d.vol * 100.0) };
        ui.text_in(PX, R::new(r.x + 24, r.y, r.w - 110, r.h), &name, if on { t.on_accent } else { t.text });
        ui.text_right(PX, R::new(r.x, r.y, r.w - 10, r.h), &pct, if on { t.on_accent.fade(0.8) } else { t.text_faint });
        y += 36;
    }
    if !a.sources.is_empty() {
        y += 4;
    }

    // звучащие программы: громкость, тишина и переброс на другой выход
    y = title(ui, b.x, y, b.w, "программы");
    if a.streams.is_empty() {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "сейчас ничего не звучит", t.text_faint);
        return;
    }
    let multi = a.sinks.len() > 1;
    for s in &a.streams {
        let ch = if multi { 76 } else { 48 };
        let r = R::new(b.x, y, b.w, ch);
        ui.cv.fill(r, t.surface);
        let icon = crate::icons::icon_for(&st.apps, &s.icon.to_lowercase());
        ui.app_icon(&icon, r.x + 8, r.y + 22, 16, if s.muted { 0.4 } else { 1.0 });
        let label = if s.title.is_empty() || s.title == s.app { s.app.clone() } else { format!("{} — {}", s.app, s.title) };
        let v = if s.muted { "тихо".to_string() } else { format!("{:.0}%", s.vol * 100.0) };
        ui.slider(R::new(r.x + 34, r.y + 4, r.w - 34 - 36, 40), &label, s.vol.min(1.0) as f32, &v, 24, Act::AppVol(s.idx));
        ui.ghost(R::new(r.right() - 30, r.y + 22, 24, 22), if s.muted { "mute" } else { "speaker" }, Act::AppMute(s.idx));
        if multi {
            let cur = a.sinks.iter().find(|d| d.idx == s.sink).map(|d| audio::label(&st.set, d)).unwrap_or_default();
            let lw = ui.w(PX, "выход") + 12;
            ui.text_in(PX, R::new(r.x + 34, r.y + 48, lw, 22), "выход", t.text_faint);
            let br = R::new(r.x + 34 + lw, r.y + 46, r.w - 34 - lw - 10, 24);
            ui.button(br, "", "", Tone::Ghost, false, true, Act::StreamSink(s.idx));
            ui.cv.text_in(ui.f, PX, R::new(br.x + 8, br.y, br.w - 28, br.h), &cur, t.text_dim);
            ui.cv.icon("right", br.right() - 16, br.cy() - 7, 2, t.red);
        }
        y += ch + 6;
    }
}
