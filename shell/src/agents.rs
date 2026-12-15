// Службы: что из D-Bus и порталов делает сам шелл (сервер уведомлений, трей, обложки музыки из сети)
// и модули: окно пароля polkit, выбор экрана, глобальные клавиши приложений, автоподключение
// (yami-agents, его файлы agents.json и shortcuts.json), диалог файлов (yami-files). Каждую можно
// выключить и отдать другой программе (mako, waybar, polkit-gnome, GTK-портал).
// Порталы пишутся в ~/.config/xdg-desktop-portal/niri-portals.conf (и hyprland-, sway-, если они стоят;
// только если файл наш).

use crate::app::{App, State};
use crate::config::Settings;
use crate::gfx::R;
use crate::settings::{step_in, title};
use crate::ui::{Act, Tone, Ui};

const PORTALS_HEAD: &str = "# yami: written by yami-shell (settings → services); edit it there or in ~/.config/yami/shell.json";

/// niri-portals.conf: файлы и показ экрана — yami или GTK/GNOME, остальное — как в niri
pub fn portals_conf(s: &Settings) -> String {
    let fc = if s.portal_files && crate::proc::have("yami-files") { "yami;gtk;" } else { "gtk;" };
    let sc = if AgentsCfg::load().screencast && crate::proc::have("yami-agents") { "yami-agents;gnome;" } else { "gnome;" };
    // глобальные клавиши приложений (рация Discord): у niri их умеет только yami-agents
    let gs = if keys_on() { "org.freedesktop.impl.portal.GlobalShortcuts=yami-agents;\n" } else { "" };
    format!(
        "{PORTALS_HEAD}\n# file dialogs come from yami-files, the screen-share picker from yami-agents;\n# the rest as niri ships it\n[preferred]\ndefault=gnome;gtk;\norg.freedesktop.impl.portal.Access=gtk;\norg.freedesktop.impl.portal.Notification=gtk;\norg.freedesktop.impl.portal.Secret=gnome-keyring;\norg.freedesktop.impl.portal.FileChooser={fc}\norg.freedesktop.impl.portal.ScreenCast={sc}\n{gs}"
    )
}

/// Hyprland и sway: показ экрана и снимки — их собственные порталы (xdg-desktop-portal-hyprland, -wlr;
/// yami-agents показывает экран только у niri), диалоги файлов — yami-files, если он есть; глобальные
/// клавиши под Hyprland — yami-agents (клавишу выбирает приложение, как у niri; у xdph — только в конфиге)
pub fn portals_conf_other(s: &Settings, own: &str) -> String {
    let fc = if s.portal_files && crate::proc::have("yami-files") { "yami;gtk;" } else { "gtk;" };
    let gs = if own == "hyprland" && keys_on() { format!("org.freedesktop.impl.portal.GlobalShortcuts=yami-agents;{own};\n") } else { String::new() };
    format!("{PORTALS_HEAD}\n# file dialogs come from yami-files; screen sharing and the rest as {own} ships it\n[preferred]\ndefault={own};gtk;\norg.freedesktop.impl.portal.Secret=gnome-keyring;\norg.freedesktop.impl.portal.FileChooser={fc}\n{gs}")
}

/// глобальные клавиши приложений отдаём yami-agents: он стоит и эта его часть включена
fn keys_on() -> bool {
    AgentsCfg::load().shortcuts && crate::proc::have("yami-agents")
}

/// переписать, если файла нет или он наш; свой (без «# yami:») — не трогаем
pub fn write_portals(s: &Settings) {
    let dir = crate::config::config_dir().join("xdg-desktop-portal");
    // у каждого композитора свой файл (по XDG_CURRENT_DESKTOP): niri, Hyprland, sway — если он стоит
    let mut files = vec![("niri-portals.conf", portals_conf(s))];
    if crate::hyprcfg::wanted() {
        files.push(("hyprland-portals.conf", portals_conf_other(s, "hyprland")));
    }
    if crate::comp::running() == crate::comp::Comp::Sway || crate::comp::installed("sway") {
        files.push(("sway-portals.conf", portals_conf_other(s, "wlr")));
    }
    for (name, text) in files {
        let p = dir.join(name);
        // файл без нашей метки — свой у человека, не трогаем; тот же текст write_atomic не пишет (а зовут
        // сюда каждое изменение настроек, каждый шаг ползунка); без наших бэкендов свой файл не заводим
        let mine = match std::fs::read_to_string(&p) {
            Ok(t) => t.starts_with("# yami:") && t != text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => crate::proc::have("yami-files") || crate::proc::have("yami-agents"),
            Err(_) => false,
        };
        if mine {
            let _ = std::fs::create_dir_all(&dir);
            let _ = crate::config::write_atomic(&p, &text);
        }
    }
}

/// переключатели вкладки; true — ключ наш
pub fn toggle(s: &mut Settings, k: &str) -> bool {
    let v = match k {
        "agent_notif" => &mut s.agent_notif,
        "agent_tray" => &mut s.agent_tray,
        "notif_images" => &mut s.notif_images,
        "notif_cast" => &mut s.notif_cast,
        "media_art_net" => &mut s.media_art_net,
        "lyrics_net" => &mut s.lyrics_net,
        "bt_reconnect" => &mut s.bt_reconnect,
        "portal_files" => &mut s.portal_files,
        _ => return false,
    };
    *v = !*v;
    true
}

impl App {
    pub fn agents_cycle(&mut self, k: &str) -> bool {
        let s = &mut self.st.set;
        match k {
            "notif_max" => s.notif_max = step_in(&[1, 2, 3, 4, 5, 6], s.notif_max as i32) as u32,
            "notif_history" => s.notif_history = step_in(&[20, 50, 100, 200], s.notif_history as i32) as u32,
            "restart_shell" => {
                self.save_now();
                self.restart = true;
                return true;
            }
            _ => return false,
        }
        self.settings_changed();
        true
    }
}

/// файл настроек yami-agents: шелл только правит его и просит службу перечитать
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentsCfg {
    pub polkit: bool,
    pub screencast: bool,
    pub shortcuts: bool,
    pub automount: bool,
    pub automount_open: bool,
}

impl Default for AgentsCfg {
    fn default() -> AgentsCfg {
        AgentsCfg { polkit: true, screencast: true, shortcuts: true, automount: true, automount_open: false }
    }
}

impl AgentsCfg {
    fn path() -> std::path::PathBuf {
        crate::config::config_dir().join("yami/agents.json")
    }

    pub fn load() -> AgentsCfg {
        if let Some(cfg) = std::fs::read_to_string(Self::path()).ok().and_then(|t| serde_json::from_str(&t).ok()) {
            return cfg;
        }
        // до первого запуска yami-agents (обновление 2.7 → 3.x без WM): читаем прежние флаги из shell.json
        let mut c = AgentsCfg::default();
        if let Ok(t) = std::fs::read_to_string(crate::config::settings_path()) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) {
                if let Some(b) = v.get("agentPolkit").and_then(|x| x.as_bool()) {
                    c.polkit = b;
                }
                if let Some(b) = v.get("portalCast").and_then(|x| x.as_bool()) {
                    c.screencast = b;
                }
                if let Some(b) = v.get("automount").and_then(|x| x.as_bool()) {
                    c.automount = b;
                }
                if let Some(b) = v.get("automountOpen").and_then(|x| x.as_bool()) {
                    c.automount_open = b;
                }
            }
        }
        c
    }

    /// кэшированная по mtime версия для отрисовки вкладки настроек (без чтения диска каждый кадр)
    pub fn load_cached() -> AgentsCfg {
        type Cache = (Option<std::time::SystemTime>, AgentsCfg);
        static CACHE: std::sync::Mutex<Option<Cache>> = std::sync::Mutex::new(None);
        let mtime = std::fs::metadata(Self::path()).and_then(|m| m.modified()).ok();
        if let Ok(mut g) = CACHE.lock() {
            if let Some((prev_m, cfg)) = g.as_ref() {
                if *prev_m == mtime {
                    return cfg.clone();
                }
            }
            let cfg = Self::load();
            *g = Some((mtime, cfg.clone()));
            return cfg;
        }
        Self::load()
    }

    /// переключить часть; служба перечитает настройки, когда освободится
    pub fn flip(k: &str) {
        let mut c = AgentsCfg::load();
        match k {
            "agent_polkit" => c.polkit = !c.polkit,
            "agent_cast" => c.screencast = !c.screencast,
            "agent_keys" => c.shortcuts = !c.shortcuts,
            "automount" => c.automount = !c.automount,
            "automount_open" => c.automount_open = !c.automount_open,
            _ => return,
        }
        let _ = crate::config::write_atomic(&Self::path(), &(serde_json::to_string_pretty(&c).unwrap_or_default() + "\n"));
        App::spawn(&["yami-agents".to_string(), "--reload".to_string()]);
    }
}

/// глобальные клавиши, разрешённые приложениям: yami-agents пишет ~/.config/yami/shortcuts.json
/// ({"приложение": {"id": "ALT+z"}}); здесь — приложение и его клавиши, как их пишут люди
pub fn key_apps() -> Vec<(String, String)> {
    let Some(m) = std::fs::read_to_string(keys_path()).ok().and_then(|t| serde_json::from_str::<std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>>(&t).ok()) else { return vec![] };
    // «ALT+z» → «Alt+Z» (как в уведомлении yami-agents)
    let pretty = |tr: &str| tr.split('+').filter(|p| !p.is_empty()).map(|p| match p.to_ascii_uppercase().as_str() {
        "CTRL" | "CONTROL" => "Ctrl".to_string(),
        "ALT" => "Alt".to_string(),
        "SHIFT" => "Shift".to_string(),
        "LOGO" | "SUPER" | "META" => "Super".to_string(),
        _ if p.chars().count() == 1 => p.to_uppercase(),
        _ => p.to_string(),
    }).collect::<Vec<_>>().join("+");
    m.into_iter().map(|(app, keys)| (app, keys.values().map(|k| pretty(k)).collect::<Vec<_>>().join(", "))).collect()
}

fn keys_path() -> std::path::PathBuf {
    crate::config::config_dir().join("yami/shortcuts.json")
}

/// забыть приложение: его клавиши перестают работать сразу (yami-agents перечитает список), а при
/// следующей привязке оно спросит разрешения снова
pub fn keys_forget(app: &str) {
    let p = keys_path();
    let Some(mut m) = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&t).ok()) else { return };
    if m.remove(app).is_some() {
        let _ = crate::config::write_atomic(&p, &(serde_json::to_string_pretty(&m).unwrap_or_default() + "\n"));
        App::spawn(&["yami-agents".to_string(), "--reload".to_string()]);
    }
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let ag = AgentsCfg::load_cached();
    let t = ui.t;
    let half = (b.w - 20) / 2;
    let x2 = b.x + half + 20;
    // части модулей (yami-agents, yami-files) — только если модуль стоит
    let here = st.mods_here;
    let mut y = title(ui, b.x, b.y, b.w, if here.agents { "трей и пароли" } else { "трей" });
    ui.toggle(R::new(b.x, y, half, 40), "трей", "значки программ в баре", s.agent_tray, Act::SBool("agent_tray"));
    if here.agents {
        ui.toggle(R::new(x2, y, half, 40), "окно пароля polkit", "выкл — другой агент", ag.polkit, Act::SBool("agent_polkit"));
    }
    y += 46;
    if here.agents {
        y = title(ui, b.x, y, b.w, "флешки и телефоны");
        ui.toggle(R::new(b.x, y, half, 40), "подключать сами", "флешки, телефоны, камеры", ag.automount, Act::SBool("automount"));
        ui.toggle(R::new(x2, y, half, 40), "сразу открывать в файлах", "иначе — карточка «открыть»", ag.automount_open, Act::SBool("automount_open"));
        y += 46;
    }
    if here.files || here.agents {
        y = title(ui, b.x, y, b.w, "порталы");
        let mut x = b.x;
        if here.files {
            ui.toggle(R::new(x, y, half, 40), "диалог файлов yami-files", "выкл — диалог GTK", s.portal_files, Act::SBool("portal_files"));
            x = x2;
        }
        if here.agents {
            ui.toggle(R::new(x, y, half, 40), "выбор экрана для трансляций", "выкл — окно GNOME", ag.screencast, Act::SBool("agent_cast"));
        }
        y += 46;
    }
    if here.agents {
        y = keys_section(ui, &ag, b, y);
    }
    y = title(ui, b.x, y, b.w, "сеть");
    ui.toggle(R::new(b.x, y, half, 40), "обложки музыки из сети", "ссылки плеера; выкл — с диска", s.media_art_net, Act::SBool("media_art_net"));
    ui.toggle(R::new(x2, y, half, 40), "тексты песен из сети", "lrclib.net; выкл — плеер и .lrc", s.lyrics_net, Act::SBool("lyrics_net"));
    y += 46;
    // погода (#6): город или координаты для open-meteo.com, единицы
    let gf = st.field_focus == Some("weather_city");
    ui.field(R::new(b.x, y, half, 26), &st.weather_field, if s.weather_city.is_empty() { "погода: город или широта, долгота" } else { &s.weather_city }, gf, false, Act::SField("weather_city"));
    let units = if s.weather_units == "f" { "°F, mph" } else { "°C, км/ч" };
    crate::settings::opt_btn(ui, R::new(x2, y, half, 26), "погода", units, Act::SCycle("weather_units"));
    y += 44;
    ui.text_in(crate::font::PX, R::new(b.x, y, b.w, 20), "трей и пароли — после перезапуска; порталы — после входа", t.text_faint);
    y += 26;
    ui.button(R::new(b.x, y, 220, 28), "перезапустить шелл", "reboot", Tone::Plain, false, true, Act::SCycle("restart_shell"));
}

/// глобальные клавиши приложений: переключатель и кому разрешено (забыть — по кнопке)
fn keys_section(ui: &mut Ui, ag: &AgentsCfg, b: R, y: i32) -> i32 {
    let t = ui.t;
    let half = (b.w - 20) / 2;
    let mut y = title(ui, b.x, y, b.w, "клавиши приложений");
    ui.toggle(R::new(b.x, y, half, 40), "клавиши для всех окон", "рация Discord, OBS", ag.shortcuts, Act::SBool("agent_keys"));
    ui.wrap(crate::font::PX, R::new(b.x + half + 20, y + 2, half, 40), "клавишу меняют в настройках самого приложения", t.text_faint, 2);
    y += 46;
    let apps = key_apps();
    if apps.is_empty() {
        ui.text_in(crate::font::PX, R::new(b.x, y, b.w, 20), "пока ни одному приложению не разрешено", t.text_faint);
        return y + 26;
    }
    for (app, keys) in apps {
        let r = R::new(b.x, y, b.w, 30);
        ui.cv.fill(r, t.surface);
        ui.app_icon(&app, r.x + 8, r.cy() - 8, 16, 1.0);
        let fw = 110;
        let nw = ui.text_in(crate::font::PX, R::new(r.x + 32, r.y, (r.w - fw - 200).max(80), r.h), &app, t.text_hi);
        ui.text_in(crate::font::PX, R::new(r.x + 32 + nw + 14, r.y, r.right() - fw - 16 - (r.x + 46 + nw), r.h), &keys, t.text_dim);
        ui.button(R::new(r.right() - fw - 4, r.y + 3, fw, r.h - 6), "забыть", "trash", Tone::Ghost, false, true, Act::KeysForget(app.clone()));
        y += 34;
    }
    y + 6
}
