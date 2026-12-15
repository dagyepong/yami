// Командная строка для тех, кто любит конфиги: yami-shell config …, yami-shell binds ….
// Работающий шелл замечает правку файла сам (перечитывает по времени изменения).

use crate::config::{settings_path, Settings};
use serde_json::Value;

const HELP: &str = "yami-shell config [list | get KEY | set KEY VALUE | reset [KEY] | check | path]
  list            every key with its value; * marks a value changed from the default
  get KEY         one value as JSON
  set KEY VALUE   VALUE is JSON (true, 12, [\"a\"], {…}) or else a plain string
  reset [KEY]     back to the default: one key, or the whole file (a .bak copy is kept)
  check           keys with a bad value (ignored, default used) and unknown keys
  path            where the file is
  kdl [yami]      what the shell writes to ~/.config/yami/niri/rules.kdl (yami: as for yami-niri)
  lite-auto       lite mode on when this machine is weak or virtual and the file has no `lite` yet
  seed K=V …      (the installer) set keys in the file as they are: true/false or a string; look=\"78 0 100 50\"
  restyle \"LIST\" C  (the installer) what to restyle: themeApps = LIST, cursor = yami or system
  portals         write portal configs (niri, Hyprland, sway) for installed modules
Keys are camelCase, as in ~/.config/yami/shell.json. Reference: docs/CONFIG.md.

yami-shell binds [list | print | write]
  list            every keybinding: id, keys, what it does
  print           the niri binds block the shell writes
  write           write ~/.config/yami/niri/binds.kdl now (the shell does it on start)
Change one: yami-shell config set binds '{\"terminal\": \"Mod+Return\"}' (\"\" turns it off).";

pub fn file_json() -> serde_json::Map<String, Value> {
    std::fs::read_to_string(settings_path()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_default()
}

fn defaults() -> serde_json::Map<String, Value> {
    serde_json::to_value(Settings::default()).ok().and_then(|v| v.as_object().cloned()).unwrap_or_default()
}

/// f32 настроек через Value выглядят как 1.2000000476837158: показываем как 1.2
fn tidy(v: &Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => n.as_f64().and_then(|x| format!("{}", x as f32).parse::<f64>().ok()).and_then(serde_json::Number::from_f64).map(Value::Number).unwrap_or(v.clone()),
        Value::Array(a) => Value::Array(a.iter().map(tidy).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), tidy(x))).collect()),
        _ => v.clone(),
    }
}

fn save(s: &Settings) -> bool {
    crate::config::write_atomic(&settings_path(), &s.to_json()).is_ok()
}

/// файл настроек как есть, без подстановки значений по умолчанию (установщик пишет только своё)
fn write_raw(d: serde_json::Map<String, Value>) -> bool {
    crate::config::write_atomic(&settings_path(), &(serde_json::to_string_pretty(&Value::Object(d)).unwrap_or_default() + "\n")).is_ok()
}

/// установщик: ключи разом. Значение — true, false или строка; look — четыре числа панелей в процентах
fn seed(pairs: &[&str]) -> i32 {
    let mut d = file_json();
    for p in pairs {
        let Some((k, v)) = p.split_once('=') else { continue };
        if k == "look" {
            for (name, n) in ["glass", "lift", "inner", "dim"].iter().zip(v.split_whitespace()) {
                if let Ok(n) = n.parse::<f64>() {
                    d.insert(name.to_string(), serde_json::json!(n / 100.0));
                }
            }
            continue;
        }
        let val = match v {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => Value::String(v.to_string()),
        };
        d.insert(k.to_string(), val);
    }
    i32::from(!write_raw(d))
}

/// установщик: что перекрашивать. Пиксельный курсор включён — размер и вид, уже заданные, остаются
fn restyle(list: &str, cursor: &str) -> i32 {
    let mut d = file_json();
    let before = d.clone();
    d.insert("themeApps".into(), list.split_whitespace().map(Value::from).collect::<Vec<_>>().into());
    d.remove("appThemes");
    if cursor == "system" {
        d.insert("cursor".into(), "system".into());
    } else if matches!(d.get("cursor").and_then(|v| v.as_str()), None | Some("system")) {
        d.insert("cursor".into(), "yami".into());
    }
    if d == before && settings_path().exists() {
        return 0;
    }
    i32::from(!write_raw(d))
}

pub fn config(args: &[String]) -> i32 {
    let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    match a.as_slice() {
        ["path"] => println!("{}", settings_path().display()),
        ["seed", rest @ ..] => return seed(rest),
        ["restyle", list, cursor] => return restyle(list, cursor),
        ["portals"] => crate::agents::write_portals(&Settings::load()),
        [] | ["list"] => {
            let cur = serde_json::to_value(Settings::load()).unwrap_or_default();
            let def = defaults();
            println!("# {}", settings_path().display());
            for (k, d) in &def {
                let v = &cur[k];
                println!("{}{k} = {}", if v != d { "* " } else { "  " }, serde_json::to_string(&tidy(v)).unwrap_or_default());
            }
        }
        ["get", k] => {
            let cur = serde_json::to_value(Settings::load()).unwrap_or_default();
            match cur.get(*k) {
                Some(v) => println!("{}", serde_json::to_string_pretty(&tidy(v)).unwrap_or_default()),
                None => {
                    eprintln!("no such key: {k} (yami-shell config list)");
                    return 2;
                }
            }
        }
        ["set", k, v] => {
            if !defaults().contains_key(*k) {
                eprintln!("no such key: {k} (yami-shell config list)");
                return 2;
            }
            let val: Value = serde_json::from_str(v).unwrap_or_else(|_| Value::String(v.to_string()));
            let mut cur = serde_json::to_value(Settings::load()).unwrap_or_default();
            cur[*k] = val;
            // свой акцент при палитре из обоев (#33): обои его перекрасили бы — режим снимается
            if *k == "accent" && cur["wallAccent"] == Value::Bool(true) {
                cur["wallAccent"] = Value::Bool(false);
                eprintln!("wallAccent turned off: an accent of your own replaces the palette from the wallpaper");
            }
            match serde_json::from_value::<Settings>(cur) {
                Ok(s) => {
                    if !save(&s) {
                        eprintln!("cannot write {}", settings_path().display());
                        return 1;
                    }
                }
                Err(e) => {
                    eprintln!("bad value for {k}: {e}");
                    return 2;
                }
            }
        }
        ["reset"] => {
            let p = settings_path();
            let _ = std::fs::copy(&p, p.with_extension("json.bak"));
            if !save(&Settings::default()) {
                return 1;
            }
            println!("defaults written; the old file is {}", p.with_extension("json.bak").display());
        }
        ["reset", k] => {
            let def = defaults();
            let Some(d) = def.get(*k) else {
                eprintln!("no such key: {k}");
                return 2;
            };
            let mut cur = serde_json::to_value(Settings::load()).unwrap_or_default();
            cur[*k] = d.clone();
            if !serde_json::from_value::<Settings>(cur).map(|s| save(&s)).unwrap_or(false) {
                return 1;
            }
        }
        ["kdl"] | ["kdl", _] => {
            // что шелл пишет в ~/.config/yami/niri/rules.kdl; `kdl yami` — как для yami-niri
            let lvl = if a.get(1) == Some(&"yami") { u32::MAX } else { crate::niri::config_level(crate::niri::fork_level()) };
            print!("{}", Settings::load().fx_kdl(lvl, false));
        }
        // установщик, чистая установка: слабая или виртуальная машина — сразу лёгкий режим;
        // ключ уже есть в файле (выбор человека) — не трогаем
        ["lite-auto"] => {
            if file_json().contains_key("lite") {
                return 0;
            }
            let Some(why) = crate::lite::reason() else { return 0 };
            let mut s = Settings::load();
            s.lite = true;
            if !save(&s) {
                return 1;
            }
            println!("lite mode on: {why}");
        }
        ["check"] => {
            let (bad, unknown) = Settings::problems(&file_json());
            for k in &bad {
                println!("bad value, default used: {k}");
            }
            for k in &unknown {
                println!("unknown key, ignored: {k}");
            }
            if bad.is_empty() && unknown.is_empty() {
                println!("ok");
            } else {
                return 1;
            }
        }
        _ => {
            println!("{HELP}");
            return 2;
        }
    }
    0
}

pub fn binds(args: &[String]) -> i32 {
    let s = Settings::load();
    crate::i18n::set(&s.lang);
    match args.first().map(|x| x.as_str()) {
        Some("list") => {
            for b in crate::keys::BINDS {
                let k = crate::keys::key_of(&s, b);
                println!("{:<16} {:<28} {}", b.id, if k.is_empty() { "-" } else { &k }, crate::keys::title_of(b));
            }
            for c in &s.custom_binds {
                println!("{:<16} {:<28} {}", "custom", c.key, c.cmd);
            }
        }
        Some("print") => print!("{}", crate::keys::kdl(&s)),
        None | Some("write") => crate::keys::write(&s),
        _ => {
            println!("{HELP}");
            return 2;
        }
    }
    0
}
