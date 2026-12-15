//! Установка модуля из одного файла: `yami-x install` спрашивает настройки, показывает, что изменит,
//! и ставит только после «да». Всё, что модулю нужно на диске (.desktop, порталы, службы D-Bus),
//! вшито в бинарь. Без терминала и без --yes не ставит ничего.

use crate::{i18n, paths};
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

/// текст на трёх языках: русский, английский, бразильский португальский
pub type Tr = [&'static str; 3];

// установка модуля — русский, английский, португальский; остальные языки — по-английски
fn tr(t: &Tr) -> &'static str {
    if i18n::pt_br() {
        t[2]
    } else if i18n::translated() {
        t[1]
    } else {
        t[0]
    }
}

/// файл внутри XDG_DATA_HOME; @BIN@ в тексте заменяется путём к установленному бинарю
pub struct Asset {
    pub path: &'static str,
    pub body: &'static str,
}

/// то, что меняет поведение системы, — только если человек согласился (по умолчанию «нет»)
pub struct Choice {
    pub ask: Tr,
    pub assets: &'static [Asset],
    /// сделать модуль программой по умолчанию для типов файлов из его .desktop
    pub default_app: bool,
    /// что сделать после установки самому
    pub note: Option<Tr>,
}

pub struct Spec {
    pub name: &'static str,
    pub version: &'static str,
    pub about: Tr,
    pub deps: &'static str,
    pub assets: &'static [Asset],
    pub choices: &'static [Choice],
}

/// install, uninstall, deps; другая команда — None, программа работает дальше как обычно.
/// args — без имени программы
pub fn dispatch(spec: &Spec, args: &[String]) -> Option<i32> {
    let (cmd, rest) = args.split_first()?;
    match cmd.as_str() {
        "install" => Some(run(rest, |o| install(spec, o))),
        "uninstall" => Some(run(rest, |o| uninstall(spec, o))),
        "deps" => {
            println!("{}", spec.deps);
            Some(0)
        }
        _ => None,
    }
}

#[derive(Default, Debug, PartialEq)]
struct Opts {
    yes: bool,
    all: bool,
    look: Option<String>,
    lang: Option<String>,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-y" | "--yes" => o.yes = true,
            "--all" => o.all = true,
            "--look" => match it.next().map(String::as_str) {
                Some(v @ ("plain" | "yami")) => o.look = Some(v.to_string()),
                _ => return Err("--look plain|yami".into()),
            },
            "--lang" => match it.next().map(|v| i18n::normalize(v)) {
                Some(v) if !v.is_empty() => o.lang = Some(v.to_string()),
                _ => return Err("--lang ru|en|pt-BR".into()),
            },
            other => return Err(format!("unknown option: {other} (--yes, --all, --look plain|yami, --lang ru|en|pt-BR)")),
        }
    }
    Ok(o)
}

fn run(args: &[String], f: impl FnOnce(&Opts) -> i32) -> i32 {
    match parse(args) {
        Ok(o) => {
            i18n::set(o.lang.as_deref().unwrap_or(""));
            f(&o)
        }
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}

fn line() -> Option<String> {
    let mut s = String::new();
    match std::io::stdin().lock().read_line(&mut s) {
        Ok(n) if n > 0 => Some(s.trim().to_string()),
        _ => None,
    }
}

fn prompt(text: &str) {
    print!("{text}");
    let _ = std::io::stdout().flush();
}

fn is_yes(a: &str) -> bool {
    a.chars().next().is_some_and(|c| matches!(c.to_lowercase().next(), Some('y' | 'д' | 's')))
}

/// да или нет; пустой ввод и конец ввода — нет
fn ask_yes(q: &str) -> bool {
    prompt(&format!("{q} [y/N] "));
    line().is_some_and(|a| is_yes(&a))
}

/// номер из списка; пустой или неверный ввод — первый пункт
fn ask_pick(q: &str, items: &[(&'static str, Tr)]) -> &'static str {
    println!("{q}");
    for (i, (_, label)) in items.iter().enumerate() {
        println!("  {}) {}", i + 1, tr(label));
    }
    prompt(&format!("[1-{}] ", items.len()));
    let i = line().and_then(|a| a.parse::<usize>().ok()).filter(|n| (1..=items.len()).contains(n)).unwrap_or(1);
    items[i - 1].0
}

fn interactive() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

const NO_TTY: Tr = [
    "Здесь не у кого спросить подтверждение. Запусти в терминале или добавь --yes.",
    "There is no one to ask for confirmation. Run it in a terminal or add --yes.",
    "Não há quem confirme. Execute em um terminal ou adicione --yes.",
];
const CANCELLED: Tr = ["Отменено, ничего не изменено.", "Cancelled, nothing was changed.", "Cancelado, nada foi alterado."];

fn bin_dir() -> PathBuf {
    std::env::var_os("PREFIX").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| paths::home().join(".local")).join("bin")
}

fn short(p: &Path) -> String {
    match p.strip_prefix(paths::home()) {
        Ok(r) => format!("~/{}", r.display()),
        Err(_) => p.display().to_string(),
    }
}

fn desktop_of(spec: &Spec) -> Option<&'static Asset> {
    spec.assets.iter().find(|a| a.path.starts_with("applications/") && a.path.ends_with(&format!("/{}.desktop", spec.name)))
}

fn mimes(body: &str) -> Vec<String> {
    body.lines().find_map(|l| l.strip_prefix("MimeType=")).map(|v| v.split(';').filter(|m| !m.is_empty()).map(String::from).collect()).unwrap_or_default()
}

/// копия рядом и переименование: работающая программа остаётся при старом файле, полный диск не
/// оставит половину нового. Установленный бинарь сам себя не копирует
fn put_self(to: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let me = paths::self_exe();
    if let (Ok(a), Ok(b)) = (me.canonicalize(), to.canonicalize()) {
        if a == b {
            return Ok(());
        }
    }
    let dir = to.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let pid = std::process::id();
    let (tmp, mut dst) = {
        use std::os::unix::fs::OpenOptionsExt;
        let mut opened = None;
        for i in 0..32u32 {
            let cand = dir.join(format!(".{name}.new~{pid}-{i}"));
            match std::fs::OpenOptions::new().write(true).create_new(true).custom_flags(libc::O_NOFOLLOW).open(&cand) {
                Ok(f) => {
                    opened = Some((cand, f));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        opened.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::AlreadyExists))?
    };
    let done = std::fs::File::open(&me)
        .and_then(|mut src| std::io::copy(&mut src, &mut dst))
        .and_then(|_| dst.set_permissions(std::fs::Permissions::from_mode(0o755)))
        .and_then(|_| dst.sync_all())
        .and_then(|_| {
            drop(dst);
            std::fs::rename(&tmp, to)
        });
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

fn install(spec: &Spec, o: &Opts) -> i32 {
    let ask = !o.yes;
    if ask && !interactive() {
        eprintln!("{}", tr(&NO_TTY));
        return 2;
    }
    println!("{} {}: {}\n", spec.name, spec.version, tr(&spec.about));

    // общий вид пишет шелл или первая установка; чужие настройки установщик не трогает
    let style = paths::style_file();
    let mut settings = None;
    if !style.exists() && !paths::shell_settings().exists() {
        let lang = match (&o.lang, ask) {
            (Some(l), _) => l.clone(),
            (None, false) => String::new(),
            (None, true) => {
                // названия языков — на них самих
                let mut items: Vec<(&'static str, Tr)> = vec![("", ["как в системе", "same as the system", "o mesmo do sistema"])];
                items.extend(i18n::LANGS.iter().map(|(c, n)| (*c, [*n; 3])));
                ask_pick(tr(&["Язык:", "Language:", "Idioma:"]), &items).to_string()
            }
        };
        i18n::set(&lang);
        let look = match (&o.look, ask) {
            (Some(l), _) => l.clone(),
            (None, false) => "plain".to_string(),
            (None, true) => ask_pick(tr(&["Вид:", "Look:", "Aparência:"]), &[("plain", ["нейтральный", "neutral", "neutra"]), ("yami", ["пиксельный yami", "the yami pixel look", "o visual em pixels do yami"])]).to_string(),
        };
        let mut v = serde_json::json!({ "preset": look });
        if look == "yami" {
            v["palette"] = "ash".into();
        }
        if !lang.is_empty() {
            v["lang"] = lang.into();
        }
        settings = Some(v);
    }

    let picked: Vec<&Choice> = spec.choices.iter().filter(|c| o.all || (ask && ask_yes(tr(&c.ask)))).collect();

    let bin = bin_dir().join(spec.name);
    let data = paths::data_dir();
    let assets: Vec<&Asset> = spec.assets.iter().chain(picked.iter().flat_map(|c| c.assets.iter())).collect();
    let default_for = if picked.iter().any(|c| c.default_app) { desktop_of(spec).map(|a| mimes(a.body)).unwrap_or_default() } else { vec![] };

    println!("\n{}", tr(&["Будет сделано:", "This will be done:", "Será feito:"]));
    println!("  + {}", short(&bin));
    for a in &assets {
        println!("  + {}", short(&data.join(a.path)));
    }
    if !default_for.is_empty() {
        println!("  + {} ({})", tr(&["программа по умолчанию, типов файлов", "the default program, file types", "o programa padrão, tipos de arquivo"]), default_for.len());
    }
    if let Some(v) = &settings {
        println!("  + {}  {v}", short(&style));
    }
    if ask && !ask_yes(&format!("\n{}", tr(&["Поставить?", "Install?", "Instalar?"]))) {
        println!("{}", tr(&CANCELLED));
        return 1;
    }

    let bin_text = bin.to_string_lossy().to_string();
    if bin_text.contains(['\n', '\r']) {
        eprintln!("{}: invalid install path", spec.name);
        return 1;
    }
    let bin_exec = desktop_exec(&bin_text);
    let dbus_exec = dbus_exec(&bin_text);
    // сперва бинарь, затем файлы: если запись файла сорвалась — откатываем созданные файлы
    if let Err(e) = put_self(&bin) {
        eprintln!("{}: {e}", spec.name);
        return 1;
    }
    let mut created: Vec<PathBuf> = vec![];
    let mut err = None;
    for a in &assets {
        let dst = data.join(a.path);
        let existed = dst.symlink_metadata().is_ok();
        let sub = if a.path.ends_with(".desktop") {
            &bin_exec
        } else if a.path.ends_with(".service") {
            &dbus_exec
        } else {
            &bin_text
        };
        if let Err(e) = paths::write_atomic(&dst, &a.body.replace("@BIN@", sub)) {
            err = Some(e);
            break;
        }
        if !existed {
            created.push(dst);
        }
    }
    if err.is_none() {
        if let Some(v) = &settings {
            let existed = style.symlink_metadata().is_ok();
            if let Err(e) = paths::write_atomic(&style, &format!("{v}\n")) {
                err = Some(e);
            } else if !existed {
                created.push(style.clone());
            }
        }
    }
    if let Some(e) = err {
        for p in created.into_iter().rev() {
            let _ = std::fs::remove_file(p);
        }
        eprintln!("{}: {e}", spec.name);
        return 1;
    }
    let has_dbus = assets.iter().any(|a| a.path.starts_with("dbus-1/services/"));
    let has_desktop = assets.iter().any(|a| a.path.ends_with(".desktop"));
    refresh_session_caches(has_dbus, has_desktop);
    if !default_for.is_empty() {
        let ok = std::process::Command::new("xdg-mime").arg("default").arg(format!("{}.desktop", spec.name)).args(&default_for).status().is_ok_and(|s| s.success());
        if !ok {
            eprintln!("{}", tr(&["Не вышло назначить программой по умолчанию: нужен xdg-mime.", "Could not set the default program: xdg-mime is needed.", "Não foi possível definir o programa padrão: é preciso o xdg-mime."]));
        }
    }
    println!("\n{}: {}", spec.name, short(&bin));
    for c in &picked {
        if let Some(n) = &c.note {
            println!("{}", tr(n));
        }
    }
    let in_path = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| Some(d.as_path()) == bin.parent()));
    if !in_path {
        println!("{} {}", tr(&["Этой папки нет в PATH:", "This folder is not in PATH:", "Esta pasta não está no PATH:"]), bin.parent().map(short).unwrap_or_default());
    }
    0
}

/// экранировать путь к бинарю для Exec= в D-Bus .service (g_shell_parse_argv)
fn dbus_exec(bin: &str) -> String {
    if !bin.chars().any(|c| " \t\n\"'\\><~|&;$*?#()`".contains(c)) {
        return bin.to_string();
    }
    let mut out = String::with_capacity(bin.len() + 4);
    out.push('"');
    for c in bin.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// экранировать путь к бинарю для поля Exec= в .desktop (Desktop Entry Specification:
/// сперва строковый анэскейп `\\`, затем токенизация Exec в кавычках)
fn desktop_exec(bin: &str) -> String {
    let needs_quote = bin.chars().any(|c| " \t\n\"'\\><~|&;$*?#()`".contains(c));
    let escaped_pct = bin.replace('%', "%%");
    if !needs_quote {
        return escaped_pct;
    }
    let mut quoted = String::with_capacity(escaped_pct.len() + 4);
    quoted.push('"');
    for c in escaped_pct.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    // второй уровень: Desktop Entry parser снимает один уровень '\' со строкового значения до разбора Exec
    quoted.replace('\\', "\\\\")
}

/// тихо обновить кэши D-Bus и .desktop после установки или удаления
fn refresh_session_caches(has_dbus: bool, has_desktop: bool) {
    let quiet = |prog: &str, args: &[&str]| {
        let _ = std::process::Command::new(prog).args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    };
    if has_dbus {
        quiet("busctl", &["--user", "call", "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ReloadConfig"]);
    }
    if has_desktop {
        let apps = paths::data_dir().join("applications");
        if apps.is_dir() {
            if let Some(s) = apps.to_str() {
                quiet("update-desktop-database", &[s]);
            }
        }
    }
}

/// остановить работающий демон этого модуля (того же UID, не текущий процесс) перед удалением
fn stop_running_daemon(name: &str, bin: &Path) {
    if name == "yami-connect" && bin.is_file() {
        let _ = std::process::Command::new(bin).arg("quit").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
        return;
    }
    if name != "yami-agents" && name != "yami-files" {
        return;
    }
    use std::os::unix::fs::MetadataExt;
    let me_uid = unsafe { libc::getuid() };
    let self_pid = std::process::id();
    let Ok(rd) = std::fs::read_dir("/proc") else { return };
    for e in rd.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        if pid == self_pid || pid <= 1 {
            continue;
        }
        let dir = e.path();
        if !std::fs::metadata(&dir).is_ok_and(|m| m.uid() == me_uid) {
            continue;
        }
        let Ok(comm) = std::fs::read_to_string(dir.join("comm")) else { continue };
        if comm.trim_end_matches('\n') != name {
            continue;
        }
        if name == "yami-files" {
            let Ok(cmd) = std::fs::read(dir.join("cmdline")) else { continue };
            if !cmd.split(|&b| b == 0).any(|a| a == b"--portal") {
                continue;
            }
        }
        // SAFETY: pid принадлежит текущему UID и != self_pid
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
    }
}

/// убрать ссылки на удалённый бэкенд портала из *-portals.conf, написанных yami (`# yami:`)
fn drop_portal_backend(backend: &str) {
    let dir = paths::config_dir().join("xdg-desktop-portal");
    for name in ["niri-portals.conf", "hyprland-portals.conf", "sway-portals.conf"] {
        let p = dir.join(name);
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        if !text.starts_with("# yami:") {
            continue;
        }
        let mut changed = false;
        let mut out = String::new();
        for l in text.lines() {
            if !l.trim_start().starts_with('#') {
                if let Some((k, v)) = l.split_once('=') {
                    let items: Vec<&str> = v.split(';').filter(|x| !x.is_empty()).collect();
                    if items.contains(&backend) {
                        changed = true;
                        let rest: Vec<&str> = items.into_iter().filter(|x| *x != backend).collect();
                        if !rest.is_empty() {
                            out.push_str(&format!("{k}={}\n", rest.join(";")));
                        }
                        continue;
                    }
                }
            }
            out.push_str(l);
            out.push('\n');
        }
        if changed {
            let _ = paths::write_atomic(&p, &out);
        }
    }
}
fn mime_without(text: &str, app: &str) -> String {
    let mut out = String::new();
    for l in text.lines() {
        match l.split_once('=') {
            Some((k, v)) if !l.starts_with('[') && !l.starts_with('#') && v.split(';').any(|a| a == app) => {
                let rest: Vec<&str> = v.split(';').filter(|a| !a.is_empty() && *a != app).collect();
                if !rest.is_empty() {
                    out.push_str(&format!("{k}={};\n", rest.join(";")));
                }
            }
            _ => {
                out.push_str(l);
                out.push('\n');
            }
        }
    }
    out
}

fn uninstall(spec: &Spec, o: &Opts) -> i32 {
    if !o.yes && !interactive() {
        eprintln!("{}", tr(&NO_TTY));
        return 2;
    }
    let data = paths::data_dir();
    let bin = bin_dir().join(spec.name);
    let mut files = vec![bin.clone()];
    files.extend(spec.assets.iter().chain(spec.choices.iter().flat_map(|c| c.assets.iter())).map(|a| data.join(a.path)));
    let icon = data.join(format!("icons/hicolor/scalable/apps/{}.svg", spec.name));
    if icon.symlink_metadata().is_ok() {
        files.push(icon);
    }
    files.retain(|f| f.symlink_metadata().is_ok());
    if files.is_empty() {
        println!("{}: {}", spec.name, tr(&["не установлен", "not installed", "não instalado"]));
        return 0;
    }
    println!("{}", tr(&["Будет удалено (настройки останутся):", "This will be removed (settings stay):", "Será removido (as configurações ficam):"]));
    for f in &files {
        println!("  - {}", short(f));
    }
    if !o.yes && !ask_yes(tr(&["Удалить?", "Remove?", "Remover?"])) {
        println!("{}", tr(&CANCELLED));
        return 1;
    }
    stop_running_daemon(spec.name, &bin);
    let mut code = 0;
    for f in &files {
        if let Err(e) = std::fs::remove_file(f) {
            eprintln!("{}: {e}", f.display());
            code = 1;
        }
    }
    let list = paths::config_dir().join("mimeapps.list");
    if let Ok(text) = std::fs::read_to_string(&list) {
        let cleaned = mime_without(&text, &format!("{}.desktop", spec.name));
        if cleaned != text && paths::write_atomic(&list, &cleaned).is_err() {
            code = 1;
        }
    }
    // если у модуля был бэкенд портала — убрать его из *-portals.conf, написанных yami
    for a in spec.assets.iter().chain(spec.choices.iter().flat_map(|c| c.assets.iter())) {
        if let Some(backend) = a.path.strip_prefix("xdg-desktop-portal/portals/").and_then(|n| n.strip_suffix(".portal")) {
            drop_portal_backend(backend);
        }
    }
    let has_dbus = spec.assets.iter().chain(spec.choices.iter().flat_map(|c| c.assets.iter())).any(|a| a.path.starts_with("dbus-1/services/"));
    let has_desktop = spec.assets.iter().chain(spec.choices.iter().flat_map(|c| c.assets.iter())).any(|a| a.path.ends_with(".desktop"));
    refresh_session_caches(has_dbus, has_desktop);
    if code == 0 {
        println!("{}", tr(&["Удалено.", "Removed.", "Removido."]));
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(a: &[&str]) -> Vec<String> {
        a.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn options() {
        assert_eq!(parse(&s(&["--yes", "--all", "--look", "yami", "--lang", "pt_BR.UTF-8"])).unwrap(), Opts { yes: true, all: true, look: Some("yami".into()), lang: Some("pt-BR".into()) });
        assert!(parse(&s(&["--look", "shiny"])).is_err());
        assert!(parse(&s(&["--lang", "ja"])).is_err());
        assert!(parse(&s(&["--force"])).is_err());
    }

    #[test]
    fn only_a_clear_yes_counts() {
        for a in ["y", "Y", "yes", "д", "Да", "s", "sim"] {
            assert!(is_yes(a), "{a}");
        }
        for a in ["", "n", "нет", "1"] {
            assert!(!is_yes(a), "{a}");
        }
    }

    #[test]
    fn other_commands_are_left_to_the_program() {
        let spec = Spec { name: "x", version: "1", about: ["", "", ""], deps: "none", assets: &[], choices: &[] };
        assert_eq!(dispatch(&spec, &s(&["shot"])), None);
        assert_eq!(dispatch(&spec, &[]), None);
        assert_eq!(dispatch(&spec, &s(&["deps"])), Some(0));
        assert_eq!(dispatch(&spec, &s(&["install", "--nope"])), Some(2));
    }

    #[test]
    fn mime_types_come_from_the_desktop_file() {
        assert_eq!(mimes("[Desktop Entry]\nMimeType=image/png;image/gif;\nExec=x"), vec!["image/png", "image/gif"]);
        assert!(mimes("[Desktop Entry]\nExec=x").is_empty());
    }

    #[test]
    fn removal_keeps_every_other_default() {
        let t = "[Default Applications]\nimage/png=yami-view.desktop\nimage/gif=gimp.desktop;yami-view.desktop;\ntext/plain=kate.desktop\n# yami-view.desktop=x\n";
        assert_eq!(mime_without(t, "yami-view.desktop"), "[Default Applications]\nimage/gif=gimp.desktop;\ntext/plain=kate.desktop\n# yami-view.desktop=x\n");
    }
}
