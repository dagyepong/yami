// Установка и откат обновлений: процесс `yami update apply | to | rollback` (отдельно от шелла),
// его замок, прогресс в update.log, копии прежних бинарей, снимок настроек перед переходом на
// более старый выпуск, возвращение шелла после.

use crate::update::*;
use crate::config::Settings;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

// ── установка и откат (процесс `yami update apply`, отдельно от шелла) ─────
/// замок: две установки сразу не пойдут
/// файл держится открытым, пока жив замок: закрытие снимает flock
pub struct Lock(#[allow(dead_code)] std::fs::File);
pub fn lock() -> Option<Lock> {
    use std::os::unix::io::AsRawFd;
    let p = yami_px::paths::cache_dir().join("yami/update.lock");
    let _ = std::fs::create_dir_all(p.parent()?);
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(p).ok()?;
    // SAFETY: flock на своём открытом файле; снимается при закрытии
    (unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(Lock(f))
}

/// шаг установки: в терминал и в шелл (вкладка показывает, где мы)
pub(crate) fn progress(s: &str) {
    println!("  ▪ {s}");
    let _ = crate::ipc::send(&format!("update-progress {s}"));
}

/// последние строки update.log (без цветов и пустых) и размер файла; читается только хвост
pub fn log_tail() -> (Vec<String>, u64) {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(log_path()) else { return (vec![], 0) };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let from = len.saturating_sub(16 * 1024);
    let mut buf = vec![];
    if f.seek(SeekFrom::Start(from)).is_err() || f.take(16 * 1024).read_to_end(&mut buf).is_err() {
        return (vec![], len);
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.lines().skip(usize::from(from > 0)).map(|l| strip_ansi(l).trim().to_string()).filter(|l| !l.is_empty()).collect();
    let keep = lines.len().saturating_sub(40);
    lines.drain(..keep);
    (lines, len)
}

/// «[3/8] шаг» → (3, 8) и текст без счётчика
pub fn step_of(s: &str) -> (Option<(u32, u32)>, &str) {
    let Some(rest) = s.strip_prefix('[') else { return (None, s) };
    let Some((nums, text)) = rest.split_once(']') else { return (None, s) };
    let Some((k, n)) = nums.split_once('/') else { return (None, s) };
    match (k.trim().parse(), n.trim().parse()) {
        (Ok(k), Ok(n)) if n > 0 => (Some((k, n)), text.trim()),
        _ => (None, s),
    }
}

pub(crate) fn copy_bins(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for b in ["yami-shell", "yami-setup", "yami-files", "yami-view", "yami-play", "yami-shot", "yami-connect", "yami-agents"] {
        let src = from.join(b);
        if src.exists() {
            // через временное имя: работающий бинарь подменяется целиком (rename), не переписывается
            let tmp = to.join(format!(".{b}.new"));
            std::fs::copy(&src, &tmp)?;
            std::fs::rename(&tmp, to.join(b))?;
        }
    }
    Ok(())
}

/// очистить update.log после взятия замка (чтобы параллельный запуск не стирал чужой лог)
fn reset_log_locked() {
    let log = log_path();
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&log) {
        let _ = f.set_len(0);
    }
}

/// поставить найденное обновление; Err — почему нет
pub fn apply(set: &Settings) -> Result<String, String> {
    require_enabled()?;
    let Some(_l) = lock() else { return Err(crate::tf!("обновление уже идёт", "an update is already running", "uma atualização já está em andamento")) };
    reset_log_locked();
    progress(&crate::tf!("проверяю, что нового", "checking what is new", "verificando novidades"));
    let i = check(set);
    if !i.err.is_empty() {
        return Err(i.err);
    }
    if !i.available {
        return Ok(crate::tf!("уже свежее: {}", "already up to date: {}", "já está atualizado: {}", installed().version));
    }
    if !i.sig_ok(&set.update_verify) {
        return Err(crate::tf!("{} — не ставлю (настройки → обновления → подписи)", "{}: not installing (settings → updates → signatures)", "{}: não será instalado (configurações → atualizações → assinaturas)", sig_text(&i.sig)));
    }
    build_install(&i)?;
    Ok(crate::tf!("установлено: {}", "installed: {}", "instalado: {}", i.latest))
}

/// перейти на выбранный выпуск (тег vX.Y.Z или X.Y.Z), старее или новее установленного.
/// Ставится только то, что проходит правило подписей, как и обычное обновление
pub fn install_tag(set: &Settings, want: &str) -> Result<String, String> {
    require_enabled()?;
    let Some(_l) = lock() else { return Err(crate::tf!("обновление уже идёт", "an update is already running", "uma atualização já está em andamento")) };
    reset_log_locked();
    let tag = format!("v{}", want.trim().trim_start_matches('v'));
    if ver(&tag).is_empty() || !tag[1..].chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err(crate::tf!("нет такой версии: {}", "no such version: {}", "versão inexistente: {}", want));
    }
    progress(&crate::tf!("ищу {}", "looking for {}", "procurando {}", tag));
    let st = installed();
    let dir = ensure_clone(set, &st)?;
    git(&dir, &["fetch", "-q", "--tags", "origin"]).map_err(explain)?;
    let Ok(target) = git(&dir, &["rev-parse", "-q", "--verify", &format!("refs/tags/{tag}^{{commit}}")]) else {
        return Err(crate::tf!("нет такой версии: {}", "no such version: {}", "versão inexistente: {}", tag));
    };
    let known = has_commit(&dir, &st.commit);
    let mut i = Info { latest: tag[1..].to_string(), reference: tag.clone(), target, available: true, at: now(), ..Default::default() };
    i.sig = verify(&dir, &st, known, &set.update_verify, "verify-tag", &tag_ref(&tag));
    if !i.sig_ok(&set.update_verify) {
        return Err(crate::tf!("{} — не ставлю (настройки → обновления → подписи)", "{}: not installing (settings → updates → signatures)", "{}: não será instalado (configurações → atualizações → assinaturas)", sig_text(&i.sig)));
    }
    if st.commit == i.target {
        return Ok(crate::tf!("{} уже стоит", "{} is already installed", "{} já está instalado", tag));
    }
    build_install(&i)?;
    Ok(crate::tf!("установлено: {}", "installed: {}", "instalado: {}", i.latest))
}

/// сборка и установка коммита i.target из своего клона; прежние бинари — в откат
pub(crate) fn build_install(i: &Info) -> Result<(), String> {
    require_enabled()?;
    let dir = clone_dir();
    // прошлый переход оборвался посреди checkout: это не правки, а его остатки
    checkout_undo(&dir);
    if !git(&dir, &["status", "--porcelain", "--untracked-files=no"]).unwrap_or_default().is_empty() {
        return Err(crate::tf!("в {} есть правки — убери их, и обновлю", "{} has local edits: remove them and update again", "{} tem alterações locais: remova-as e atualize novamente", dir.display()));
    }
    let from = installed().version;
    progress(&crate::tf!("перехожу на {}", "switching to {}", "trocando para {}", i.reference));
    checkout(&dir, &i.target).map_err(explain)?;
    // прежние бинари и запись об установке — в сторону; точкой отката станут, только если установщик
    // бинари заменил: упавшая сборка не стирает прежнюю точку отката
    let stage = stage_dir();
    let _ = std::fs::remove_dir_all(&stage);
    copy_bins(&bin_dir(), &stage).map_err(|e| e.to_string())?;
    let _ = std::fs::copy(stamp_path(), stage.join("install.json"));
    // старая версия не знает новых настроек и при сохранении их выкинет: снимок, вернутся при обновлении
    if older(&i.latest, &from) {
        snapshot_settings(&from);
    }
    if older(&i.latest, "3.0.0") {
        crate::dirs::back_to_old();
    }
    progress(&crate::tf!("сборка и установка (несколько минут)", "build and install (a few minutes)", "compilar e instalar (alguns minutos)"));
    let mut ch = Command::new("bash")
        .arg(dir.join("install.sh"))
        .arg("--update")
        .env("YAMI_UPDATE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(out) = ch.stdout.take() {
        use std::io::BufRead;
        for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            // шаги установщика («▪ …») — в шелл, остальное — только в лог
            let clean: String = strip_ansi(&l);
            let c = clean.trim();
            if let Some(s) = c.strip_prefix('▪').or_else(|| c.strip_prefix('▸')).or_else(|| c.strip_prefix('✗')) {
                progress(s.trim());
            } else if !c.is_empty() {
                println!("    {c}");
            }
        }
    }
    let ok = ch.wait().map(|s| s.success()).unwrap_or(false);
    keep_stage(&stage);
    // установщик выбранной версии мог не поднять шелл (у старых был такой баг): поднимаем сами
    ensure_shell();
    if !ok {
        return Err(crate::tf!("установка не удалась — подробности в {}", "install failed: details in {}", "falha na instalação: detalhes em {}", log_path().display()));
    }
    if !older(&i.latest, &from) {
        restore_settings(&i.latest);
    }
    Ok(())
}

fn stage_dir() -> PathBuf {
    prev_dir().with_file_name("prev.new")
}

/// бинари в bin_dir уже не те, что отложены перед установкой: отложенные — новая точка отката;
/// те же — установка до них не дошла, прежняя точка отката остаётся
pub(crate) fn keep_stage(stage: &Path) {
    let same = |a: &Path, b: &Path| match (std::fs::read(a), std::fs::read(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    };
    let old = stage.join("yami-shell");
    if old.exists() && !same(&old, &bin_dir().join("yami-shell")) {
        let _ = std::fs::remove_dir_all(prev_dir());
        if std::fs::rename(stage, prev_dir()).is_ok() {
            return;
        }
    }
    let _ = std::fs::remove_dir_all(stage);
}

/// строка похожа на номер версии (X.Y или vX.Y.Z), а не на hex-хэш коммита
fn is_semver(s: &str) -> bool {
    let t = s.trim_start_matches('v');
    let mut parts = t.split('.');
    let Some(first) = parts.next() else { return false };
    let Some(second) = parts.next() else { return false };
    !first.is_empty() && first.bytes().all(|b| b.is_ascii_digit()) && !second.is_empty() && second.bytes().all(|b| b.is_ascii_digit())
}

/// a старее b (по номерам версий; пустое или hex-хэш — не старее)
pub(crate) fn older(a: &str, b: &str) -> bool {
    is_semver(a) && is_semver(b) && ver(a) < ver(b)
}

/// шелл отвечает на сокете; если нет за ~6 с — новый цикл автозапуска niri (второй экземпляр
/// уходит сам). Игру не трогаем: при ней установщик шелл не перезапускал, он жив
pub(crate) fn ensure_shell() {
    let up = || (0..60).any(|_| crate::ipc::send("ping") || { std::thread::sleep(std::time::Duration::from_millis(100)); false });
    if up() || std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    let bin = bin_dir().join("yami-shell").to_string_lossy().replace('\'', "'\\''");
    println!("  {}", crate::tf!("шелл не ответил — запускаю его снова", "the shell did not answer: starting it again", "o shell não respondeu: iniciando novamente"));
    crate::comp::spawn_sh(&format!("until '{bin}'; do sleep 1; done"));
    if !up() {
        println!("  {}", crate::tf!("шелл так и не запустился: yami run в терминале покажет почему", "the shell did not start: yami run in a terminal shows why", "o shell não iniciou: yami run no terminal mostra o motivo"));
    }
}

pub(crate) fn snap_path() -> PathBuf {
    crate::config::state_dir().join("settings-newer.json")
}

/// перед переходом на старую версию: настройки, как есть, с версией, из которой ушли
pub(crate) fn snapshot_settings(from: &str) {
    let Ok(text) = std::fs::read_to_string(crate::config::settings_path()) else { return };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return };
    // снимок уже есть (откат через несколько версий) — первый, самый полный, не трогаем
    if snap_path().exists() {
        return;
    }
    let _ = crate::config::write_atomic(&snap_path(), &(serde_json::json!({ "version": from, "settings": v }).to_string() + "\n"));
}

/// вернулись на версию не старее снимка: ключи, которых нет в настройках, — из снимка
pub(crate) fn restore_settings(now_ver: &str) {
    let Ok(text) = std::fs::read_to_string(snap_path()) else { return };
    let Ok(snap) = serde_json::from_str::<serde_json::Value>(&text) else {
        let _ = std::fs::remove_file(snap_path());
        return;
    };
    if older(now_ver, snap["version"].as_str().unwrap_or("")) {
        return;
    }
    let p = crate::config::settings_path();
    let mut cur = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let mut added = 0;
    if let Some(old) = snap["settings"].as_object() {
        for (k, v) in old {
            if !cur.contains_key(k) {
                cur.insert(k.clone(), v.clone());
                added += 1;
            }
        }
    }
    if added > 0 {
        let _ = crate::config::write_atomic(&p, &(serde_json::to_string_pretty(&serde_json::Value::Object(cur)).unwrap_or_default() + "\n"));
    }
    let _ = std::fs::remove_file(snap_path());
}

/// точки отката установщика (installer/backup.sh), новые первыми: папка и версия
pub fn snapshots() -> Vec<(PathBuf, String)> {
    let root = crate::config::state_dir().join("snapshots");
    let mut v: Vec<PathBuf> = std::fs::read_dir(root).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.join("paths").is_file()).collect()).unwrap_or_default();
    v.sort();
    v.reverse();
    v.into_iter().map(|d| {
        let ver = std::fs::read_to_string(d.join("version")).map(|s| s.trim().to_string()).unwrap_or_default();
        (d, if ver.is_empty() { "?".to_string() } else { ver })
    }).collect()
}

/// вернуть из точки отката то, что сгенерировано (G): бинари и конфиги; своё (U) — настройки, раскладка
/// экранов, user.kdl — человек мог поменять после обновления, их не трогаем. Файла, которого в точке
/// не было (модуль поставлен обновлением), быть не должно. Ссылка возвращается ссылкой (установщик
/// копирует их как есть, `cp -a`); один неудачный файл не останавливает остальные — ошибка в конце
fn snapshot_back(d: &Path) -> std::io::Result<()> {
    let list = std::fs::read_to_string(d.join("paths"))?;
    // разрешаем домашнюю папку и явные XDG-корни (если XDG_* вынесены наружу)
    let roots = [yami_px::paths::home(), yami_px::paths::config_dir(), yami_px::paths::data_dir(), yami_px::paths::state_dir(), yami_px::paths::cache_dir()];
    let mut res = Ok(());
    for line in list.lines() {
        let Some(("G", p)) = line.split_once(' ') else { continue };
        let target = Path::new(p);
        // точка отката трогает только пути внутри домашней папки / XDG-корней, без `..`
        if !target.is_absolute()
            || target.components().any(|c| matches!(c, std::path::Component::ParentDir))
            || !roots.iter().any(|r| target.starts_with(r))
        {
            continue;
        }
        let src = d.join(format!("files{p}"));
        let one = || -> std::io::Result<()> {
            let Ok(m) = std::fs::symlink_metadata(&src) else {
                return if std::fs::symlink_metadata(target).is_ok() { std::fs::remove_file(target) } else { Ok(()) };
            };
            if let Some(dir) = target.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = PathBuf::from(format!("{p}.yami-new"));
            let _ = std::fs::remove_file(&tmp);
            if m.file_type().is_symlink() {
                std::os::unix::fs::symlink(std::fs::read_link(&src)?, &tmp)?;
            } else {
                std::fs::copy(&src, &tmp)?;
            }
            std::fs::rename(&tmp, target)
        };
        if let Err(e) = one() {
            if res.is_ok() {
                res = Err(e);
            }
        }
    }
    res
}

/// откат возможен: есть точка отката или прошлые бинари
pub fn can_rollback() -> bool {
    !snapshots().is_empty() || prev_dir().join("yami-shell").exists()
}

/// версия прошлой сборки (для мгновенного отката), если она есть
pub fn prev_version() -> Option<String> {
    if let Some((_, v)) = snapshots().first() {
        return Some(v.clone());
    }
    if !prev_dir().join("yami-shell").exists() {
        return None;
    }
    let s: Stamp = std::fs::read_to_string(prev_dir().join("install.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    Some(if s.version.is_empty() { "?".into() } else { s.version })
}

pub(crate) fn strip_ansi(s: &str) -> String {
    let mut out = String::new();
    let mut esc = false;
    for c in s.chars() {
        match c {
            '\x1b' => esc = true,
            c if esc && c.is_ascii_alphabetic() => esc = false,
            _ if esc => {}
            '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

/// перезагрузить службы и композитор после отката, чтобы они не держали старые бинари/конфиги
fn reload_after_rollback() {
    let quiet = |bin: &Path, args: &[&str]| {
        if bin.is_file() {
            let _ = Command::new(bin).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    };
    let bins = bin_dir();
    if bins.join("yami-agents").is_file() {
        quiet(&bins.join("yami-agents"), &["--reload"]);
    } else if let Some(rd) = yami_px::paths::runtime_dir() {
        // откат на версию без yami-agents (2.7): завершаем прежний процесс по pid из его lock-файла
        if let Ok(s) = std::fs::read_to_string(rd.join("yami-agents.lock")) {
            if let Ok(pid) = s.trim().parse::<i32>() {
                if pid > 1 {
                    unsafe { libc::kill(pid, libc::SIGTERM) };
                }
            }
        }
    }
    quiet(&bins.join("yami-files"), &["--portal-reload"]);
    quiet(&bins.join("yami-connect"), &["quit"]);
    let _ = Command::new("busctl").args(["--user", "call", "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ReloadConfig"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = Command::new("systemctl").args(["--user", "try-restart", "xdg-desktop-portal.service"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    if crate::comp::running() == crate::comp::Comp::Hyprland {
        crate::hyprcfg::reload();
    }
}

/// вернуть бинари, что стояли до последнего обновления
pub fn rollback() -> Result<String, String> {
    require_enabled()?;
    let Some(_l) = lock() else { return Err(crate::tf!("обновление уже идёт", "an update is already running", "uma atualização já está em andamento")) };
    reset_log_locked();
    if let Some((d, ver)) = snapshots().into_iter().next() {
        // бинари станут старыми: сбрасываем built только когда точка отката реально найдена
        let _ = std::fs::remove_dir_all(crate::config::state_dir().join("built"));
        let from = installed().version;
        if older(&ver, &from) {
            snapshot_settings(&from);
        }
        if let Err(e) = snapshot_back(&d) {
            // вернулось всё, что смогло (бинари в их числе): шелл — на них; точка отката остаётся для повтора
            restart_shell();
            reload_after_rollback();
            return Err(e.to_string());
        }
        if older(&ver, "3.0.0") {
            crate::dirs::back_to_old();
        }
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(prev_dir());
        if !older(&ver, &from) {
            restore_settings(&ver);
        }
        restart_shell();
        reload_after_rollback();
        return Ok(crate::tf!("вернул {}", "rolled back to {}", "revertido para {}", installed().version));
    }
    let p = prev_dir();
    if !p.join("yami-shell").exists() {
        return Err(crate::tf!("откатывать не на что: прежней сборки нет", "nothing to roll back to: no previous build", "não há como reverter: sem compilação anterior"));
    }
    let _ = std::fs::remove_dir_all(crate::config::state_dir().join("built"));
    let from = installed().version;
    let to = prev_version().unwrap_or_default();
    if older(&to, &from) {
        snapshot_settings(&from);
    }
    copy_bins(&p, &bin_dir()).map_err(|e| e.to_string())?;
    if older(&to, "3.0.0") {
        crate::dirs::back_to_old();
    }
    if p.join("install.json").exists() {
        let _ = std::fs::copy(p.join("install.json"), stamp_path());
    }
    let _ = std::fs::remove_dir_all(&p);
    if !older(&to, &from) {
        restore_settings(&to);
    }
    restart_shell();
    reload_after_rollback();
    Ok(crate::tf!("вернул {}", "rolled back to {}", "revertido para {}", installed().version))
}

/// перезапуск шелла, если он работает и игра не в фокусе
/// перезапустить шелл новым бинарём и дождаться именно нового: сокет создаётся заново (другой
/// inode) и отвечает. Не дождались за ~8 с — ensure_shell. При игре не трогаем
pub fn restart_shell() {
    if crate::niri::game_focused() {
        println!("{}", crate::tf!("  игра в фокусе — шелл перезапустится сам при следующем входе (или: yami restart)", "  a game has focus: the shell restarts at the next login (or: yami restart)", "  um jogo está em foco: o shell reinicia no próximo login (ou: yami restart)"));
        return;
    }
    // экран заперт: перезапуск на миг уносит поверхности замка, а Hyprland без allow_session_lock_restore
    // нового замка не берёт и держит экран «lockscreen app died», пока не помогут из tty
    if crate::lock::was_locked() {
        println!("{}", crate::tf!("  экран заперт — шелл перезапустится сам при следующем входе (или: yami restart)", "  the screen is locked: the shell restarts at the next login (or: yami restart)", "  a tela está bloqueada: o shell reinicia no próximo login (ou: yami restart)"));
        return;
    }
    use std::os::unix::fs::MetadataExt;
    let ino = || std::fs::metadata(crate::ipc::path()).map(|m| m.ino()).ok();
    let before = ino();
    if !crate::ipc::send("restart") {
        ensure_shell();
        return;
    }
    for _ in 0..80 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if ino() != before && crate::ipc::send("ping") {
            return;
        }
    }
    ensure_shell();
}

/// записать, что установлено (из дерева dir): установщик и tools/deploy.sh
pub fn stamp(dir: &Path, components: &str) -> Result<(), String> {
    let version = std::fs::read_to_string(dir.join("VERSION")).map(|v| v.trim().to_string()).unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_string());
    let commit = git(dir, &["rev-parse", "HEAD"]).unwrap_or_default();
    let dirty = !git(dir, &["status", "--porcelain", "--untracked-files=no"]).unwrap_or_default().is_empty();
    let mut repo = git(dir, &["remote", "get-url", "origin"]).unwrap_or_default();
    // свой клон обновлений: адрес тот же, что у исходной установки
    if repo.is_empty() || repo.starts_with('/') {
        repo = installed().repo;
    }
    let old = installed();
    let components = if components.is_empty() { old.components } else { components.to_string() };
    save_json(&stamp_path(), &Stamp { version, commit, dirty, repo, components, date: now() });
    Ok(())
}
