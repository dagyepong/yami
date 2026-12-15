// Общее у конфигов, к которым yami подключается одной строкой: niri (niricfg.rs) и Hyprland
// (hyprcfg.rs). Здесь — чей конфиг связывают кнопки «подключить» (settings → system, первая настройка),
// его состояние, строка yami с шапкой (вставить, убрать), копия перед правкой, проверка самим
// композитором с откатом, чужие программы в его автозапуске (второй бар, свои уведомления…), настоящий
// файл за ссылкой и стартовый конфиг композитора, найденный в его бинаре. Что именно пишет каждый —
// в своём модуле: части yami для niri — niricfg.rs (с keys.rs, config.rs), для Hyprland — hyprcfg.rs.

use crate::comp::Comp;
use std::path::{Path, PathBuf};

/// конфиг композитора глазами yami
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub path: PathBuf,
    pub exists: bool,
    pub connected: bool,
    /// стартовый конфиг самого композитора, без правок: его лучше заменить своим
    pub stock: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// своего конфига нет или он стартовый (у niri — и конфиг yami до 3.0): свой стартовый; иначе строка в начало
    Auto,
    /// свой стартовый конфиг в любом случае (прежний — в копию)
    Replace,
    /// только строка, даже в стартовый конфиг композитора
    Insert,
}

/// `connect --replace | --insert` из терминала
pub fn mode_of(args: &[&str]) -> Mode {
    if args.contains(&"--replace") {
        Mode::Replace
    } else if args.contains(&"--insert") {
        Mode::Insert
    } else {
        Mode::Auto
    }
}

/// чей конфиг связывают кнопки и пишет yami: композитор сеанса; вне сеанса (консоль, обновление) — niri,
/// а если niri нет, но есть Hyprland — Hyprland (так же решает установщик, installer/detect.sh).
/// sway и прочим конфиг правят сами
pub fn linked() -> Comp {
    let hypr_only = || std::env::var_os("NIRI_SOCKET").is_none() && !crate::comp::installed("niri") && (crate::comp::installed("Hyprland") || crate::comp::installed("hyprland"));
    match crate::comp::running() {
        Comp::Hyprland => Comp::Hyprland,
        Comp::Niri if hypr_only() => Comp::Hyprland,
        _ => Comp::Niri,
    }
}

/// yami подключается к Hyprland (а не к niri): по этому выбираются слова и пути в настройках
pub fn hypr() -> bool {
    linked() == Comp::Hyprland
}

/// конфиг этого сеанса подключается кнопками: niri или Hyprland; у sway и прочих он остаётся их
pub fn linkable() -> bool {
    matches!(crate::comp::running(), Comp::Niri | Comp::Hyprland)
}

pub fn status() -> Status {
    if hypr() {
        crate::hyprcfg::status()
    } else {
        crate::niricfg::status()
    }
}

/// подключить yami к конфигу композитора; Ok — что сделано (для человека)
pub fn link(mode: Mode) -> Result<String, String> {
    if hypr() {
        crate::hyprcfg::connect(mode)
    } else {
        crate::niricfg::connect(mode)
    }
}

pub fn unlink() -> Result<String, String> {
    if hypr() {
        crate::hyprcfg::disconnect()
    } else {
        crate::niricfg::disconnect()
    }
}

/// второй бар, свои уведомления… в автозапуске конфига композитора
pub fn others() -> Vec<Other> {
    if hypr() {
        crate::hyprcfg::others()
    } else {
        crate::niricfg::others()
    }
}

pub fn comment_out(o: &Other) -> Result<String, String> {
    if hypr() {
        crate::hyprcfg::comment_out(o)
    } else {
        crate::niricfg::comment_out(o)
    }
}

// ── строка yami ──────────────────────────────────────────────────────────────

/// свой конфиг: шапка yami и его строка — после первых комментариев (включая блочные Lua `--[[ ... ]]`),
/// всё остальное ниже и главнее
pub fn insert_block(text: &str, comment: &str, head: &str, line: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut at = 0;
    let mut in_lua_block = false;
    while at < lines.len() {
        let t = lines[at].trim();
        if in_lua_block {
            if t.contains("]]") {
                in_lua_block = false;
            }
            at += 1;
            continue;
        }
        if comment == "--" && t.starts_with("--[[") {
            if !t[4..].contains("]]") {
                in_lua_block = true;
            }
            at += 1;
            continue;
        }
        if t.is_empty() || t.starts_with(comment) {
            at += 1;
            continue;
        }
        break;
    }
    let mut out = lines[..at].join("\n");
    if !out.is_empty() && !out.ends_with("\n\n") {
        out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" });
    }
    out.push_str(head);
    out.push_str(line);
    out.push_str("\n\n");
    out.push_str(&lines[at..].join("\n"));
    out.push('\n');
    out
}

/// убрать строку yami (ours) с её шапкой прямо над ней; пустая строка, что добавил insert_block, уходит
/// вместе с ними: две пустые подряд — одна
pub fn drop_block(text: &str, ours: impl Fn(&str) -> bool, head: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut drop = vec![false; lines.len()];
    for (i, l) in lines.iter().enumerate() {
        if ours(l) {
            drop[i] = true;
            let mut j = i;
            while j > 0 && head.lines().any(|h| h == lines[j - 1]) {
                j -= 1;
                drop[j] = true;
            }
        }
    }
    for i in 1..lines.len() {
        if drop[i - 1] && !drop[i] && lines[i].trim().is_empty() && (0..i).rev().find(|&j| !drop[j]).is_none_or(|j| lines[j].trim().is_empty()) {
            drop[i] = true;
        }
    }
    let out: Vec<&str> = lines.iter().zip(&drop).filter(|(_, d)| !**d).map(|(l, _)| *l).collect();
    out.join("\n") + "\n"
}

/// вернуть строки автозапуска, которые yami закомментировал через comment_out_in (`// yami: …`, `-- yami: …`, `# yami: …`)
pub fn uncomment_ours(text: &str, comment: &str) -> String {
    let pref = format!("{comment} yami: ");
    let mut changed = false;
    let out: Vec<&str> = text
        .lines()
        .map(|l| {
            if let Some(rest) = l.strip_prefix(&pref) {
                // не трогаем служебные комментарии самого yami (шапки и подсказки), возвращаем только строки автозапуска
                let t = rest.trim_start();
                if t.starts_with("spawn") || t.starts_with("exec") || t.contains("exec_cmd(") {
                    changed = true;
                    return rest;
                }
            }
            l
        })
        .collect();
    if changed {
        out.join("\n") + "\n"
    } else {
        text.to_string()
    }
}

/// последний бэкап, созданный compcfg::backup рядом с cfg (`<имя>.bak-yami-*`)
pub fn latest_backup(cfg: &Path) -> Option<PathBuf> {
    let dir = cfg.parent()?;
    let pref = format!("{}.bak-yami-", cfg.file_name()?.to_str()?);
    let mut best: Option<(String, PathBuf)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with(&pref) && e.path().is_file() && best.as_ref().is_none_or(|(b, _)| name > *b) {
            best = Some((name, e.path()));
        }
    }
    best.map(|(_, p)| p)
}

/// в тексте конфига нет ни одной значимой строки (только пустые и комментарии)
pub fn is_empty_config(text: &str, comment: &str) -> bool {
    text.lines().all(|l| {
        let t = l.trim();
        t.is_empty() || t.starts_with(comment)
    })
}

/// записать конфиг и дать композитору его проверить; не принял — прежний текст обратно (или файла снова нет)
pub fn write_checked(cfg: &Path, old: Option<&str>, text: &str, validate: impl Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    if let Some(d) = cfg.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    crate::config::write_atomic(cfg, text).map_err(|e| format!("{}: {e}", cfg.display()))?;
    validate(cfg).inspect_err(|_| match old {
        Some(t) => {
            let _ = crate::config::write_atomic(cfg, t);
        }
        None => {
            let _ = std::fs::remove_file(cfg);
        }
    })
}

/// что сделал connect: свой стартовый или одна строка, и где прежний конфиг
pub fn connected_note(fresh: bool, cfg: &Path, saved: Option<&Path>) -> String {
    let what = if fresh {
        crate::tf!("стартовый конфиг yami: {}", "yami's starting config: {}", "configuração inicial do yami: {}", yami_px::paths::pretty(cfg))
    } else {
        crate::tf!("одна строка yami в начале {}", "one yami line at the top of {}", "uma linha do yami no início de {}", yami_px::paths::pretty(cfg))
    };
    match saved {
        Some(b) => format!("{what} ({} {})", crate::tf!("прежний —", "the previous one is", "o anterior está em"), yami_px::paths::pretty(b)),
        None => what,
    }
}

/// копия рядом с конфигом: config.kdl.bak-yami-ГГГГММДД-ЧЧММСС
pub fn backup(cfg: &Path, text: &str) -> Result<PathBuf, String> {
    let t = yami_px::time::local_now();
    let name = format!("{}.bak-yami-{:04}{:02}{:02}-{:02}{:02}{:02}", cfg.file_name().and_then(|n| n.to_str()).unwrap_or("config"), t.year, t.mon, t.day, t.hour, t.min, t.sec);
    let mut p = cfg.with_file_name(&name);
    let mut n = 2;
    while p.exists() {
        p = cfg.with_file_name(format!("{name}-{n}"));
        n += 1;
    }
    std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(p)
}

/// файл, который на самом деле правится: ссылка (stow, свой репозиторий настроек) — то, куда она
/// ведёт; запись поверх ссылки превратила бы её в обычный файл. Ссылка в /nix/store (конфиг собрал
/// home-manager) только для чтения: строку `line` человек добавит сам
pub fn real_config(cfg: &Path, line: &str) -> Result<PathBuf, String> {
    if !std::fs::symlink_metadata(cfg).is_ok_and(|m| m.file_type().is_symlink()) {
        return Ok(cfg.to_path_buf());
    }
    let real = std::fs::canonicalize(cfg).unwrap_or_else(|_| cfg.to_path_buf());
    if real.starts_with("/nix/store") {
        return Err(crate::tf!("{} собран Nix: добавь в него сам строку\n  {}", "{} is built by Nix: add this line to it yourself\n  {}", "{} é gerado pelo Nix: adicione esta linha você mesmo\n  {}", yami_px::paths::pretty(cfg), line));
    }
    Ok(real)
}

/// ответ `yami niri|hypr connect|disconnect` в терминал
pub fn report(y: &crate::cmd::Sty, r: Result<String, String>) -> i32 {
    match r {
        Ok(m) => {
            println!("{} {m}", y.ok("✓"));
            0
        }
        Err(e) => {
            eprintln!("{} {e}", y.bad("✗"));
            1
        }
    }
}

/// состояние для `yami niri|hypr status`: name — «niri» или «Hyprland», cmd — «niri» или «hypr»
pub fn status_line(s: &Status, name: &str, cmd: &str) -> String {
    if !s.exists {
        crate::tf!("нет: `yami {} connect` положит стартовый", "missing: `yami {} connect` writes a starting one", "ausente: `yami {} connect` cria uma inicial", cmd)
    } else if s.connected {
        crate::tf!("yami подключён", "yami is connected", "o yami está conectado")
    } else if s.stock {
        crate::tf!("стартовый конфиг {}, yami не подключён: `yami {} connect`", "{}'s starting config, yami not connected: `yami {} connect`", "configuração inicial do {}, o yami não está conectado: `yami {} connect`", name, cmd)
    } else {
        crate::tf!("твой конфиг, yami не подключён: `yami {} connect` добавит одну строку", "your config, yami not connected: `yami {} connect` adds one line", "sua configuração, o yami não está conectado: `yami {} connect` adiciona uma linha", cmd)
    }
}

// ── чужие программы ──────────────────────────────────────────────────────────

/// программы, которые спорят с yami, если конфиг композитора их запускает: вид спора — для подписи
pub const OTHERS: &[(&str, &str)] = &[
    ("waybar", "bar"),
    ("ironbar", "bar"),
    ("yambar", "bar"),
    ("hyprpanel", "bar"),
    ("eww", "bar"),
    ("quickshell", "shell"),
    ("qs", "shell"),
    ("noctalia-shell", "shell"),
    ("dms", "shell"),
    ("ags", "shell"),
    ("mako", "notif"),
    ("dunst", "notif"),
    ("swaync", "notif"),
    ("fnott", "notif"),
    ("swaybg", "wall"),
    ("swww-daemon", "wall"),
    ("swww", "wall"),
    ("hyprpaper", "wall"),
    ("mpvpaper", "wall"),
    ("swayidle", "idle"),
    ("hypridle", "idle"),
];

/// чужая программа в автозапуске конфига композитора
#[derive(Clone, Debug)]
pub struct Other {
    pub prog: &'static str,
    pub kind: &'static str,
    /// строка целиком, как в файле: по ней и закомментируем (номер мог уехать)
    pub line: String,
}

/// чужие программы в тексте конфига; start — имя программы, которую строка запускает при входе (без пути)
pub fn others_in(text: &str, start: impl Fn(&str) -> Option<String>) -> Vec<Other> {
    let mut v: Vec<Other> = vec![];
    for l in text.lines() {
        let Some(p) = start(l) else { continue };
        if let Some((prog, kind)) = OTHERS.iter().find(|(n, _)| *n == p) {
            if !v.iter().any(|o| o.prog == *prog) {
                v.push(Other { prog, kind, line: l.to_string() });
            }
        }
    }
    v
}

/// закомментировать строку автозапуска (comment — «//», «--» или «#»); копия конфига рядом, композитор
/// проверяет результат, не принял — всё как было
pub fn comment_out_in(cfg: &Path, o: &Other, comment: &str, validate: impl Fn(&Path) -> Result<(), String>) -> Result<String, String> {
    let text = std::fs::read_to_string(cfg).map_err(|e| e.to_string())?;
    if !text.lines().any(|l| l == o.line) {
        return Err(crate::tf!("строки с {} в конфиге уже нет", "the {} line is no longer in the config", "a linha do {} já não está na configuração", o.prog));
    }
    let new: Vec<String> = text.lines().map(|l| if l == o.line { format!("{comment} yami: {l}") } else { l.to_string() }).collect();
    let saved = backup(cfg, &text)?;
    write_checked(cfg, Some(&text), &(new.join("\n") + "\n"), validate)?;
    Ok(crate::tf!("{} больше не запускается со входом (копия: {})", "{} no longer starts at login (a copy: {})", "{} não inicia mais com o login (cópia: {})", o.prog, yami_px::paths::pretty(&saved)))
}

// ── бинарь композитора ───────────────────────────────────────────────────────

/// программа в PATH: путь к ней
pub fn exe(bin: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(bin)).find(|p| p.is_file())
}

/// `needle` — кусок файла `file`; файл отображается в память, а не читается (бинарь композитора —
/// десятки МБ). Так узнаётся стартовый конфиг niri и Hyprland: его текст вшит в их бинарь
pub fn file_contains(file: &Path, needle: &[u8]) -> bool {
    use std::os::unix::io::AsRawFd;
    let Ok(f) = std::fs::File::open(file) else { return false };
    let len = f.metadata().map(|m| m.len() as usize).unwrap_or(0);
    if needle.is_empty() || len < needle.len() {
        return false;
    }
    // SAFETY: отображение только для чтения своего открытого файла, снимается здесь же; memmem не
    // выходит за переданные длины
    unsafe {
        let m = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, f.as_raw_fd(), 0);
        if m == libc::MAP_FAILED {
            return false;
        }
        let hit = !libc::memmem(m, len, needle.as_ptr().cast(), needle.len()).is_null();
        libc::munmap(m, len);
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_inside_a_binary_is_found_whole() {
        let d = yami_px::paths::private_tmp("yami-test-comp").unwrap();
        let f = d.join("niri");
        std::fs::write(&f, b"\x7fELF\0\0// config\nbinds {}\n\0\0tail").unwrap();
        assert!(file_contains(&f, b"// config\nbinds {}\n"));
        assert!(!file_contains(&f, b"// config\nbinds {}\nmore"));
        assert!(!file_contains(&d.join("none"), b"x"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_block_goes_in_and_out_leaving_the_file_as_it_was() {
        let head = "// yami: head\n";
        let mine = "// my config\n\ninput {}\n";
        let t = insert_block(mine, "//", head, "include \"x\"");
        assert!(t.find("include").unwrap() < t.find("input").unwrap(), "{t}");
        assert_eq!(drop_block(&t, |l| l.starts_with("include"), head), mine);
        let lua = insert_block("hl.config({})\n", "--", "-- yami\n", "dofile(x)");
        assert_eq!(drop_block(&lua, |l| l.starts_with("dofile"), "-- yami\n"), "hl.config({})\n");
    }

    #[test]
    fn programs_that_fight_yami() {
        let o = others_in("spawn waybar\nspawn mako\nspawn waybar -c x\n# spawn dunst\n", |l| l.strip_prefix("spawn ").map(|r| r.split(' ').next().unwrap_or("").to_string()));
        assert_eq!(o.iter().map(|o| o.prog).collect::<Vec<_>>(), ["waybar", "mako"]);
        assert_eq!(o[0].line, "spawn waybar");
    }
}
