// Часть yami в конфиге niri. Конфиг niri — твой: yami его не переписывает, а подключается одной
// строкой include в начале (`yami niri connect`, первая настройка, установщик), так что всё, что
// написано в нём ниже, главнее. Своего конфига нет или это стартовый конфиг самого niri — yami
// кладёт свой стартовый (прежний — в копию рядом). Сама часть — файлы в ~/.config/yami/niri:
//   yami.kdl      его включает config.kdl: запуск шелла и те части ниже, что включены в настройках
//   base.kdl      вид niri от yami: ввод, раскладка окон, анимации, правила, окружение (niriLook)
//   colors.kdl cursor.kdl   цвета палитры и курсор, их пишет recolor (niriColors)
//   rules.kdl     размытие, игры, плавающие окна: Settings::fx_kdl (niriRules)
//   binds.kdl     клавиши и раскладки: keys.rs (niriKeys)
//   outputs.kdl   экраны: displays.rs (niriScreens)
// niri ≥ 26.04 понимает `include optional=true` и «~»; 25.11–26.03 — только обычный include:
// тогда путь относительный, а все части лежат всегда (пустые — с одной строкой комментария).

use crate::compcfg::{self, Mode, Other, Status};
use crate::config::Settings;
use crate::dirs::niri_dir;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const BASE: &str = include_str!("../../config/niri/base.kdl");
const START: &str = include_str!("../../config/niri/config.kdl");

/// части в порядке включения: позже — главнее (у niri include позиционный)
const PARTS: [&str; 6] = ["base.kdl", "colors.kdl", "cursor.kdl", "rules.kdl", "binds.kdl", "outputs.kdl"];

fn part_on(s: &Settings, part: &str) -> bool {
    match part {
        "base.kdl" => s.niri_look,
        "colors.kdl" | "cursor.kdl" => s.niri_colors,
        "rules.kdl" => s.niri_rules,
        "binds.kdl" => s.niri_keys,
        "outputs.kdl" => s.niri_screens,
        _ => false,
    }
}

/// конфиг niri, который он прочтёт: NIRI_CONFIG или ~/.config/niri/config.kdl
pub fn config_path() -> PathBuf {
    match std::env::var_os("NIRI_CONFIG") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => yami_px::paths::config_dir().join("niri/config.kdl"),
    }
}

/// версия niri из `niri --version` («niri 26.04-yami.6 (…)», «niri 25.11 (…)»): (26, 4)
pub fn version() -> Option<(u32, u32)> {
    static V: OnceLock<Option<(u32, u32)>> = OnceLock::new();
    *V.get_or_init(|| {
        let o = std::process::Command::new("niri").arg("--version").output().ok()?;
        parse_version(&String::from_utf8_lossy(&o.stdout))
    })
}

fn parse_version(s: &str) -> Option<(u32, u32)> {
    let v = s.split_whitespace().nth(1)?;
    let mut it = v.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty());
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

/// niri ≥ 26.04: include optional=true и «~». Версию не узнать — считаем новой
pub fn modern() -> bool {
    version().is_none_or(|v| v >= (26, 4))
}

/// include появился в niri 25.11: раньше подключиться нечем
pub fn too_old() -> bool {
    version().is_some_and(|v| v < (25, 11))
}

fn include(path: &str) -> String {
    if modern() {
        format!("include optional=true {}", crate::keys::kdl_str(path))
    } else {
        format!("include {}", crate::keys::kdl_str(path))
    }
}

/// путь от папки from до файла to («../yami/niri/yami.kdl»)
fn relative(from: &Path, to: &Path) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (from.components().collect(), to.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if same == 0 {
        return to.display().to_string();
    }
    let mut p = PathBuf::new();
    for _ in same..a.len() {
        p.push("..");
    }
    for c in &b[same..] {
        p.push(c);
    }
    p.display().to_string()
}

/// строка include части yami для config.kdl
fn our_include(cfg: &Path) -> String {
    let target = niri_dir().join("yami.kdl");
    if modern() {
        let p = match target.strip_prefix(yami_px::paths::home()) {
            Ok(r) => format!("~/{}", r.display()),
            Err(_) => target.display().to_string(),
        };
        include(&p)
    } else if std::fs::symlink_metadata(config_path()).is_ok_and(|m| m.file_type().is_symlink()) {
        // niri до 26.04 без «~»: относительный путь считался бы от настоящего файла, а niri грузит ссылку
        // (stow, репозиторий настроек) и ищет его от неё — полный путь верен при любом раскладе
        include(&target.display().to_string())
    } else {
        include(&relative(cfg.parent().unwrap_or(Path::new("/")), &target))
    }
}

const BLOCK_HEAD: &str = "// yami: its niri look, keys, window rules, colours and screens (~/.config/yami/niri).\n// What you write below wins. `yami niri disconnect` takes these lines out.\n";

fn is_our_include(l: &str) -> bool {
    let t = l.trim_start();
    t.starts_with("include") && t.contains("yami/niri/yami.kdl")
}

/// yami подключён: в конфиге есть include его yami.kdl
pub fn connected(text: &str) -> bool {
    text.lines().any(is_our_include)
}

/// конфиг — тот самый, что niri пишет при первом запуске, без единой правки: его текст вшит в бинарь
/// niri. Поправленный руками (первая строка та же) — уже твой конфиг, его заменять нельзя
fn niri_default(text: &str) -> bool {
    text.trim_start().starts_with("// This config is in the KDL format: https://kdl.dev") && compcfg::exe("niri").is_some_and(|n| compcfg::file_contains(&n, text.as_bytes()))
}

/// файл, который на самом деле правится (за ссылкой — настоящий; собранный Nix — только подсказка)
fn real_config(cfg: &Path) -> Result<PathBuf, String> {
    compcfg::real_config(cfg, &our_include(cfg))
}

/// метка «yami убрали из конфига niri нарочно»: обновление не подключит его обратно
fn off_mark() -> PathBuf {
    crate::config::state_dir().join("niri-off")
}

/// первое слово команды в строке spawn: имя программы без пути
fn spawned(l: &str) -> Option<String> {
    let t = l.trim_start();
    let rest = t.strip_prefix("spawn-at-startup").or_else(|| t.strip_prefix("spawn-sh-at-startup"))?;
    let cmd = rest.trim_start().strip_prefix('"')?;
    let first = cmd.split(['"', ' ']).next()?;
    Some(first.rsplit('/').next().unwrap_or(first).to_string())
}

/// что в конфиге niri (только в нём самом, не в его include) запускает второй бар, свои
/// уведомления, обои или ожидание
pub fn others() -> Vec<Other> {
    std::fs::read_to_string(config_path()).map(|t| compcfg::others_in(&t, spawned)).unwrap_or_default()
}

/// закомментировать запуск чужой программы (копия файла — рядом); вернуть — убрать «// yami: »
pub fn comment_out(o: &Other) -> Result<String, String> {
    compcfg::comment_out_in(&real_config(&config_path())?, o, "//", validate)
}

/// конфиг, который yami до 3.0 писал целиком (его перезаписывало каждое обновление)
fn old_yami(text: &str) -> bool {
    text.contains("YAMI // niri") && text.contains("\"yami-binds.kdl\"")
}

/// часть yami: base.kdl из своей копии и yami.kdl по настройкам. Пишется, только если другая:
/// каждая запись — перечитывание конфига niri
pub fn write_yami(set: &Settings) {
    let d = niri_dir();
    let _ = std::fs::create_dir_all(&d);
    put(&d.join("base.kdl"), &base(set));
    let mut t = String::from(
        "// yami: written by yami-shell at every start and when its settings change, do not edit.\n\
         // Your niri config.kdl includes this file; what you write there after the include wins.\n\
         // The parts are switched in yami's settings → system → niri.\n",
    );
    for p in PARTS {
        if part_on(set, p) {
            t.push_str(&include(p));
            t.push('\n');
        }
    }
    t.push_str("\n// the shell (a second copy exits by itself) and the clipboard history\n");
    t.push_str("spawn-sh-at-startup \"n=0; until yami-shell; do n=$((n+1)); [ $n -ge 10 ] && break; sleep 1; done\"\n");
    t.push_str("spawn-sh-at-startup \"wl-paste --type text --watch cliphist store\"\n");
    t.push_str("spawn-sh-at-startup \"wl-paste --type image --watch cliphist store\"\n");
    put(&d.join("yami.kdl"), &t);
    // старый niri: include без optional — файл должен быть, хоть и пустой
    if !modern() {
        for p in PARTS {
            let f = d.join(p);
            if !f.exists() {
                let _ = crate::config::write_atomic(&f, "// yami: empty for now, the shell writes it\n");
            }
        }
    }
}

/// base.kdl из своей копии; флаги тачпада — по настройкам: свой config.kdl их не снимет
/// (niri не принимает «tap false»)
fn base(set: &Settings) -> String {
    let off = |l: &str| (!set.touchpad_tap && l.trim() == "tap") || (!set.touchpad_natural && l.trim() == "natural-scroll");
    BASE.lines().filter(|l| !off(l)).map(|l| format!("{l}\n")).collect()
}

fn put(p: &Path, text: &str) {
    if std::fs::read_to_string(p).ok().as_deref() != Some(text) {
        let _ = crate::config::write_atomic(p, text);
    }
}

/// стартовый конфиг: свой, со строкой include под этот niri; от yami до 3.0 остаётся user.kdl
fn start_config(cfg: &Path, old: Option<&str>) -> String {
    let line = our_include(cfg);
    let mut t: String = START.lines().map(|l| if is_our_include(l) { line.clone() } else { l.to_string() }).collect::<Vec<_>>().join("\n") + "\n";
    if old.is_some_and(old_yami) && cfg.with_file_name("user.kdl").exists() {
        t.push_str(&format!("\n// your tweaks from before yami 3.0\n{}\n", include("user.kdl")));
    }
    t
}

/// свой конфиг: строки yami — после шапки из комментариев, всё остальное ниже и главнее
fn insert_block(text: &str, cfg: &Path) -> String {
    compcfg::insert_block(text, "//", BLOCK_HEAD, &our_include(cfg))
}

/// niri сам проверяет конфиг (есть niri в PATH); ошибка — его последние строки
fn validate(cfg: &Path) -> Result<(), String> {
    let Ok(o) = std::process::Command::new("niri").arg("validate").arg("-c").arg(cfg).output() else { return Ok(()) };
    if o.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&o.stderr);
    let tail: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
    Err(tail[tail.len().saturating_sub(4)..].join("\n"))
}

pub fn status() -> Status {
    let path = config_path();
    let text = std::fs::read_to_string(&path).ok();
    Status { exists: text.is_some(), connected: text.as_deref().is_some_and(connected), stock: text.as_deref().is_some_and(niri_default), path }
}

/// подключить yami к конфигу niri; Ok — что сделано (для человека)
pub fn connect(mode: Mode) -> Result<String, String> {
    if too_old() {
        let (a, b) = version().unwrap_or_default();
        return Err(crate::tf!("niri {}.{:02} не умеет include: нужен niri 25.11 или новее", "niri {}.{:02} has no include: yami needs niri 25.11 or newer", "o niri {}.{:02} não tem include: o yami precisa do niri 25.11 ou mais novo", a, b));
    }
    crate::dirs::migrate();
    write_yami(&Settings::load());
    let cfg = real_config(&config_path())?;
    let old = std::fs::read_to_string(&cfg).ok();
    // заменить просили явно — заменяем; иначе подключённый конфиг трогать незачем
    if mode != Mode::Replace && old.as_deref().is_some_and(connected) {
        let _ = std::fs::remove_file(off_mark());
        return Ok(crate::tf!("yami уже подключён к {}", "yami is already in {}", "o yami já está em {}", yami_px::paths::pretty(&cfg)));
    }
    let fresh = match (&old, mode) {
        (None, _) | (Some(_), Mode::Replace) => true,
        (Some(t), Mode::Auto) => niri_default(t) || old_yami(t),
        (Some(_), Mode::Insert) => false,
    };
    let text = if fresh { start_config(&cfg, old.as_deref()) } else { insert_block(old.as_deref().unwrap_or(""), &cfg) };
    let saved = match old.as_deref() {
        Some(t) if !old_yami(t) => Some(compcfg::backup(&cfg, t)?),
        _ => None,
    };
    compcfg::write_checked(&cfg, old.as_deref(), &text, validate).map_err(|e| crate::tf!("niri не принял конфиг, всё как было:\n{}", "niri rejected the config, nothing changed:\n{}", "o niri recusou a configuração, nada mudou:\n{}", e))?;
    let _ = std::fs::remove_file(off_mark());
    Ok(compcfg::connected_note(fresh, &cfg, saved.as_deref()))
}

/// убрать строки yami из конфига niri (его вид, клавиши и правила уходят со следующим перечитыванием)
pub fn disconnect() -> Result<String, String> {
    let cfg = real_config(&config_path())?;
    let Ok(text) = std::fs::read_to_string(&cfg) else { return Ok(crate::tf!("конфига niri нет", "no niri config", "sem configuração do niri")) };
    let out = compcfg::uncomment_ours(&compcfg::drop_block(&text, is_our_include, BLOCK_HEAD), "//");
    if !connected(&text) && out == text {
        return Ok(crate::tf!("yami и так не подключён", "yami is not connected", "o yami não está conectado"));
    }
    // если это был стартовый конфиг yami без пользовательских строк — не оставлять пустой файл без биндов:
    // вернуть последний .bak-yami-* или удалить файл, чтобы niri сгенерировал свой стартовый
    let msg = if compcfg::is_empty_config(&out, "//") {
        if let Some(bak) = compcfg::latest_backup(&cfg) {
            if let Ok(orig) = std::fs::read_to_string(&bak) {
                compcfg::write_checked(&cfg, Some(&text), &orig, validate)?;
                crate::tf!("вернул прежний конфиг niri из {}", "restored previous niri config from {}", "configuração anterior do niri restaurada de {}", yami_px::paths::pretty(&bak))
            } else {
                let _ = std::fs::remove_file(&cfg);
                crate::tf!("стартовый конфиг yami убран (niri создаст свой)", "yami's starting config removed (niri will create its own)", "configuração inicial do yami removida (o niri criará a própria)")
            }
        } else {
            let _ = std::fs::remove_file(&cfg);
            crate::tf!("стартовый конфиг yami убран (niri создаст свой)", "yami's starting config removed (niri will create its own)", "configuração inicial do yami removida (o niri criará a própria)")
        }
    } else {
        compcfg::write_checked(&cfg, Some(&text), &out, validate)?;
        crate::tf!("строки yami убраны из {}", "yami's lines are out of {}", "as linhas do yami saíram de {}", yami_px::paths::pretty(&cfg))
    };
    let _ = std::fs::create_dir_all(crate::config::state_dir());
    let _ = std::fs::write(off_mark(), "");
    Ok(msg)
}

/// конфиг до 3.0, который yami писал целиком: теперь стартовый, со строкой include; свой config.kdl,
/// где кто-то включал наши старые файлы, — эти include заменяет одна строка
pub fn migrate_old_config(niri: &Path) {
    let Ok(cfg) = real_config(&niri.join("config.kdl")) else { return };
    let Ok(text) = std::fs::read_to_string(&cfg) else { return };
    let new = if old_yami(&text) {
        start_config(&cfg, Some(&text))
    } else {
        let olds: Vec<String> = crate::dirs::OLD_NIRI.iter().map(|(o, _)| format!("\"{o}\"")).chain(["\"yami-local.kdl\"".to_string()]).collect();
        if !text.lines().any(|l| l.trim_start().starts_with("include") && olds.iter().any(|o| l.contains(o.as_str()))) {
            return;
        }
        let kept: Vec<&str> = text.lines().filter(|l| !(l.trim_start().starts_with("include") && olds.iter().any(|o| l.contains(o.as_str())))).collect();
        let t = kept.join("\n") + "\n";
        if connected(&t) {
            t
        } else {
            insert_block(&t, &cfg)
        }
    };
    if new != text {
        let _ = crate::config::write_atomic(&cfg, &new);
    }
}

/// всё, что шелл пишет сам при старте, — для установщика и терминала (`yami niri write`)
pub fn write_all() {
    crate::dirs::migrate();
    let set = Settings::load();
    write_yami(&set);
    crate::keys::write(&set);
    let lvl = crate::niri::config_level(crate::niri::fork_level());
    let p = niri_dir().join("rules.kdl");
    put(&p, &set.fx_kdl(lvl, false));
    crate::hyprcfg::write(&set, false);
}

pub fn cli(y: &crate::cmd::Sty, args: &[&str]) -> i32 {
    match args.first().copied().unwrap_or("status") {
        "status" => {
            let s = status();
            let v = version().map(|(a, b)| format!("{a}.{b:02}")).unwrap_or_else(|| "?".into());
            println!("{} {}", y.dim("niri"), v);
            println!("{} {}", y.dim(&crate::tf!("конфиг", "config", "configuração")), yami_px::paths::pretty(&s.path));
            println!("{} {}", y.dim(&crate::tf!("состояние", "state", "estado")), compcfg::status_line(&s, "niri", "niri"));
            let set = Settings::load();
            let parts: Vec<&str> = PARTS.iter().filter(|p| part_on(&set, p)).copied().collect();
            println!("{} {}", y.dim(&crate::tf!("части", "parts", "partes")), parts.join(" "));
            0
        }
        "connect" => {
            // обновление и починка (`--update`): если yami убрали из конфига нарочно, так и остаётся
            if args.contains(&"--unless-off") && off_mark().exists() {
                println!("{}", crate::tf!("yami убран из конфига niri, оставляю так (yami niri connect вернёт)", "yami was taken out of niri's config, leaving it so (yami niri connect brings it back)", "o yami foi removido da configuração do niri, deixando assim (yami niri connect o traz de volta)"));
                return 0;
            }
            compcfg::report(y, connect(compcfg::mode_of(args)))
        }
        "disconnect" => compcfg::report(y, disconnect()),
        "write" => {
            write_all();
            // установщик ждёт ответа: часть, которую niri не примет, остановит обновление, и точка
            // отката вернёт прежние файлы
            let cfg = config_path();
            if status().connected {
                if let Err(e) = validate(&cfg) {
                    eprintln!("{} {}\n{e}", y.bad("✗"), crate::tf!("niri не принимает часть yami", "niri rejects yami's part", "o niri recusa a parte do yami"));
                    return 1;
                }
            }
            0
        }
        _ => {
            eprintln!("yami niri status | connect [--replace|--insert|--unless-off] | disconnect | write");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_paths() {
        assert_eq!(parse_version("niri 26.04-yami.6 (78cbb03a)"), Some((26, 4)));
        assert_eq!(parse_version("niri 25.11 (abc)"), Some((25, 11)));
        assert_eq!(relative(Path::new("/h/.config/niri"), Path::new("/h/.config/yami/niri/yami.kdl")), "../yami/niri/yami.kdl");
    }

    #[test]
    fn touchpad_flags_follow_the_settings() {
        let mut set = crate::config::Settings::default();
        assert_eq!(super::base(&set), super::BASE);
        set.touchpad_tap = false;
        set.touchpad_natural = false;
        let b = super::base(&set);
        assert!(!b.lines().any(|l| matches!(l.trim(), "tap" | "natural-scroll")));
        assert_eq!(b.lines().count() + 2, super::BASE.lines().count());
    }

    #[test]
    fn spawned_programs() {
        assert_eq!(super::spawned(r#"spawn-at-startup "waybar""#).as_deref(), Some("waybar"));
        assert_eq!(super::spawned(r#"  spawn-at-startup "/usr/bin/mako" "--x""#).as_deref(), Some("mako"));
        assert_eq!(super::spawned(r#"spawn-sh-at-startup "qs -c noctalia-shell""#).as_deref(), Some("qs"));
        assert_eq!(super::spawned(r#"// spawn-at-startup "waybar""#).as_deref(), None);
        assert_eq!(super::spawned("binds {").as_deref(), None);
    }

    #[test]
    fn our_lines_go_after_the_header_and_come_out_whole() {
        let cfg = Path::new("/tmp/x/config.kdl");
        let mine = "// my niri\n// header\n\ninput {\n}\nbinds {\n}\n";
        let t = insert_block(mine, cfg);
        assert!(connected(&t));
        let at = t.find("include").unwrap();
        assert!(at > t.find("// header").unwrap() && at < t.find("input {").unwrap());
        assert!(!connected(mine));
    }
}
