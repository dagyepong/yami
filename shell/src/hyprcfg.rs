// Часть yami в конфиге Hyprland — как с niri (niricfg.rs): конфиг Hyprland твой, yami подключается одной
// строкой в начале (`yami hypr connect`, первая настройка, установщик), всё, что ниже, главнее. Своего
// конфига нет или это стартовый самого Hyprland (его текст вшит в бинарь, сверяется целиком) — yami кладёт
// свой стартовый, прежний — в копию рядом. Части — в ~/.config/yami/hypr, их пишет шелл:
//   yami.lua      его запускает hyprland.lua: включённые части и автозапуск шелла
//   look.lua      вид от yami: ввод, отступы, рамки, анимации, размытие (niriLook)
//   colors.lua cursor.lua   рамки в цветах палитры и курсор, их пишет recolor (niriColors)
//   rules.lua     размытие панелей, плавающие окна, игры, «не показывать в трансляциях» (niriRules)
//   binds.lua     клавиши и раскладки: из той же таблицы, что для niri, их пишет hyprkeys.rs (niriKeys)
// Hyprland ≥ 0.55 читает hyprland.lua (Lua: hl.bind, hl.window_rule…), старый — hyprland.conf; для
// старого те же части пишутся в .conf (`source =`). Ошибка в части не ломает твой конфиг: каждая часть
// и каждое сочетание запускаются под pcall, что не прошло — в уведомлении Hyprland.

use crate::config::Settings;
use crate::compcfg::{self, Mode, Other, Status};
use crate::hypr::{lua_str, Dialect};
use std::path::{Path, PathBuf};

/// части в порядке подключения: позже — главнее
const PARTS: [&str; 6] = ["look", "colors", "cursor", "rules", "binds", "monitors"];

fn part_on(s: &Settings, part: &str) -> bool {
    match part {
        "look" => s.niri_look,
        "colors" | "cursor" => s.niri_colors,
        "rules" => s.niri_rules,
        "binds" => s.niri_keys,
        "monitors" => s.niri_screens,
        _ => false,
    }
}

pub fn dir() -> PathBuf {
    crate::dirs::yami_dir().join("hypr")
}

fn hypr_dir() -> PathBuf {
    yami_px::paths::config_dir().join("hypr")
}

/// какой конфиг Hyprland прочтёт по файлам (без IPC)
pub(crate) fn file_dialect() -> Dialect {
    let d = hypr_dir();
    if d.join("hyprland.lua").exists() {
        return Dialect::Lua;
    }
    if d.join("hyprland.conf").exists() {
        return Dialect::Legacy;
    }
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let roots: Vec<PathBuf> = data.split(':').filter(|s| !s.is_empty()).map(|s| PathBuf::from(s).join("hypr")).collect();
    if roots.iter().any(|r| r.join("hyprland.lua").exists()) {
        return Dialect::Lua;
    }
    if roots.iter().any(|r| r.join("hyprland.conf").exists()) {
        return Dialect::Legacy;
    }
    Dialect::Lua
}

/// какой конфиг Hyprland прочтёт: в живой сессии Hyprland сверяемся с живым диалектом, иначе по файлам
pub fn dialect() -> Dialect {
    let d = hypr_dir();
    if d.join("hyprland.lua").exists() || d.join("hyprland.conf").exists() {
        return file_dialect();
    }
    if crate::comp::hyprland() {
        return crate::hypr::dialect();
    }
    file_dialect()
}

fn ext(d: Dialect) -> &'static str {
    match d {
        Dialect::Lua => "lua",
        Dialect::Legacy => "conf",
    }
}

/// конфиг Hyprland, который он прочтёт
pub fn config_path() -> PathBuf {
    hypr_dir().join(format!("hyprland.{}", ext(dialect())))
}

/// Hyprland стоит или под ним этот сеанс: тогда части пишутся вместе с частями niri (раз за процесс:
/// зовут на каждый шаг ползунка, а PATH — десяток stat)
pub fn wanted() -> bool {
    static W: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *W.get_or_init(|| crate::comp::hyprland() || crate::comp::installed("Hyprland") || crate::comp::installed("hyprland"))
}

/// записать, если другое; true — записано
fn put(p: &Path, text: &str) -> bool {
    if std::fs::read_to_string(p).ok().as_deref() == Some(text) {
        return false;
    }
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    crate::config::write_atomic(p, text).is_ok()
}

/// перечитать сейчас (экраны: откат после записи)
pub fn reload_now() {
    reload();
}

/// часть с экранами (settings → screens): какой вид читает запущенный Hyprland
pub fn monitors_path() -> PathBuf {
    dir().join(format!("monitors.{}", ext(crate::hypr::dialect())))
}

/// VRR экрана по нашей части: 2 — «в играх» (Hyprland: только на весь экран), None — экрана в ней нет
pub fn vrr_of(name: &str) -> Option<u8> {
    let t = std::fs::read_to_string(dir().join("monitors.lua")).ok()?;
    let l = t.lines().find(|l| l.contains(&format!("output = {}", lua_str(name))))?;
    let v = l.split("vrr = ").nth(1)?.chars().next()?.to_digit(10)?;
    Some(v.min(2) as u8)
}

/// экраны: оба вида; включённые сдвинуты так, чтобы схема начиналась в 0,0
pub fn write_monitors(outs: &[crate::displays::Out]) {
    let on: Vec<&crate::displays::Out> = outs.iter().filter(|o| o.on).collect();
    let mx = on.iter().map(|o| o.x).min().unwrap_or(0);
    let my = on.iter().map(|o| o.y).min().unwrap_or(0);
    const TR: [&str; 8] = ["normal", "90", "180", "270", "flipped", "flipped-90", "flipped-180", "flipped-270"];
    let mut lua = head(Dialect::Lua, "screens (settings → screens)");
    let mut conf = head(Dialect::Legacy, "screens (settings → screens)");
    for o in outs {
        if !o.on {
            lua += &format!("hl.monitor({{ output = {}, disabled = true }})\n", lua_str(&o.name));
            conf += &format!("monitor = {}, disable\n", o.name);
            continue;
        }
        let m = o.modes.get(o.mode).cloned().unwrap_or_default();
        let mode = if m.w > 0 && m.h > 0 { format!("{}x{}@{:.2}", m.w, m.h, m.mhz as f64 / 1000.0) } else { "preferred".to_string() };
        let sc = if o.scale.is_finite() && o.scale > 0.0 { o.scale } else { 1.0 };
        let pos = format!("{}x{}", o.x - mx, o.y - my);
        let tr = TR.iter().position(|t| *t == o.transform).unwrap_or(0);
        lua += &format!("hl.monitor({{ output = {}, mode = \"{mode}\", position = \"{pos}\", scale = {sc}, transform = {tr}, vrr = {} }})\n", lua_str(&o.name), o.vrr);
        conf += &format!("monitor = {}, {mode}, {pos}, {sc}, transform, {tr}, vrr, {}\n", o.name, o.vrr);
    }
    let d = dir();
    let a = put(&d.join("monitors.lua"), &lua);
    let b = put(&d.join("monitors.conf"), &conf);
    // части включаются в yami.lua по настройкам: экраны записали — их часть должна быть в списке
    let set = Settings::load();
    for dl in [Dialect::Lua, Dialect::Legacy] {
        put(&d.join(format!("yami.{}", ext(dl))), &entry(&set, dl));
    }
    if a || b {
        reload();
    }
}

/// запущенный Hyprland перечитывает конфиг: dofile-части сам он не видит
pub(crate) fn reload() {
    if crate::comp::running() == crate::comp::Comp::Hyprland {
        let _ = crate::hypr::request("reload");
    }
}

pub(crate) fn head(d: Dialect, what: &str) -> String {
    let c = if d == Dialect::Lua { "--" } else { "#" };
    format!("{c} yami: {what}, written by yami-shell. Do not edit: it is rewritten; your own lines go in your Hyprland config.\n")
}

// ── части ────────────────────────────────────────────────────────────────────

/// yami.lua / yami.conf: включённые части и автозапуск
fn entry(set: &Settings, d: Dialect) -> String {
    let mut t = head(d, "the parts switched on in settings → system → compositor, and the shell's autostart");
    let start = "n=0; until yami-shell; do n=$((n+1)); [ $n -ge 10 ] && break; sleep 1; done";
    let clip = ["wl-paste --type text --watch cliphist store", "wl-paste --type image --watch cliphist store"];
    match d {
        Dialect::Lua => {
            // шелл и модули живут в ~/.local/bin, а PATH сеанса (вход через bash на Arch) его может не знать
            t.push_str("local home = os.getenv(\"HOME\") or \"\"\nlocal path = os.getenv(\"PATH\") or \"/usr/bin\"\nif not (\":\" .. path .. \":\"):find(\":\" .. home .. \"/.local/bin:\", 1, true) then hl.env(\"PATH\", home .. \"/.local/bin:\" .. path) end\n");
            if set.game_ntsync && std::path::Path::new("/dev/ntsync").exists() {
                t.push_str("hl.env(\"PROTON_USE_NTSYNC\", \"1\")\n");
            }
            if set.game_cache {
                t.push_str("hl.env(\"__GL_SHADER_DISK_CACHE_SKIP_CLEANUP\", \"1\")\nhl.env(\"MESA_SHADER_CACHE_MAX_SIZE\", \"12G\")\n");
            }
            t.push_str("local cfg = os.getenv(\"XDG_CONFIG_HOME\")\nif not cfg or cfg:sub(1, 1) ~= \"/\" then cfg = home .. \"/.config\" end\nlocal dir = cfg .. \"/yami/hypr/\"\n");
            t.push_str("local function part(name)\n    local f = io.open(dir .. name, \"r\")\n    if not f then return end\n    f:close()\n    local ok, e = pcall(dofile, dir .. name)\n    if not ok then hl.notification.create({ text = \"yami \" .. name .. \": \" .. tostring(e), timeout = 10000 }) end\nend\n");
            for p in PARTS.iter().filter(|p| part_on(set, p)) {
                t.push_str(&format!("part(\"{p}.lua\")\n"));
            }
            t.push_str(LOCK_RESTORE_LUA);
            t.push_str("\n-- the shell (a second copy exits by itself) and the clipboard history\nhl.on(\"hyprland.start\", function()\n");
            for c in std::iter::once(start).chain(clip) {
                t.push_str(&format!("    hl.exec_cmd({})\n", lua_str(c)));
            }
            t.push_str("end)\n");
        }
        Dialect::Legacy => {
            let base = dir();
            if set.game_ntsync && std::path::Path::new("/dev/ntsync").exists() {
                t.push_str("env = PROTON_USE_NTSYNC,1\n");
            }
            if set.game_cache {
                t.push_str("env = __GL_SHADER_DISK_CACHE_SKIP_CLEANUP,1\nenv = MESA_SHADER_CACHE_MAX_SIZE,12G\n");
            }
            // source файла, которого нет, — ошибка конфига: только те, что уже лежат (путь от XDG_CONFIG_HOME)
            for p in PARTS.iter().filter(|p| part_on(set, p) && base.join(format!("{p}.conf")).exists()) {
                t.push_str(&format!("source = {}\n", base.join(format!("{p}.conf")).display()));
            }
            t.push_str(LOCK_RESTORE_CONF);
            t.push_str("\n# the shell (a second copy exits by itself) and the clipboard history; ~/.local/bin first\n");
            for c in std::iter::once(start).chain(clip) {
                t.push_str(&format!("exec-once = export PATH=\"$HOME/.local/bin:$PATH\"; {c}\n"));
            }
        }
    }
    t
}

/// замок экрана переживает перезапуск шелла (обновление, msg restart) и его падение: как niri, Hyprland
/// держит сеанс запертым и отдаёт замок новому шеллу (lock.rs `was_locked` запирает снова). Без этого
/// он показывает «lockscreen app died», и отпереть можно только из tty
const LOCK_RESTORE_LUA: &str = "\n-- a restarted shell takes the screen lock back, as under niri\npcall(hl.config, { misc = { allow_session_lock_restore = true } })\n";
const LOCK_RESTORE_CONF: &str = "\n# a restarted shell takes the screen lock back, as under niri\nmisc {\n    allow_session_lock_restore = true\n}\n";

/// вид yami: ввод как у niri yami, отступы и рамка из настроек (settings → windows), без теней и логотипа
fn look(set: &Settings, d: Dialect) -> String {
    let g = set.num("win_gap");
    let (top, right, bottom, left) = (set.num("win_top"), set.num("win_right"), set.num("win_bottom"), set.num("win_left"));
    let border = set.num("win_border");
    let radius = set.num("win_radius");
    let blur = set.blur_on() || set.blur_term();
    let anim = set.anim();
    let follow = u8::from(set.focus_follows_mouse && !set.stacking);
    let (tap, nat) = (set.touchpad_tap, set.touchpad_natural);
    let mut t = head(d, "its look of Hyprland: input, gaps, borders, animations, blur");
    match d {
        Dialect::Lua => t.push_str(&format!(
            "hl.config({{\n    input = {{ repeat_delay = 250, repeat_rate = 45, numlock_by_default = true, accel_profile = \"flat\", follow_mouse = {follow},\n        touchpad = {{ tap_to_click = {tap}, natural_scroll = {nat} }} }},\n    general = {{ gaps_in = {gi}, gaps_out = {{ top = {top}, right = {right}, bottom = {bottom}, left = {left} }}, border_size = {border}, allow_tearing = {tear} }},\n    decoration = {{ rounding = {radius}, shadow = {{ enabled = false }}, blur = {{ enabled = {blur}, size = 4, passes = 3, noise = 0.03, vibrancy = 0.2 }} }},\n    animations = {{ enabled = {anim} }},\n    misc = {{ disable_hyprland_logo = true, disable_splash_rendering = true, force_default_wallpaper = 0 }},\n    xwayland = {{ force_zero_scaling = true }},\n}})\n",
            gi = (g / 2).max(0),
            tear = set.game_tearing,
        )),
        Dialect::Legacy => t.push_str(&format!(
            "input {{\n    repeat_delay = 250\n    repeat_rate = 45\n    numlock_by_default = true\n    accel_profile = flat\n    follow_mouse = {follow}\n    touchpad {{\n        tap-to-click = {tap}\n        natural_scroll = {nat}\n    }}\n}}\ngeneral {{\n    gaps_in = {gi}\n    gaps_out = {top},{right},{bottom},{left}\n    border_size = {border}\n    allow_tearing = {tear}\n}}\ndecoration {{\n    rounding = {radius}\n    shadow {{\n        enabled = false\n    }}\n    blur {{\n        enabled = {blur}\n        size = 4\n        passes = 3\n        noise = 0.03\n        vibrancy = 0.2\n    }}\n}}\nanimations {{\n    enabled = {anim}\n}}\nmisc {{\n    disable_hyprland_logo = true\n    disable_splash_rendering = true\n    force_default_wallpaper = 0\n}}\nxwayland {{\n    force_zero_scaling = true\n}}\n",
            gi = (g / 2).max(0),
            tear = set.game_tearing,
        )),
    }
    if anim {
        t.push_str(&anims(d));
    }
    t
}

/// анимации: окна двигаются и меняют размер на пружинах, как у niri (плавно, без рывков на Win+F), с лёгкой
/// отдачей, как любят у Hyprland; появляются быстро; столы листаются по вертикали; панели yami (слои)
/// Hyprland не трогает — их растворение по сетке Байера рисует сам шелл
fn anims(d: Dialect) -> String {
    // кривые Безье (имя, x0, y0, x1, y1) и пружины (имя, масса, жёсткость, затухание; затухание 2·√k — без отдачи)
    const CURVES: [(&str, f32, f32, f32, f32); 2] = [("yamiOut", 0.23, 1.0, 0.32, 1.0), ("yamiLin", 0.0, 0.0, 1.0, 1.0)];
    const SPRINGS: [(&str, f32, f32, f32); 3] = [("yamiWin", 1.0, 700.0, 46.0), ("yamiPop", 1.0, 800.0, 50.0), ("yamiWs", 1.0, 1000.0, 63.0)];
    // (часть, вкл, скорость в 100 мс, кривая или пружина, стиль)
    const ANIMS: [(&str, bool, f32, &str, &str); 13] = [
        ("global", true, 3.0, "yamiOut", ""),
        ("windows", true, 4.0, "yamiWin", ""),
        ("windowsIn", true, 3.5, "yamiPop", "popin 88%"),
        ("windowsOut", true, 1.5, "yamiLin", "popin 92%"),
        ("windowsMove", true, 4.0, "yamiWin", ""),
        ("fadeIn", true, 1.6, "yamiOut", ""),
        ("fadeOut", true, 1.5, "yamiLin", ""),
        ("border", true, 2.0, "yamiOut", ""),
        ("workspaces", true, 4.0, "yamiWs", "slidevert"),
        ("specialWorkspace", true, 2.0, "yamiOut", "fade"),
        ("layers", false, 1.0, "yamiLin", ""),
        ("fadeLayers", false, 1.0, "yamiLin", ""),
        ("zoomFactor", true, 3.0, "yamiOut", ""),
    ];
    let spring = |c: &str| SPRINGS.iter().any(|s| s.0 == c);
    let mut t = String::new();
    match d {
        Dialect::Lua => {
            t.push_str("local function curve(name, spec) pcall(hl.curve, name, spec) end\nlocal function anim(spec) local ok, e = pcall(hl.animation, spec) if not ok then hl.notification.create({ text = \"yami animations: \" .. tostring(e), timeout = 10000 }) end end\n");
            for (n, x0, y0, x1, y1) in CURVES {
                t.push_str(&format!("curve(\"{n}\", {{ type = \"bezier\", points = {{ {{{x0}, {y0}}}, {{{x1}, {y1}}} }} }})\n"));
            }
            for (n, m, k, c) in SPRINGS {
                t.push_str(&format!("curve(\"{n}\", {{ type = \"spring\", mass = {m}, stiffness = {k}, damping = {c} }})\n"));
            }
            for (leaf, on, speed, curve, style) in ANIMS {
                let style = if style.is_empty() { String::new() } else { format!(", style = \"{style}\"") };
                let kind = if spring(curve) { "spring" } else { "bezier" };
                t.push_str(&format!("anim({{ leaf = \"{leaf}\", enabled = {on}, speed = {speed}, {kind} = \"{curve}\"{style} }})\n"));
            }
        }
        Dialect::Legacy => {
            // старый конфиг пружин не знает: те же места на кривой без отдачи
            t.push_str("animations {\n");
            for (n, x0, y0, x1, y1) in CURVES {
                t.push_str(&format!("    bezier = {n}, {x0}, {y0}, {x1}, {y1}\n"));
            }
            for (leaf, on, speed, curve, style) in ANIMS {
                let style = if style.is_empty() { String::new() } else { format!(", {style}") };
                // у пружин скорость — потолок, у кривой — длительность: не дольше 300 мс
                let (curve, speed) = if spring(curve) { ("yamiOut", speed.min(3.0)) } else { (curve, speed) };
                t.push_str(&format!("    animation = {leaf}, {}, {speed}, {curve}{style}\n", if on { 1 } else { 0 }));
            }
            t.push_str("}\n");
        }
    }
    t
}

/// rgb(…) для Hyprland из «#rrggbb»
fn rgb(hex: &str) -> String {
    let h: String = hex.trim_start_matches('#').chars().filter(|c| c.is_ascii_hexdigit()).take(6).collect();
    format!("rgb({})", if h.len() == 6 { h } else { "888888".into() })
}

/// рамки в цветах палитры (recolor: activе — акцент, неактивная — цвет рамок, срочная — яркий)
pub fn colors(cfg: &Path, accent: &str, border: &str, bright: &str) {
    if !wanted() {
        return;
    }
    let d = cfg.join("yami/hypr");
    let had_conf = d.join("colors.conf").exists();
    let a = put(&d.join("colors.lua"), &format!("{}hl.config({{ general = {{ col = {{ active_border = {}, inactive_border = {} }} }}, group = {{ col = {{ border_active = {}, border_inactive = {} }} }} }})\n-- urgent: {}\n", head(Dialect::Lua, "border colours of the palette"), lua_str(&rgb(accent)), lua_str(&rgb(border)), lua_str(&rgb(accent)), lua_str(&rgb(border)), rgb(bright)));
    let b = put(&d.join("colors.conf"), &format!("{}general {{\n    col.active_border = {}\n    col.inactive_border = {}\n}}\n", head(Dialect::Legacy, "border colours of the palette"), rgb(accent), rgb(border)));
    if !had_conf && d.join("colors.conf").exists() {
        let _ = put(&d.join("yami.conf"), &entry(&Settings::load(), Dialect::Legacy));
    }
    if a || b {
        reload();
    }
}

/// курсор (recolor): тема и размер для Hyprland и его программ; None — «не трогать»
pub fn cursor(cfg: &Path, theme: Option<(&str, i32)>) {
    if !wanted() {
        return;
    }
    let d = cfg.join("yami/hypr");
    let had_conf = d.join("cursor.conf").exists();
    let Some((name, size)) = theme else {
        let _ = std::fs::remove_file(d.join("cursor.lua"));
        let _ = std::fs::remove_file(d.join("cursor.conf"));
        // убираем source = .../cursor.conf из yami.conf, чтобы Hyprland Legacy не ругался на пропавший файл
        if had_conf {
            let _ = put(&d.join("yami.conf"), &entry(&Settings::load(), Dialect::Legacy));
            reload();
        }
        return;
    };
    let _ = put(&d.join("cursor.lua"), &format!("{}hl.env(\"XCURSOR_THEME\", {})\nhl.env(\"XCURSOR_SIZE\", \"{size}\")\nhl.env(\"HYPRCURSOR_SIZE\", \"{size}\")\n", head(Dialect::Lua, "the cursor"), lua_str(name)));
    let conf_name = name.replace(['\n', '\r'], "").replace('#', "##");
    let _ = put(&d.join("cursor.conf"), &format!("{}env = XCURSOR_THEME,{conf_name}\nenv = XCURSOR_SIZE,{size}\nenv = HYPRCURSOR_SIZE,{size}\n", head(Dialect::Legacy, "the cursor")));
    if !had_conf && d.join("cursor.conf").exists() {
        let _ = put(&d.join("yami.conf"), &entry(&Settings::load(), Dialect::Legacy));
    }
    // запущенному Hyprland — сразу (env действует только на программы, что запустятся потом)
    if crate::comp::running() == crate::comp::Comp::Hyprland && !name.contains(' ') {
        let _ = crate::hypr::request(&format!("setcursor {name} {size}"));
    }
}

/// одно правило окон: что ищем (class/title → регулярка) и что делаем
struct Rule {
    class: Vec<String>,
    title: Vec<String>,
    does: Vec<(&'static str, String)>,
}

fn alt(v: &[String]) -> Option<String> {
    (!v.is_empty()).then(|| if v.len() == 1 { v[0].clone() } else { format!("({})", v.join("|")) })
}

/// правила: размытие панелей шелла, плавающие окна, игры, спрятанное из трансляций (как rules.kdl niri)
fn rules(set: &Settings, d: Dialect, curtain: bool) -> String {
    let mut r: Vec<Rule> = vec![];
    let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // диалоги и мелкие окна настройки — плавающими (как base.kdl niri)
    r.push(Rule { class: ids(&["^org\\.pulseaudio\\.pavucontrol$", "^nm-connection-editor$", "^xdg-desktop-portal", "^yami-files-pick$"]), title: vec![], does: vec![("float", "true".into())] });
    r.push(Rule { class: vec![], title: ids(&["^(Open|Save|Открыть|Сохранить)( (File|Files|Folder|As|Image)| (файл|файлы|папку|как))?(…|\\.\\.\\.)?$"]), does: vec![("float", "true".into()), ("center", "true".into())] }); // i18n-ok
    if set.float_media {
        let mut c = ids(&["^yami-view$", "^yami-play$", "^imv$", "^feh$", "^nsxiv$", "^sxiv$", "^org\\.gnome\\.Loupe$", "^org\\.gnome\\.eog$", "^org\\.kde\\.gwenview$", "^qimgv$", "^swayimg$", "^mpv$", "^vlc$", "^org\\.gnome\\.Showtime$"]);
        c.sort();
        r.push(Rule { class: c, title: vec![], does: vec![("float", "true".into()), ("center", "true".into())] });
    }
    if set.float_pip {
        r.push(Rule { class: vec![], title: ids(&["^(Picture-in-Picture|Картинка в картинке)$"]), does: vec![("float", "true".into()), ("pin", "true".into())] }); // i18n-ok
    }
    let extra = crate::games::id_regexes(&set.float_apps);
    if !extra.is_empty() {
        r.push(Rule { class: extra, title: vec![], does: vec![("float", "true".into())] });
    }
    // игры: на весь экран, без рамки и скруглений, разрывы кадра по желанию (general.allow_tearing — в look)
    let mut games = ids(&["^steam_app_", "^gamescope$"]);
    games.extend(crate::games::id_regexes(&set.game_apps));
    let mut g = vec![("border_size", "0".into()), ("rounding", "0".into())];
    if set.game_fullscreen {
        g.push(("fullscreen", "true".into()));
    }
    if set.game_tearing {
        g.push(("immediate", "true".into()));
    }
    r.push(Rule { class: games, title: vec![], does: g });
    // шторка опущена: у Hyprland нет слоя «только для трансляций» — все окна из трансляций прочь
    if curtain {
        r.push(Rule { class: vec![".*".into()], title: vec![], does: vec![("no_screen_share", "true".into())] });
    }
    let hide = crate::games::id_regexes(&set.cast_hide);
    if !hide.is_empty() {
        r.push(Rule { class: hide, title: vec![], does: vec![("no_screen_share", "true".into())] });
    }
    // слои шелла: размытие под панелями (прозрачные поля под тенью — не размывать), уведомления — не в трансляции
    let blur_ns = "^yami-(bar|dock|popup|menu|launcher|power|settings|walls|osd|notif|widget|reply|title)$";
    let mut layers: Vec<(String, Vec<(&str, String)>)> = vec![];
    if set.blur_on() {
        layers.push((blur_ns.into(), vec![("blur", "true".into()), ("ignore_alpha", "0.3".into())]));
    }
    // значок «шторка опущена» — только для тебя (как hide-from у niri, curtain.rs)
    let unseen = if set.notif_cast { format!("^{}$", crate::curtain::BADGE_NS) } else { format!("^(yami-notif|yami-osd|{})$", crate::curtain::BADGE_NS) };
    layers.push((unseen, vec![("no_screen_share", "true".into())]));
    // появление и уход панелей рисует сам шелл; анимация слоёв Hyprland (если она в твоём конфиге)
    // задвоила бы их и тянула бы перетаскиваемый виджет за курсором с опозданием
    layers.push(("^yami-".into(), vec![("no_anim", "true".into())]));
    let term = "^(kitty|foot|Alacritty|org\\.wezfurlong\\.wezterm|com\\.mitchellh\\.ghostty)$";
    let mut t = head(d, "window and layer rules (settings → look, windows, games)");
    match d {
        Dialect::Lua => {
            t.push_str("local function rule(spec) local ok, e = pcall(hl.window_rule, spec) if not ok then hl.notification.create({ text = \"yami rules: \" .. tostring(e), timeout = 10000 }) end end\n");
            t.push_str("local function layer(spec) local ok, e = pcall(hl.layer_rule, spec) if not ok then hl.notification.create({ text = \"yami rules: \" .. tostring(e), timeout = 10000 }) end end\n");
            for x in &r {
                let mut m = vec![];
                if let Some(c) = alt(&x.class) {
                    m.push(format!("class = {}", lua_str(&c)));
                }
                if let Some(c) = alt(&x.title) {
                    m.push(format!("title = {}", lua_str(&c)));
                }
                let does: Vec<String> = x.does.iter().map(|(k, v)| format!("{k} = {v}")).collect();
                t.push_str(&format!("rule({{ match = {{ {} }}, {} }})\n", m.join(", "), does.join(", ")));
            }
            for (ns, does) in &layers {
                let does: Vec<String> = does.iter().map(|(k, v)| format!("{k} = {v}")).collect();
                t.push_str(&format!("layer({{ match = {{ namespace = {} }}, {} }})\n", lua_str(ns), does.join(", ")));
            }
            if !set.blur_term() {
                t.push_str(&format!("rule({{ match = {{ class = {} }}, no_blur = true }})\n", lua_str(term)));
            }
        }
        Dialect::Legacy => {
            for x in &r {
                let mut m = vec![];
                if let Some(c) = alt(&x.class) {
                    m.push(format!("class:{}", c.replace('#', "\\#")));
                }
                if let Some(c) = alt(&x.title) {
                    m.push(format!("title:{}", c.replace('#', "\\#")));
                }
                for (k, v) in &x.does {
                    let name = match *k {
                        "border_size" => format!("bordersize {v}"),
                        "no_screen_share" => "noscreenshare".into(),
                        "fullscreen" | "float" | "center" | "pin" | "immediate" => k.to_string(),
                        _ => format!("{k} {v}"),
                    };
                    t.push_str(&format!("windowrulev2 = {name}, {}\n", m.join(", ")));
                }
            }
            for (ns, does) in &layers {
                for (k, v) in does {
                    let name = match *k {
                        "ignore_alpha" => format!("ignorealpha {v}"),
                        "no_anim" => "noanim".into(),
                        "no_screen_share" => "noscreenshare".into(),
                        _ => k.to_string(),
                    };
                    t.push_str(&format!("layerrule = {name}, {ns}\n"));
                }
            }
            if !set.blur_term() {
                t.push_str(&format!("windowrulev2 = noblur, class:{term}\n"));
            }
        }
    }
    t
}

/// все части обоих видов (какой прочтёт Hyprland, решает его версия); только когда Hyprland есть.
/// curtain — шторка для трансляций опущена
pub fn write(set: &Settings, curtain: bool) {
    if wanted() && write_parts(set, curtain) {
        reload();
    }
}

/// только клавиши (settings → keys, «стол» ↔ «лента»): правила не трогаем — в них опущенная шторка,
/// о которой здесь не знают
pub fn write_binds(set: &Settings) {
    if !wanted() {
        return;
    }
    let d = dir();
    let mut changed = false;
    for dl in [Dialect::Lua, Dialect::Legacy] {
        changed |= put(&d.join(format!("binds.{}", ext(dl))), &crate::hyprkeys::binds(set, dl));
    }
    if changed {
        reload();
    }
}

/// экраны, как их настроили для niri (~/.config/yami/niri/outputs.kdl): режим, масштаб, место, поворот, VRR.
/// Без них Hyprland берёт масштаб сам (на ноутбуке 1.5), и пиксельный шелл с программами мылятся
fn niri_outputs() -> Vec<crate::displays::Out> {
    std::fs::read_to_string(crate::dirs::niri_dir().join("outputs.kdl")).map(|t| parse_niri_outputs(&t)).unwrap_or_default()
}

fn parse_niri_outputs(t: &str) -> Vec<crate::displays::Out> {
    let mut outs: Vec<crate::displays::Out> = vec![];
    for l in t.lines().map(str::trim) {
        let q = |l: &str| l.split('"').nth(1).map(str::to_string);
        if l.starts_with("output ") {
            if let Some(name) = q(l) {
                outs.push(crate::displays::Out { name, on: true, scale: 1.0, transform: "normal".into(), ..Default::default() });
            }
            continue;
        }
        let Some(o) = outs.last_mut() else { continue };
        if l == "off" {
            o.on = false;
        } else if l.starts_with("mode ") {
            let Some(m) = q(l) else { continue };
            let (wh, r) = m.split_once('@').unwrap_or((&m, "60"));
            let Some((w, h)) = wh.split_once('x') else { continue };
            let (Ok(w), Ok(h)) = (w.parse(), h.parse()) else { continue };
            let mhz = (r.parse::<f64>().unwrap_or(60.0) * 1000.0).round() as i32;
            o.modes = vec![crate::displays::Mode { w, h, mhz, pref: false }];
            o.mode = 0;
        } else if let Some(v) = l.strip_prefix("scale ") {
            o.scale = v.trim().parse().unwrap_or(1.0);
        } else if l.starts_with("transform ") {
            o.transform = q(l).unwrap_or_else(|| "normal".into());
        } else if let Some(v) = l.strip_prefix("position ") {
            for kv in v.split_whitespace() {
                match kv.split_once('=') {
                    Some(("x", n)) => o.x = n.parse().unwrap_or(0),
                    Some(("y", n)) => o.y = n.parse().unwrap_or(0),
                    _ => {}
                }
            }
        } else if l.starts_with("variable-refresh-rate") {
            o.vrr = if l.contains("on-demand=true") { 2 } else { 1 };
        }
    }
    // без режима Hyprland не поймёт строку: такие экраны — на его выбор
    outs.retain(|o| !o.on || !o.modes.is_empty());
    outs
}

fn write_parts(set: &Settings, curtain: bool) -> bool {
    let d = dir();
    let mut changed = false;
    // своих экранов для Hyprland ещё нет (settings → screens их не писали) — как в niri
    if !d.join("monitors.lua").exists() {
        let outs = niri_outputs();
        if !outs.is_empty() {
            write_monitors(&outs);
        }
    }
    for dl in [Dialect::Lua, Dialect::Legacy] {
        let e = ext(dl);
        changed |= put(&d.join(format!("look.{e}")), &look(set, dl));
        changed |= put(&d.join(format!("rules.{e}")), &rules(set, dl, curtain));
        changed |= put(&d.join(format!("binds.{e}")), &crate::hyprkeys::binds(set, dl));
        // последним: старый вид подключает только те части, что уже лежат
        changed |= put(&d.join(format!("yami.{e}")), &entry(set, dl));
    }
    changed
}

// ── подключение (общее с niri — в compcfg.rs) ─────────────────────────────────

const BLOCK_HEAD_LUA: &str = "-- yami: its look, keys, window rules, colours and autostart (~/.config/yami/hypr).\n-- What you write below wins. `yami hypr disconnect` takes these lines out.\n";
const BLOCK_HEAD_CONF: &str = "# yami: its look, keys, window rules, colours and autostart (~/.config/yami/hypr).\n# What you write below wins. `yami hypr disconnect` takes these lines out.\n";

fn comment(d: Dialect) -> &'static str {
    match d {
        Dialect::Lua => "--",
        Dialect::Legacy => "#",
    }
}

fn block_head(d: Dialect) -> &'static str {
    match d {
        Dialect::Lua => BLOCK_HEAD_LUA,
        Dialect::Legacy => BLOCK_HEAD_CONF,
    }
}

fn our_line(d: Dialect) -> String {
    match d {
        // XDG_CONFIG_HOME пустой или не абсолютный — не в счёт (как у yami_px::paths::config_dir)
        Dialect::Lua => "do local c = os.getenv(\"XDG_CONFIG_HOME\") if not c or c:sub(1, 1) ~= \"/\" then c = (os.getenv(\"HOME\") or \"\") .. \"/.config\" end local ok, e = pcall(dofile, c .. \"/yami/hypr/yami.lua\") if not ok then hl.notification.create({ text = \"yami: \" .. tostring(e), timeout = 10000 }) end end".into(),
        Dialect::Legacy => format!("source = {}", dir().join("yami.conf").display()),
    }
}

fn is_our_line(l: &str) -> bool {
    l.contains("/yami/hypr/yami.lua") || (l.trim_start().starts_with("source") && l.contains("yami/hypr/yami.conf"))
}

pub fn connected(text: &str) -> bool {
    text.lines().any(|l| is_our_line(l) && !l.trim_start().starts_with("--") && !l.trim_start().starts_with('#'))
}

/// стартовый конфиг: строка yami, монитор «как есть» и место для своего
fn start_config(d: Dialect) -> String {
    match d {
        Dialect::Lua => format!("-- Hyprland config. yami's part comes first; your own lines go below it and win.\n-- https://wiki.hypr.land/configuring/\n\n{BLOCK_HEAD_LUA}{}\n\nhl.monitor({{ output = \"\", mode = \"preferred\", position = \"auto\", scale = \"auto\" }})\n\n-- your lines\n", our_line(d)),
        Dialect::Legacy => format!("# Hyprland config. yami's part comes first; your own lines go below it and win.\n\n{BLOCK_HEAD_CONF}{}\n\nmonitor = , preferred, auto, auto\n\n# your lines\n", our_line(d)),
    }
}

fn insert_block(text: &str, d: Dialect) -> String {
    compcfg::insert_block(text, comment(d), block_head(d), &our_line(d))
}

/// конфиг — тот, что Hyprland пишет при первом запуске, без единой правки (его текст есть в бинаре)
fn hypr_default(text: &str) -> bool {
    // Hyprland пишет пример со своей шапкой «AUTOGENERATED HYPRLAND CONFIG» (и строкой autogenerated = true,
    // пока её не убрали): шапка — тоже из бинаря, сравнивается то, что под ней
    let mut first = text.trim_start();
    while let Some(l) = first.lines().next() {
        let t = l.trim();
        if t.starts_with("-- -- --") || t.contains("AUTOGENERATED HYPRLAND CONFIG") || t.contains("EDIT THIS CONFIG ACCORDING") || t.starts_with("hl.config({ autogenerated = true })") {
            first = first[l.len()..].trim_start();
        } else {
            break;
        }
    }
    if !(first.starts_with("-- This is an example Hyprland") || first.starts_with("# #######") || first.starts_with("# This is an example Hyprland")) {
        return false;
    }
    hyprland_exe().is_some_and(|e| compcfg::file_contains(&e, first.as_bytes()))
}

fn hyprland_exe() -> Option<PathBuf> {
    compcfg::exe("Hyprland").or_else(|| compcfg::exe("hyprland"))
}

fn off_mark() -> PathBuf {
    crate::config::state_dir().join("hypr-off")
}

/// Hyprland сам проверяет конфиг (`--verify-config`); нет Hyprland — не проверить
fn validate(cfg: &Path) -> Result<(), String> {
    let Some(h) = hyprland_exe() else { return Ok(()) };
    let Ok(o) = std::process::Command::new(h).arg("--verify-config").arg("-c").arg(cfg).output() else { return Ok(()) };
    let all = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
    // итог — после «Config parsing result:»; выше журнал запуска с путями (в имени папки может быть «error»)
    let res = all.rsplit_once("Config parsing result:").map(|(_, r)| r).unwrap_or(&all);
    if o.status.success() && (res.contains("config ok") || !res.to_lowercase().contains("error")) {
        return Ok(());
    }
    let tail: Vec<&str> = res.lines().filter(|l| !l.trim().is_empty()).collect();
    Err(tail[tail.len().saturating_sub(4)..].join("\n"))
}

/// файл, который правится (за ссылкой — настоящий; собранный Nix — только подсказка)
fn real_config() -> Result<PathBuf, String> {
    compcfg::real_config(&config_path(), &our_line(dialect()))
}

/// подключить yami к конфигу Hyprland; Ok — что сделано (для человека)
pub fn connect(mode: Mode) -> Result<String, String> {
    crate::dirs::migrate();
    let d = dialect();
    // части нужны и тогда, когда Hyprland ещё не в PATH (поставят позже)
    write_parts(&Settings::load(), false);
    let cfg = real_config()?;
    let old = std::fs::read_to_string(&cfg).ok();
    if mode != Mode::Replace && old.as_deref().is_some_and(connected) {
        let _ = std::fs::remove_file(off_mark());
        return Ok(crate::tf!("yami уже подключён к {}", "yami is already in {}", "o yami já está em {}", yami_px::paths::pretty(&cfg)));
    }
    let fresh = match (&old, mode) {
        (None, _) | (Some(_), Mode::Replace) => true,
        (Some(t), Mode::Auto) => hypr_default(t),
        (Some(_), Mode::Insert) => false,
    };
    let text = if fresh { start_config(d) } else { insert_block(old.as_deref().unwrap_or(""), d) };
    let saved = match old.as_deref() {
        Some(t) => Some(compcfg::backup(&cfg, t)?),
        None => None,
    };
    compcfg::write_checked(&cfg, old.as_deref(), &text, validate).map_err(|e| crate::tf!("Hyprland не принял конфиг, всё как было:\n{}", "Hyprland rejected the config, nothing changed:\n{}", "o Hyprland recusou a configuração, nada mudou:\n{}", e))?;
    let _ = std::fs::remove_file(off_mark());
    Ok(compcfg::connected_note(fresh, &cfg, saved.as_deref()))
}

/// остался ли только стартовый шаблон yami (без пользовательских строк ниже monitor)
fn is_only_start_template(text: &str, d: Dialect) -> bool {
    let c = comment(d);
    let def_mon = match d {
        Dialect::Lua => "hl.monitor({ output = \"\", mode = \"preferred\", position = \"auto\", scale = \"auto\" })",
        Dialect::Legacy => "monitor = , preferred, auto, auto",
    };
    text.lines().all(|l| {
        let t = l.trim();
        t.is_empty() || t.starts_with(c) || t == def_mon
    })
}

/// убрать строку yami из конфигов Hyprland (оба возможных файла: hyprland.lua и hyprland.conf)
pub fn disconnect() -> Result<String, String> {
    let base = yami_px::paths::config_dir().join("hypr");
    let mut targets: Vec<(PathBuf, Dialect)> = vec![(base.join("hyprland.lua"), Dialect::Lua), (base.join("hyprland.conf"), Dialect::Legacy)];
    // если основной путь задан через real_config() иначе — убедимся, что он в списке
    let primary = config_path();
    if !targets.iter().any(|(p, _)| *p == primary) {
        targets.push((primary, dialect()));
    }
    let mut done: Vec<String> = vec![];
    let mut any_exists = false;
    let heads = BLOCK_HEAD_LUA.to_string() + BLOCK_HEAD_CONF;
    for (p, d) in targets {
        if !p.exists() && std::fs::symlink_metadata(&p).is_err() {
            continue;
        }
        any_exists = true;
        let cfg = compcfg::real_config(&p, &our_line(d))?;
        let Ok(text) = std::fs::read_to_string(&cfg) else { continue };
        let out = compcfg::uncomment_ours(&compcfg::drop_block(&text, is_our_line, &heads), comment(d));
        if !connected(&text) && out == text {
            continue;
        }
        let was_start = text.starts_with("-- Hyprland config. yami's part comes first") || text.starts_with("# Hyprland config. yami's part comes first");
        if (was_start && is_only_start_template(&out, d)) || compcfg::is_empty_config(&out, comment(d)) {
            if let Some(bak) = compcfg::latest_backup(&cfg) {
                if let Ok(orig) = std::fs::read_to_string(&bak) {
                    compcfg::write_checked(&cfg, Some(&text), &orig, validate)?;
                    done.push(yami_px::paths::pretty(&cfg));
                    continue;
                }
            }
            let _ = std::fs::remove_file(&cfg);
            done.push(yami_px::paths::pretty(&cfg));
        } else {
            compcfg::write_checked(&cfg, Some(&text), &out, validate)?;
            done.push(yami_px::paths::pretty(&cfg));
        }
    }
    if !any_exists {
        return Ok(crate::tf!("конфига Hyprland нет", "no Hyprland config", "sem configuração do Hyprland"));
    }
    if done.is_empty() {
        return Ok(crate::tf!("yami и так не подключён", "yami is not connected", "o yami não está conectado"));
    }
    let _ = std::fs::create_dir_all(crate::config::state_dir());
    let _ = std::fs::write(off_mark(), "");
    Ok(crate::tf!("строки yami убраны из {}", "yami's lines are out of {}", "as linhas do yami saíram de {}", done.join(", ")))
}

/// первое слово команды автозапуска в строке конфига: exec-once = waybar / hl.exec_cmd("waybar …")
fn started(l: &str) -> Option<String> {
    let t = l.trim_start();
    if t.starts_with("--") || t.starts_with('#') {
        return None;
    }
    let cmd = if let Some(r) = t.strip_prefix("exec-once").or_else(|| t.strip_prefix("exec")) {
        r.trim_start().strip_prefix('=')?.trim_start().to_string()
    } else {
        let i = t.find("exec_cmd(")?;
        let r = t[i + 9..].trim_start();
        let q = r.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        r[1..].split(q).next()?.to_string()
    };
    let first = cmd.split_whitespace().next()?;
    Some(first.rsplit('/').next().unwrap_or(first).to_string())
}

/// что в конфиге Hyprland (в нём самом) запускает второй бар, свои уведомления, обои или ожидание
pub fn others() -> Vec<Other> {
    std::fs::read_to_string(config_path()).map(|t| compcfg::others_in(&t, started)).unwrap_or_default()
}

/// закомментировать запуск чужой программы (копия файла — рядом)
pub fn comment_out(o: &Other) -> Result<String, String> {
    compcfg::comment_out_in(&real_config()?, o, comment(dialect()), validate)
}

pub fn status() -> Status {
    let path = config_path();
    let text = std::fs::read_to_string(&path).ok();
    Status { exists: text.is_some(), connected: text.as_deref().is_some_and(connected), stock: text.as_deref().is_some_and(hypr_default), path }
}

pub fn cli(y: &crate::cmd::Sty, args: &[&str]) -> i32 {
    match args.first().copied().unwrap_or("status") {
        "status" => {
            let s = status();
            println!("{} {}", y.dim("Hyprland"), crate::hypr::version());
            println!("{} {}", y.dim(&crate::tf!("конфиг", "config", "configuração")), yami_px::paths::pretty(&s.path));
            println!("{} {}", y.dim(&crate::tf!("состояние", "state", "estado")), compcfg::status_line(&s, "Hyprland", "hypr"));
            let set = Settings::load();
            let parts: Vec<&str> = PARTS.iter().filter(|p| part_on(&set, p)).copied().collect();
            println!("{} {}", y.dim(&crate::tf!("части", "parts", "partes")), parts.join(" "));
            0
        }
        "connect" => {
            if args.contains(&"--unless-off") && off_mark().exists() {
                println!("{}", crate::tf!("yami убран из конфига Hyprland, оставляю так (yami hypr connect вернёт)", "yami was taken out of Hyprland's config, leaving it so (yami hypr connect brings it back)", "o yami foi removido da configuração do Hyprland, deixando assim (yami hypr connect o traz de volta)"));
                return 0;
            }
            compcfg::report(y, connect(compcfg::mode_of(args)))
        }
        "disconnect" => compcfg::report(y, disconnect()),
        "write" => {
            crate::dirs::migrate();
            if write_parts(&Settings::load(), false) {
                reload();
            }
            let cfg = config_path();
            if status().connected {
                if let Err(e) = validate(&cfg) {
                    eprintln!("{} {}\n{e}", y.bad("✗"), crate::tf!("Hyprland не принимает часть yami", "Hyprland rejects yami's part", "o Hyprland recusa a parte do yami"));
                    return 1;
                }
            }
            0
        }
        _ => {
            eprintln!("yami hypr status | connect [--replace|--insert|--unless-off] | disconnect | write");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_is_written_for_both_configs() {
        let s = Settings::default();
        for d in [Dialect::Lua, Dialect::Legacy] {
            let r = rules(&s, d, false);
            let e = entry(&s, d);
            assert!(r.contains("steam_app_") && e.contains("yami-shell"), "{r}\n{e}");
        }
        // свои панели Hyprland не анимирует: перетаскиваемый виджет идёт ровно за курсором
        assert!(rules(&s, Dialect::Lua, false).contains(r#"layer({ match = { namespace = "^yami-" }, no_anim = true })"#));
        assert!(rules(&s, Dialect::Legacy, false).contains("layerrule = noanim, ^yami-\n"));
        // значок шторки зрители не видят, даже когда уведомления им показывают
        let s = Settings { notif_cast: true, ..Settings::default() };
        assert!(rules(&s, Dialect::Lua, true).contains(r#"layer({ match = { namespace = "^yami-curtain-badge$" }, no_screen_share = true })"#));
        assert!(rules(&s, Dialect::Lua, true).contains(r#"rule({ match = { class = ".*" }, no_screen_share = true })"#));
    }

    #[test]
    fn niri_screens_become_hyprland_monitors() {
        let t = "output \"eDP-1\" {\n    mode \"1920x1080@144.003\"\n    scale 1.25\n    transform \"90\"\n    position x=1920 y=-40\n    variable-refresh-rate on-demand=true\n}\noutput \"HDMI-A-1\" {\n    off\n}\noutput \"DP-3\" {\n    scale 2\n}\n";
        let o = parse_niri_outputs(t);
        assert_eq!(o.len(), 2, "a screen with no mode is Hyprland's to choose");
        assert_eq!((o[0].name.as_str(), o[0].scale, o[0].transform.as_str(), o[0].x, o[0].y, o[0].vrr), ("eDP-1", 1.25, "90", 1920, -40, 2));
        assert_eq!((o[0].modes[0].w, o[0].modes[0].h, o[0].modes[0].mhz), (1920, 1080, 144003));
        assert!(!o[1].on);
    }

    #[test]
    fn other_programs_in_the_config() {
        assert_eq!(started("exec-once = waybar -c x").as_deref(), Some("waybar"));
        assert_eq!(started("exec-once = hyprpaper").as_deref(), Some("hyprpaper"));
        assert_eq!(started(r#"    hl.exec_cmd("/usr/bin/mako")"#).as_deref(), Some("mako"));
        assert_eq!(started(r#"-- hl.exec_cmd("waybar")"#), None);
        assert_eq!(started("bind = SUPER, Q, exec, kitty"), None);
    }

    #[test]
    fn our_line_goes_in_and_comes_out() {
        let mine = "-- my hyprland\n\nhl.config({})\n";
        let t = insert_block(mine, Dialect::Lua);
        assert!(connected(&t) && !connected(mine));
        assert!(t.find("/yami/hypr/yami.lua").unwrap() < t.find("hl.config").unwrap());
        assert!(connected(&start_config(Dialect::Legacy)));
    }
}
