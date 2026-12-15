// Какой композитор под шеллом. Шелл думает словами niri (niri.rs: модель окон и столов, действия —
// JSON niri), а с остальными говорят переводчики: hypr.rs (Hyprland по его сокетам), sway.rs (sway и
// его родня по i3-ipc), wlr.rs (любой другой композитор на wlroots: окна по wlr-foreign-toplevel).
// Узнаётся по окружению сеанса: каждый композитор кладёт туда свой сокет.

use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Comp {
    #[default]
    Niri,
    Hyprland,
    Sway,
    /// любой другой (labwc, wayfire, river…): окна — по протоколу wlr-foreign-toplevel
    Other,
}

/// композитор этого сеанса (один на процесс: сеанс не меняется)
pub fn running() -> Comp {
    static C: OnceLock<Comp> = OnceLock::new();
    *C.get_or_init(|| detect(&|k| std::env::var(k).ok().filter(|v| !v.is_empty())))
}

fn detect(env: &dyn Fn(&str) -> Option<String>) -> Comp {
    if env("NIRI_SOCKET").is_some() {
        return Comp::Niri;
    }
    if env("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        return Comp::Hyprland;
    }
    if env("SWAYSOCK").is_some() || env("I3SOCK").is_some() {
        return Comp::Sway;
    }
    // ни одного сокета: из TTY, по ssh или композитор без своего IPC
    let d = env("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    if d.split(':').any(|x| x == "niri") || env("WAYLAND_DISPLAY").is_none() {
        Comp::Niri
    } else {
        Comp::Other
    }
}

/// имя для людей: «niri», «Hyprland», «sway», иначе то, что сеанс говорит о себе
pub fn name(c: Comp) -> String {
    match c {
        Comp::Niri => "niri".into(),
        Comp::Hyprland => "Hyprland".into(),
        Comp::Sway => "sway".into(),
        Comp::Other => std::env::var("XDG_CURRENT_DESKTOP").ok().and_then(|d| d.split(':').next().map(str::to_string)).filter(|d| !d.is_empty()).unwrap_or_else(|| "wlroots".into()),
    }
}

/// чей это сеанс: сокет niri, подпись Hyprland, сокет sway; у других пусто. Новый запуск композитора —
/// новый ключ: метки прошлого сеанса (замок, восстановление) по нему не в счёт
pub fn session_key() -> String {
    ["NIRI_SOCKET", "HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK", "I3SOCK"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or_default()
}

/// шелл — под niri (его форк, «стол», шторка для трансляций, обзор столов есть только там)
pub fn niri() -> bool {
    running() == Comp::Niri
}

/// шелл — под Hyprland (подсказки его словами: class окна, hyprctl, его конфиг)
pub fn hyprland() -> bool {
    running() == Comp::Hyprland
}

/// пока кнопка зажата, курсор считается от места, где поверхность стояла при нажатии (так у niri —
/// ClickGrab smithay — и у sway); Hyprland считает от того места, где она сейчас: тащить свою же
/// поверхность (виджет) надо от него, иначе она скачет туда-обратно
pub fn grab_keeps_origin() -> bool {
    running() != Comp::Hyprland
}

/// программа в PATH
pub fn installed(bin: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
}

/// запустить команду руками композитора: она не будет ребёнком шелла или CLI (обновление перезапускает
/// шелл и выходит само). Нет композитора с IPC — setsid
pub fn spawn_sh(cmd: &str) {
    use std::process::{Command, Stdio};
    let done = match running() {
        Comp::Niri => Command::new("niri").args(["msg", "action", "spawn-sh", "--", cmd]).stdin(Stdio::null()).stdout(Stdio::null()).status().is_ok_and(|s| s.success()),
        Comp::Hyprland => crate::hypr::exec(cmd),
        Comp::Sway => crate::sway::run(&format!("exec {}", crate::sway::quote(cmd))),
        Comp::Other => false,
    };
    if !done {
        let _ = Command::new("setsid").args(["-f", "sh", "-c", cmd]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

/// в фокусе игра или окно на весь экран: перезапуск шелла и панели подождут (для CLI и обновлений —
/// у шелла есть свой GameMode)
pub fn game_focused() -> bool {
    let (id, full) = match running() {
        Comp::Niri => {
            let Some(v) = crate::niri::request(&serde_json::json!("FocusedWindow")) else { return false };
            let w = &v["Ok"]["FocusedWindow"];
            // в IPC Window у niri нет поля is_fullscreen: сверяем tile_size с логическим размером FocusedOutput
            let full = crate::niri::request(&serde_json::json!("FocusedOutput")).is_some_and(|ov| {
                let o = &ov["Ok"]["FocusedOutput"];
                let (Some(tw), Some(th)) = (w["layout"]["tile_size"][0].as_f64(), w["layout"]["tile_size"][1].as_f64()) else { return false };
                let (Some(ow), Some(oh)) = (o["logical"]["width"].as_f64(), o["logical"]["height"].as_f64()) else { return false };
                ow > 0.0 && oh > 0.0 && (tw - ow).abs() < 2.0 && (th - oh).abs() < 2.0
            });
            (w["app_id"].as_str().unwrap_or("").to_string(), full)
        }
        Comp::Hyprland => {
            let Some(w) = crate::hypr::json("activewindow") else { return false };
            // fullscreen == 2 (fullscreen) или 3 (fullscreen + maximized)
            (w["class"].as_str().unwrap_or("").to_string(), (w["fullscreen"].as_i64().unwrap_or(0) & 2) != 0)
        }
        Comp::Sway => crate::sway::focused_app(),
        Comp::Other => return false,
    };
    id.starts_with("steam_app_") || id == "gamescope" || id == "org.vinegarhq.Sober" || id.ends_with(".exe") || full
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(vars: &[(&str, &str)]) -> Comp {
        let v: Vec<(String, String)> = vars.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        detect(&|k| v.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone()))
    }

    #[test]
    fn the_session_says_who_it_is() {
        assert_eq!(with(&[("NIRI_SOCKET", "/run/user/1000/niri.sock"), ("WAYLAND_DISPLAY", "wayland-1")]), Comp::Niri);
        assert_eq!(with(&[("HYPRLAND_INSTANCE_SIGNATURE", "abc"), ("WAYLAND_DISPLAY", "wayland-1")]), Comp::Hyprland);
        assert_eq!(with(&[("SWAYSOCK", "/run/user/1000/sway-ipc.sock"), ("WAYLAND_DISPLAY", "wayland-1")]), Comp::Sway);
        assert_eq!(with(&[("XDG_CURRENT_DESKTOP", "labwc:wlroots"), ("WAYLAND_DISPLAY", "wayland-0")]), Comp::Other);
        // из TTY: ни сокетов, ни дисплея — команды считают, что сеанс будет под niri
        assert_eq!(with(&[]), Comp::Niri);
    }
}
