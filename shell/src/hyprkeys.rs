// Клавиши yami для Hyprland: та же таблица, что для niri (keys.rs `entries`: BINDS, свои переопределения
// и свои команды), переведённая в hl.bind (Lua) или bind = (старый конфиг) → ~/.config/yami/hypr/binds.*.
// Действие niri → диспетчер Hyprland — `hypr_action`; у чего пары нет (обзор, колонки), того нет и в
// binds, а вкладка «клавиши» пишет «нет в Hyprland» (`can`). Каждое сочетание — под pcall, а в конце
// hl.bind обёрнут: своё сочетание в твоём конфиге ниже строки yami заменяет наше на тех же клавишах.

use crate::config::Settings;
use crate::hypr::{lua_str, Dialect};
use crate::hyprcfg::head;

/// «Mod+Shift+E» / «Mod++» niri → модификаторы и клавиша Hyprland
fn key_parts(k: &str) -> (Vec<&'static str>, String) {
    let (raw_mods, raw_key) = crate::keys::split_combo(k);
    let mut mods = vec![];
    for p in raw_mods {
        match p.to_ascii_lowercase().as_str() {
            "mod" | "super" | "win" | "mod4" => mods.push("SUPER"),
            "ctrl" | "control" => mods.push("CTRL"),
            "shift" => mods.push("SHIFT"),
            "alt" | "mod1" => mods.push("ALT"),
            _ => {}
        }
    }
    let key = match raw_key {
        "WheelScrollDown" => "mouse_down",
        "WheelScrollUp" => "mouse_up",
        "WheelScrollRight" => "mouse_right",
        "WheelScrollLeft" => "mouse_left",
        other => other,
    }
    .to_string();
    (mods, key)
}

/// слова действия niri: имя и аргументы (строки в кавычках — без кавычек)
fn words(act: &str) -> (String, Vec<String>) {
    let t = act.trim().trim_end_matches(';').trim();
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    let (mut quoted, mut esc, mut any) = (false, false, false);
    for c in t.chars() {
        if quoted {
            match c {
                _ if esc => {
                    cur.push(match c {
                        'n' => '\n',
                        't' => '\t',
                        c => c,
                    });
                    esc = false;
                }
                '\\' => esc = true,
                '"' => quoted = false,
                c => cur.push(c),
            }
        } else if c == '"' {
            quoted = true;
            any = true;
        } else if c.is_whitespace() {
            if any || !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                any = false;
            }
        } else {
            cur.push(c);
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    let name = if out.is_empty() { String::new() } else { out.remove(0) };
    (name, out)
}

/// аргумент для sh: как есть, если безопасен, иначе в одинарных кавычках
fn sh_arg(a: &str) -> String {
    if !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c)) {
        a.to_string()
    } else {
        format!("'{}'", a.replace('\'', "'\\''"))
    }
}

/// у этого действия niri есть пара в Hyprland (вкладка «клавиши» помечает те, что молчат)
pub fn can(act: &str) -> bool {
    hypr_action(act).is_some()
}

/// команда в строку старого конфига: значение там — до конца строки, а # — начало комментария (## — сам знак)
fn conf_cmd(c: &str) -> String {
    c.replace(['\n', '\r'], "; ").replace('#', "##")
}

/// действие niri → (выражение Lua, диспетчер старого конфига, повторять ли при удержании)
fn hypr_action(act: &str) -> Option<(String, String, bool)> {
    let (name, args) = words(act);
    let n = |i: usize| args.get(i).cloned().unwrap_or_default();
    let pct = |s: &str, full: f64| -> i64 { (s.trim_end_matches('%').parse::<f64>().unwrap_or(0.0) * full / 100.0).round() as i64 };
    let dir = |d: &str| (format!("{{ direction = \"{d}\" }}"), d[..1].to_string());
    Some(match name.as_str() {
        "spawn" => {
            let cmd = args.iter().map(|a| sh_arg(a)).collect::<Vec<_>>().join(" ");
            (format!("hl.dsp.exec_cmd({})", lua_str(&cmd)), format!("exec, {}", conf_cmd(&cmd)), false)
        }
        "spawn-sh" => {
            let cmd = n(0);
            let rep = cmd.contains("wpctl") || cmd.contains("brightnessctl");
            // перевод строки в своей команде дописал бы в старый конфиг своё
            (format!("hl.dsp.exec_cmd({})", lua_str(&cmd)), format!("exec, {}", conf_cmd(&cmd)), rep)
        }
        "close-window" => ("hl.dsp.window.close()".into(), "killactive,".into(), false),
        "maximize-column" | "maximize-window-to-edges" => ("hl.dsp.window.fullscreen({ mode = \"maximized\" })".into(), "fullscreen, 1".into(), false),
        "fullscreen-window" => ("hl.dsp.window.fullscreen({ mode = \"fullscreen\" })".into(), "fullscreen, 0".into(), false),
        "toggle-window-floating" => ("hl.dsp.window.float({ action = \"toggle\" })".into(), "togglefloating,".into(), false),
        "toggle-column-tabbed-display" => ("hl.dsp.group.toggle()".into(), "togglegroup,".into(), false),
        "center-column" => ("hl.dsp.window.center()".into(), "centerwindow,".into(), false),
        "set-column-width" => {
            let x = pct(&n(0), 1920.0);
            (format!("hl.dsp.window.resize({{ x = {x}, y = 0, relative = true }})"), format!("resizeactive, {x} 0"), true)
        }
        "set-window-height" => {
            let y = pct(&n(0), 1080.0);
            (format!("hl.dsp.window.resize({{ x = 0, y = {y}, relative = true }})"), format!("resizeactive, 0 {y}"), true)
        }
        "focus-column-left" | "focus-column-right" | "focus-window-or-workspace-up" | "focus-window-or-workspace-down" => {
            let (lua, l) = dir(if name.ends_with("left") { "left" } else if name.ends_with("right") { "right" } else if name.ends_with("up") { "up" } else { "down" });
            (format!("hl.dsp.focus({lua})"), format!("movefocus, {l}"), true)
        }
        "move-column-left" | "move-column-right" | "move-window-up-or-to-workspace-up" | "move-window-down-or-to-workspace-down" => {
            let (lua, l) = dir(if name.ends_with("left") { "left" } else if name.ends_with("right") { "right" } else if name.ends_with("up") { "up" } else { "down" });
            (format!("hl.dsp.window.move({lua})"), format!("movewindow, {l}"), true)
        }
        "focus-workspace" => {
            let w: i64 = n(0).parse().ok()?;
            (format!("hl.dsp.focus({{ workspace = {w} }})"), format!("workspace, {w}"), false)
        }
        "move-column-to-workspace" => {
            let w: i64 = n(0).parse().ok()?;
            (format!("hl.dsp.window.move({{ workspace = {w} }})"), format!("movetoworkspace, {w}"), false)
        }
        "focus-workspace-up" | "focus-workspace-down" => {
            let r = if name.ends_with("up") { "r-1" } else { "r+1" };
            (format!("hl.dsp.focus({{ workspace = \"{r}\" }})"), format!("workspace, {r}"), false)
        }
        "move-column-to-workspace-up" | "move-column-to-workspace-down" => {
            let r = if name.ends_with("up") { "r-1" } else { "r+1" };
            (format!("hl.dsp.window.move({{ workspace = \"{r}\" }})"), format!("movetoworkspace, {r}"), false)
        }
        // отпущенная клавиша разбудила бы экран: гасим через полсекунды
        "power-off-monitors" => ("function() hl.timer(function() hl.dispatch(hl.dsp.dpms({ action = \"off\" })) end, { timeout = 500, type = \"oneshot\" }) end".into(), "exec, sleep 0.5 && hyprctl dispatch dpms off".into(), false),
        "quit" => ("hl.dsp.exit()".into(), "exit,".into(), false),
        // у Hyprland нет: обзор столов, подсказка клавиш, колонки niri, отдать все клавиши
        _ => return None,
    })
}

pub fn binds(set: &Settings, d: Dialect) -> String {
    let mut t = head(d, "keybindings and keyboard layouts (settings → keys)");
    let (layout, variant) = (crate::keys::layouts(set), crate::keys::variants(set));
    match d {
        Dialect::Lua => {
            t.push_str("-- yours go in hyprland.lua after yami's line: a key you bind there replaces yami's on the same keys\n");
            // «SHIFT + super + q» и «SUPER + SHIFT + Q» — одно сочетание
            t.push_str("local bad, ours = {}, {}\nlocal function norm(keys)\n    local p = {}\n    for w in keys:upper():gmatch(\"[^%s+]+\") do p[#p + 1] = w end\n    local key = table.remove(p) or \"\"\n    table.sort(p)\n    return table.concat(p, \"+\") .. \"+\" .. key\nend\n");
            t.push_str("local function bind(keys, make, opts)\n    local ok, e = pcall(function() ours[norm(keys)] = hl.bind(keys, make(), opts) end)\n    if not ok then bad[#bad + 1] = keys .. \" (\" .. tostring(e) .. \")\" end\nend\n");
        }
        Dialect::Legacy => t.push_str("# yours go in hyprland.conf after yami's line; `unbind = SUPER, Q` there frees one of these first\n"),
    }
    for e in crate::keys::entries(set) {
        let Some((lua, legacy, rep)) = hypr_action(&e.act) else { continue };
        let (mods, key) = key_parts(&e.key);
        if key.is_empty() {
            continue;
        }
        let locked = e.opts.contains("allow-when-locked=true");
        let rep = rep && !e.opts.contains("repeat=false");
        match d {
            Dialect::Lua => {
                let mut keys = mods.join(" + ");
                if !keys.is_empty() {
                    keys += " + ";
                }
                keys += &key;
                let mut opts = vec![format!("description = {}", lua_str(&e.title))];
                if locked {
                    opts.push("locked = true".into());
                }
                if rep {
                    opts.push("repeating = true".into());
                }
                let make = format!("function() return {lua} end");
                t.push_str(&format!("bind({}, {make}, {{ {} }})\n", lua_str(&keys), opts.join(", ")));
            }
            Dialect::Legacy => {
                let flags = format!("{}{}", if locked { "l" } else { "" }, if rep { "e" } else { "" });
                t.push_str(&format!("bind{flags} = {}, {key}, {legacy}\n", mods.join(" ")));
            }
        }
    }
    // окна мышью с зажатым Super: левая — тащить, правая — менять размер (у niri это делает он сам)
    match d {
        Dialect::Lua => {
            t.push_str("bind(\"SUPER + mouse:272\", function() return hl.dsp.window.drag() end, { mouse = true, description = \"Move window\" })\n");
            t.push_str("bind(\"SUPER + mouse:273\", function() return hl.dsp.window.resize() end, { mouse = true, description = \"Resize window\" })\n");
        }
        Dialect::Legacy => t.push_str("bindm = SUPER, mouse:272, movewindow\nbindm = SUPER, mouse:273, resizewindow\n"),
    }
    match d {
        Dialect::Lua => {
            t.push_str(&format!("\nhl.config({{ input = {{ kb_layout = {}, kb_variant = {}, kb_options = {} }} }})\n", lua_str(&layout), lua_str(&variant), lua_str(&set.kb_switch)));
            t.push_str("if #bad > 0 then hl.notification.create({ text = \"yami: these keys are not set: \" .. table.concat(bad, \", \"), timeout = 10000 }) end\n");
            // у Hyprland вторая клавиша на том же сочетании не заменяет первую, а срабатывает вместе с ней:
            // своя (ниже строки yami) убирает нашу, как у niri. Lua при каждой перезагрузке конфига новый
            t.push_str("\n-- what you write below yami's line wins for keys too: your bind on the same keys removes yami's\nlocal real = hl.bind\nhl.bind = function(keys, ...)\n    if type(keys) == \"string\" then\n        local k = ours[norm(keys)]\n        if k then\n            pcall(function() k:remove() end)\n            ours[norm(keys)] = nil\n        end\n    end\n    return real(keys, ...)\nend\n");
        }
        Dialect::Legacy => t.push_str(&format!("\ninput {{\n    kb_layout = {layout}\n    kb_variant = {variant}\n    kb_options = {}\n}}\n", set.kb_switch)),
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn niri_actions_become_hyprland_dispatchers() {
        assert_eq!(hypr_action(r#"spawn "yami-shell" "msg" "launcher";"#).unwrap().0, r#"hl.dsp.exec_cmd("yami-shell msg launcher")"#);
        assert_eq!(hypr_action(r#"spawn-sh "wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+";"#).unwrap().1, "exec, wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+");
        assert_eq!(hypr_action(r#"spawn "kitty" "--title" "a b";"#).unwrap().1, "exec, kitty --title 'a b'");
        assert_eq!(hypr_action("focus-workspace 3;").unwrap().0, "hl.dsp.focus({ workspace = 3 })");
        assert_eq!(hypr_action("focus-column-left;").unwrap().1, "movefocus, l");
        assert_eq!(hypr_action(r#"set-column-width "-10%";"#).unwrap().0, "hl.dsp.window.resize({ x = -192, y = 0, relative = true })");
        assert!(hypr_action("toggle-overview;").is_none());
        assert_eq!(key_parts("Mod+Shift+WheelScrollDown"), (vec!["SUPER", "SHIFT"], "mouse_down".into()));
        assert_eq!(words(r#"spawn-sh "echo \"hi\"";"#), ("spawn-sh".into(), vec!["echo \"hi\"".into()]));
    }


    #[test]
    fn binds_for_both_configs() {
        let s = Settings::default();
        for d in [Dialect::Lua, Dialect::Legacy] {
            assert!(binds(&s, d).contains("yami-shell msg launcher"));
        }
        let lua = binds(&s, Dialect::Lua);
        assert!(lua.contains(r#"bind("SUPER + Space", function() return hl.dsp.exec_cmd("yami-shell msg launcher") end, { description = "#), "{lua}");
        // своя клавиша ниже строки yami убирает нашу: обёртка hl.bind — после всех наших
        assert!(lua.find("hl.bind = function(keys, ...)").unwrap() > lua.rfind("bind(\"SUPER").unwrap(), "{lua}");
        // кавычки и переводы строк из своих команд не ломают Lua
        let s = Settings { custom_binds: vec![crate::keys::Custom { key: "Mod+Y".into(), cmd: "notify-send \"a\nb\"".into() }], ..Settings::default() };
        assert!(binds(&s, Dialect::Lua).contains(r#"hl.dsp.exec_cmd("notify-send \"a\nb\"")"#));
        assert!(binds(&s, Dialect::Legacy).contains("exec, notify-send \"a; b\"\n"));
        // # в старом конфиге — комментарий: команда «#1» осталась бы без конца
        assert_eq!(hypr_action(r##"spawn "notify-send" "#1";"##).unwrap().1, "exec, notify-send '##1'");
        assert_eq!(hypr_action(r#"spawn "a" "x\ny";"#).unwrap().1, "exec, a 'x; y'");
    }
}
