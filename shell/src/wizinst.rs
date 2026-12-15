// Модули из первой настройки: шелл запускает install.sh --apply со списком и читает его вывод
// ([k/n] шаги, строки «! …» — почему не вышло). Пароль уходит только sudo и только через askpass:
// на время установки есть личная папка 0700 с сокетом и ссылкой `yami-askpass` на наш бинарь, её
// имя называется в SUDO_ASKPASS. Только запуск под этим именем отдаёт пароль: установщик зовёт
// `yami-shell` десятки раз (recolor, stamp), и никакой из этих вызовов askpass'ом стать не может.
// Своей копии исходников нет — клонируется заново.

use crate::app::Msg;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug)]
pub enum Ev {
    /// [k/n] шаг
    Step(u32, u32, String),
    Line(String),
    Done(Result<(), String>),
    WrongPassword,
    /// sudo спросит пароль: на странице нужно поле
    NeedsPassword(bool),
}

/// имя ссылки на наш бинарь: под ним sudo запускает нас как askpass
const ASKPASS_NAME: &str = "yami-askpass";
const REPO: &str = "https://github.com/Trendorin/yami.git";

/// sudo запустил нас, чтобы узнать пароль: true — это он и был, больше ничего делать не надо
pub fn askpass() -> bool {
    let Some(arg0) = std::env::args_os().next() else { return false };
    let me = Path::new(&arg0);
    if me.file_name().is_none_or(|n| n != ASKPASS_NAME) {
        return false;
    }
    if let Ok(s) = UnixStream::connect(me.with_file_name("askpass")) {
        let mut line = String::new();
        let _ = BufReader::new(s).read_line(&mut line);
        print!("{line}");
        yami_px::ui::wipe(&mut line);
    }
    true
}

/// пароль на время установки: папка 0700 с сокетом и ссылкой; всё уходит вместе с этим значением
struct Askpass {
    dir: PathBuf,
    pass: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

/// обёртка над паролем: затирается на любом выходе из функции (включая ошибки)
struct Secret(String);
impl Drop for Secret {
    fn drop(&mut self) {
        yami_px::ui::wipe(&mut self.0);
    }
}

/// собеседник по сокету — наш бинарь того же пользователя, запущенный под sudo
fn same_user(s: &UnixStream) -> bool {
    let mut cred = libc::ucred { pid: 0, uid: u32::MAX, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: getsockopt пишет не больше len байт в cred
    let r = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, &mut cred as *mut _ as *mut libc::c_void, &mut len) };
    if r != 0 || cred.uid != unsafe { libc::getuid() } || cred.pid <= 0 {
        return false;
    }
    // в unit-тесте тестовый процесс сам подключается к своему сокету
    #[cfg(test)]
    if cred.pid == std::process::id() as i32 {
        return true;
    }
    let me = std::fs::canonicalize(yami_px::paths::self_exe()).ok();
    let peer = std::fs::canonicalize(format!("/proc/{}/exe", cred.pid)).ok();
    if me.is_none() || me != peer {
        return false;
    }
    // проверяем, что в цепочке родителей есть sudo (глубина до 8 звеньев)
    let mut pid = cred.pid;
    for _ in 0..8 {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { break };
        let Some(after) = stat.rsplit_once(')') else { break };
        let mut fields = after.1.split_whitespace();
        let _state = fields.next();
        let Ok(ppid) = fields.next().unwrap_or("").parse::<i32>() else { break };
        if ppid <= 1 {
            break;
        }
        if let Ok(comm) = std::fs::read_to_string(format!("/proc/{ppid}/comm")) {
            if comm.trim() == "sudo" {
                return true;
            }
        }
        pid = ppid;
    }
    false
}

impl Askpass {
    fn start(password: &str) -> Option<Askpass> {
        use std::os::unix::fs::PermissionsExt;
        let dir = yami_px::paths::private_tmp("yami-askpass").ok()?;
        let mut a = Askpass { dir, pass: Arc::new(Mutex::new(password.to_string())), stop: Arc::new(AtomicBool::new(false)), join: None };
        std::os::unix::fs::symlink(yami_px::paths::self_exe(), a.program()).ok()?;
        let sock = a.dir.join("askpass");
        let l = UnixListener::bind(&sock).ok()?;
        let _ = std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600));
        let (pass, stop) = (a.pass.clone(), a.stop.clone());
        let jh = std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                if !same_user(&s) {
                    continue;
                }
                let mut buf = pass.lock().map(|p| format!("{p}\n")).unwrap_or_default();
                let _ = (&s).write_all(buf.as_bytes());
                yami_px::ui::wipe(&mut buf);
            }
        });
        a.join = Some(jh);
        Some(a)
    }

    /// что назвать в SUDO_ASKPASS
    fn program(&self) -> PathBuf {
        self.dir.join(ASKPASS_NAME)
    }
}

impl Drop for Askpass {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // нить ждёт в accept: подключение её будит, и она видит stop
        let _ = UnixStream::connect(self.dir.join("askpass"));
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        if let Ok(mut p) = self.pass.lock() {
            yami_px::ui::wipe(&mut p);
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// откуда ставить: папка первой установки (её записал установщик), иначе своя копия
pub fn source_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("YAMI_SRC") {
        return PathBuf::from(d);
    }
    let state = yami_px::paths::state_dir().join("source");
    std::fs::read_to_string(state).ok().map(|s| PathBuf::from(s.trim())).filter(|p| p.join("install.sh").exists()).unwrap_or_else(|| yami_px::paths::data_dir().join("yami/src"))
}

/// ставить есть чем: исходники на месте или git, чтобы их взять
pub fn can_install() -> bool {
    crate::update::enabled() && (source_dir().join("install.sh").exists() || crate::proc::have("git"))
}

/// есть ли sudo: через doas окну пароль не передать, пакеты тогда — одной командой потом
pub fn has_sudo() -> bool {
    crate::proc::have("sudo")
}

/// sudo спросит пароль? false — NOPASSWD или уже root
pub fn needs_password() -> bool {
    has_sudo() && !Command::new("sudo").args(["-n", "true"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// [3/8] шаг, где бы он ни стоял в строке (перед ним бывает значок)
fn step_of(s: &str) -> Option<(u32, u32, String)> {
    let (nums, text) = crate::upinstall::step_of(&s[s.find('[')?..]);
    let (k, n) = nums?;
    Some((k, n, text.to_string()))
}

/// поставить ровно этот набор модулей (снятые уходят); ход — в Msg::Install
pub fn start(modules: Vec<String>, lang: String, password: String, tx: calloop::channel::Sender<Msg>) {
    let send = move |e: Ev| {
        let _ = tx.send(Msg::Install(e));
    };
    let mut password = Secret(password);
    std::thread::spawn(move || {
        let src = source_dir();
        let script = src.join("install.sh");
        // первая установка шла из папки, которой уже нет (/tmp после перезагрузки): своя копия заново
        if !script.exists() {
            send(Ev::Line("git clone yami".into()));
            let st = crate::update::installed();
            let set = crate::config::Settings::load();
            let repo = [set.update_repo.as_str(), st.repo.as_str(), REPO].into_iter().find(|u| !u.is_empty() && !u.starts_with('-')).unwrap_or(REPO);
            let ok = Command::new("git")
                .env("GIT_TERMINAL_PROMPT", "0")
                .args(["-c", "core.hooksPath=/dev/null", "clone", "-q", "--filter=blob:none", "--", repo])
                .arg(&src)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                return send(Ev::Done(Err(crate::tf!("нет исходников yami и не удалось их скачать: проверь интернет", "the yami sources are gone and could not be downloaded: check the internet", "os fontes do yami sumiram e não foi possível baixá-los: verifique a internet"))));
            }
            // свежий клон стоит на main: проверяем подпись тега/коммита ДО checkout (verify-tag + sig_ok)
            let tag_ver = if st.version.is_empty() { env!("CARGO_PKG_VERSION").to_string() } else { st.version.clone() };
            let tag_ref = format!("refs/tags/v{tag_ver}");
            let has_tag = crate::update::git(&src, &["rev-parse", "-q", "--verify", &format!("{tag_ref}^{{commit}}")]).is_ok();
            let hex = !st.commit.is_empty() && st.commit.chars().all(|c| c.is_ascii_hexdigit());
            let mut picked = false;
            if has_tag {
                let sig = crate::update::verify(&src, &st, false, &set.update_verify, "verify-tag", &tag_ref);
                let info = crate::update::Info { sig: sig.clone(), ..Default::default() };
                if !info.sig_ok(&set.update_verify) {
                    let _ = std::fs::remove_dir_all(&src);
                    return send(Ev::Done(Err(crate::update::sig_text(&sig))));
                }
                if crate::update::checkout(&src, &tag_ref).is_ok() {
                    picked = true;
                }
            } else if hex && crate::update::has_commit(&src, &st.commit) {
                let sig = crate::update::verify(&src, &st, true, &set.update_verify, "verify-commit", &st.commit);
                let info = crate::update::Info { sig: sig.clone(), ..Default::default() };
                if set.update_verify == "require" && !info.sig_ok(&set.update_verify) {
                    let _ = std::fs::remove_dir_all(&src);
                    return send(Ev::Done(Err(crate::update::sig_text(&sig))));
                }
                if crate::update::checkout(&src, &st.commit).is_ok() {
                    picked = true;
                }
            }
            if !picked {
                let _ = std::fs::remove_dir_all(&src);
                return send(Ev::Done(Err(crate::tf!("не удалось проверить исходники версии yami", "could not verify the yami source version", "não foi possível verificar os fontes da versão do yami"))));
            }
        }
        let mut c = Command::new("bash");
        c.arg(&script).args(["--apply", &modules.join(" ")]);
        if !lang.is_empty() {
            c.args(["--lang", &lang]);
        }
        c.current_dir(&src).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // живёт до конца установки: нужен и шагам после сборки (экран входа)
        let mut secret = None;
        if password.0.is_empty() {
            if needs_password() || !has_sudo() {
                c.arg("--no-sudo");
            }
        } else {
            let got = Askpass::start(&password.0);
            yami_px::ui::wipe(&mut password.0);
            let Some(a) = got else { return send(Ev::Done(Err("askpass".into()))) };
            let check = Command::new("sudo").args(["-k", "-A", "true"]).env("SUDO_ASKPASS", a.program()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
            if !check.is_ok_and(|s| s.success()) {
                return send(Ev::WrongPassword);
            }
            c.env("SUDO_ASKPASS", a.program());
            secret = Some(a);
        }
        let mut child = match crate::proc::owned(&mut c).spawn() {
            Ok(ch) => ch,
            Err(e) => return send(Ev::Done(Err(e.to_string()))),
        };
        let (Some(out), err) = (child.stdout.take(), child.stderr.take()) else { return };
        let err_lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec![]));
        let err_handle = err.map(|e| {
            let buf = err_lines.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(e).lines().map_while(Result::ok) {
                    let l = crate::upinstall::strip_ansi(&line).replace('\r', "").trim().to_string();
                    if !l.is_empty() {
                        if let Ok(mut v) = buf.lock() {
                            v.push(l);
                            let over = v.len().saturating_sub(3);
                            v.drain(..over);
                        }
                    }
                }
            })
        });
        // строки «! …» установщика: почему не вышло, понятными словами
        let mut why: Vec<String> = vec![];
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let l = crate::upinstall::strip_ansi(&line).replace('\r', "").trim().to_string();
            if l.is_empty() {
                continue;
            }
            if let Some(w) = l.strip_prefix('!') {
                why.push(w.trim().to_string());
            }
            match step_of(&l) {
                Some((k, n, t)) => send(Ev::Step(k, n, t)),
                None => send(Ev::Line(l)),
            }
        }
        let st = child.wait();
        if let Some(h) = err_handle {
            let _ = h.join();
        }
        drop(secret);
        let log = yami_px::paths::pretty(&yami_px::paths::cache_dir().join("yami/install.log"));
        send(Ev::Done(match st {
            Ok(s) if s.success() => Ok(()),
            Ok(_) => {
                if why.is_empty() {
                    if let Ok(mut v) = err_lines.lock() {
                        why.append(&mut *v);
                    }
                }
                // первые строки «!» — конкретная причина от explain(), а последние — общие итоги run_steps/summary
                let text: Vec<String> = why.into_iter().take(2).collect();
                Err(if text.is_empty() { format!("{}: {log}", crate::tf!("подробности", "details", "detalhes")) } else { format!("{} · {log}", text.join(" · ")) })
            }
            Err(e) => Err(e.to_string()),
        }));
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn steps_and_lines() {
        assert_eq!(super::step_of("[3/8] yami-files"), Some((3, 8, "yami-files".into())));
        assert_eq!(super::step_of("Compiling yami-px"), None);
    }

    /// пароль отдаёт только запуск под именем ссылки, и всё исчезает вместе с установкой
    #[test]
    fn askpass_lives_in_its_folder() {
        let dir;
        // не литерал: CodeQL принимал строку теста за зашитый пароль
        let pass = std::process::id().to_string();
        {
            let a = super::Askpass::start(&pass).unwrap();
            dir = a.dir.clone();
            assert!(a.program().ends_with(super::ASKPASS_NAME));
            assert!(std::os::unix::fs::MetadataExt::mode(&std::fs::metadata(&dir).unwrap()) & 0o077 == 0);
            let s = super::UnixStream::connect(dir.join("askpass")).unwrap();
            let mut line = String::new();
            std::io::BufRead::read_line(&mut std::io::BufReader::new(s), &mut line).unwrap();
            assert_eq!(line, format!("{pass}\n"));
        }
        assert!(!dir.exists());
    }
}
