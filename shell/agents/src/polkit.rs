// Агент polkit: своё окно пароля вместо чужого Qt/GTK-диалога; то же окно спрашивает пароль
// зашифрованного диска.
// Агент живёт на системной шине (org.freedesktop.PolicyKit1.AuthenticationAgent) для нашего
// сеанса; пароль проверяет polkit-agent-helper-1 (сокет /run/polkit/agent-helper.socket,
// а на старых polkit — setuid-помощник). Нить на каждый запрос — только пока он идёт.

use crate::app::{Act, App, Msg, Ui};
use calloop::channel::Sender;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use std::collections::HashMap;
use yami_px::font::PX;
use yami_px::gfx::{BoxStyle, R};
use yami_px::ui::{Field, Tone};
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value};

pub const SIZE: (i32, i32) = (446, 248);
const PATH: &str = "/org/yami/PolkitAgent";
pub const SOCKET: &str = "/run/polkit/agent-helper.socket";
pub const HELPERS: &[&str] = &["/usr/lib/polkit-1/polkit-agent-helper-1", "/usr/libexec/polkit-agent-helper-1", "/usr/lib/policykit-1/polkit-agent-helper-1", "/usr/libexec/polkit-1/polkit-agent-helper-1"];

/// помощник polkit: сначала setuid-обёртка NixOS (/run/wrappers/bin — копия из PATH без setuid
/// пароль не проверит), потом пути дистрибутивов, потом PATH (только принадлежащий root с setuid)
pub fn helper() -> Option<std::path::PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let wrap = std::path::Path::new("/run/wrappers/bin/polkit-agent-helper-1");
    if wrap.exists() {
        return Some(wrap.to_path_buf());
    }
    HELPERS.iter().map(std::path::PathBuf::from).find(|p| p.exists()).or_else(|| {
        yami_px::paths::find_exe("polkit-agent-helper-1").filter(|p| std::fs::metadata(p).is_ok_and(|m| m.uid() == 0 && (m.mode() & 0o4000 != 0)))
    })
}
const TRIES: u32 = 3;

type AbortFn = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

struct Pending {
    cookie: String,
    tx: mpsc::Sender<Option<String>>,
    cancelled: Arc<AtomicBool>,
    abort: AbortFn,
}

/// ответы окна нитям запросов: cookie → канал пароля + флаг и обработчик прерывания помощника
static REPLY: Mutex<Vec<Pending>> = Mutex::new(Vec::new());

pub enum Ev {
    Begin { cookie: String, message: String, action: String, user: String },
    Prompt { cookie: String, prompt: String, echo: bool },
    Info { cookie: String, text: String },
    Fail { cookie: String },
    End { cookie: String },
}

pub struct Req {
    pub cookie: String,
    pub message: String,
    pub action: String,
    pub user: String,
    pub prompt: String,
    pub echo: bool,
    pub info: String,
    pub fails: u32,
    /// пароль ушёл помощнику, ждём ответа
    pub busy: bool,
    pub field: Field,
    pub shake: Option<Instant>,
    /// не polkit, а зашифрованный диск: устройство
    pub unlock: Option<String>,
    /// пока запрос жив, процесс не перезапускается
    pub _guard: crate::reload::Busy,
}

impl Drop for Req {
    fn drop(&mut self) {
        self.field.wipe();
    }
}

/// для `shot`
pub fn mock() -> Vec<Req> {
    vec![Req { cookie: "1".into(), message: "Authentication is required to install software".into(), action: "org.freedesktop.packagekit.package-install".into(), user: "user".into(), prompt: String::new(), echo: false, info: String::new(), fails: 1, busy: false, field: Field::default(), shake: None, unlock: None, _guard: crate::reload::Busy::take() }]
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
enum PkError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Failed(String),
    Cancelled(String),
}

struct Agent {
    tx: Sender<Msg>,
}

fn user_name(uid: u32) -> Option<String> {
    yami_px::paths::passwd_name(uid)
}

/// за кого входить: сам пользователь, если он в списке, иначе первый (обычно root)
fn pick(ids: &[(String, HashMap<String, OwnedValue>)]) -> Option<String> {
    let me = unsafe { libc::getuid() };
    let uids: Vec<u32> = ids
        .iter()
        .filter(|(k, _)| k == "unix-user")
        .filter_map(|(_, d)| match d.get("uid").map(|v| &**v) {
            Some(Value::U32(u)) => Some(*u),
            Some(Value::I32(u)) => Some(*u as u32),
            _ => None,
        })
        .collect();
    let uid = if uids.contains(&me) { me } else { *uids.first()? };
    user_name(uid)
}

enum Out {
    Ok,
    Bad,
    Cancel,
}

/// один заход PAM через помощника: строки PAM_* туда-сюда до SUCCESS/FAILURE
fn session(user: &str, cookie: &str, tx: &Sender<Msg>, rx: &mpsc::Receiver<Option<String>>, cancelled: &AtomicBool, abort: &AbortFn) -> Out {
    if cancelled.load(Ordering::SeqCst) {
        return Out::Cancel;
    }
    if user.contains(['\n', '\r', '\0']) || cookie.contains(['\n', '\r', '\0']) {
        return Out::Bad;
    }
    let mut child = None;
    let (mut w, r): (Box<dyn Write>, Box<dyn std::io::Read>) = if let Ok(s) = std::os::unix::net::UnixStream::connect(SOCKET) {
        let Ok(s2) = s.try_clone() else { return Out::Bad };
        if let Ok(s_kill) = s.try_clone() {
            *abort.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
                let _ = s_kill.shutdown(std::net::Shutdown::Both);
            }));
        }
        if cancelled.load(Ordering::SeqCst) {
            if let Some(f) = abort.lock().unwrap_or_else(|e| e.into_inner()).take() {
                f();
            }
            return Out::Cancel;
        }
        let mut w: Box<dyn Write> = Box::new(s);
        if writeln!(w, "{user}\n{cookie}").is_err() {
            *abort.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return if cancelled.load(Ordering::SeqCst) { Out::Cancel } else { Out::Bad };
        }
        (w, Box::new(s2))
    } else {
        let Some(h) = helper() else { return Out::Bad };
        let Ok(mut ch) = std::process::Command::new(h).arg(user).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn() else { return Out::Bad };
        let (Some(mut i), Some(o)) = (ch.stdin.take(), ch.stdout.take()) else {
            let _ = ch.kill();
            let _ = ch.wait();
            return Out::Bad;
        };
        if cancelled.load(Ordering::SeqCst) || writeln!(i, "{cookie}").is_err() {
            let _ = ch.kill();
            let _ = ch.wait();
            return if cancelled.load(Ordering::SeqCst) { Out::Cancel } else { Out::Bad };
        }
        // храним stdin за Mutex, чтобы abort мог закрыть пайп даже если setuid-helper не убивается SIGKILL (EPERM)
        struct SharedWrite(Arc<Mutex<Option<std::process::ChildStdin>>>);
        impl Write for SharedWrite {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                match self.0.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    Some(w) => w.write(buf),
                    None => Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "aborted")),
                }
            }
            fn flush(&mut self) -> std::io::Result<()> {
                match self.0.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    Some(w) => w.flush(),
                    None => Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "aborted")),
                }
            }
        }
        let stdin_arc = Arc::new(Mutex::new(Some(i)));
        let stdin_kill = stdin_arc.clone();
        let pid = ch.id() as libc::pid_t;
        *abort.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
            let _ = stdin_kill.lock().unwrap_or_else(|e| e.into_inner()).take();
            // SAFETY: wait() возможен только после удаления обработчика под тем же замком
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }));
        if cancelled.load(Ordering::SeqCst) {
            if let Some(f) = abort.lock().unwrap_or_else(|e| e.into_inner()).take() {
                f();
            }
            let _ = ch.wait();
            return Out::Cancel;
        }
        child = Some(ch);
        (Box::new(SharedWrite(stdin_arc)), Box::new(o))
    };
    let send = |e: Ev| {
        let _ = tx.send(Msg::Auth(e));
    };
    let mut out = Out::Bad;
    for line in BufReader::new(r).lines() {
        if cancelled.load(Ordering::SeqCst) {
            out = Out::Cancel;
            break;
        }
        let Ok(line) = line else { break };
        let line = line.trim_end();
        let (head, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim().to_string();
        match head {
            "PAM_PROMPT_ECHO_OFF" | "PAM_PROMPT_ECHO_ON" => {
                send(Ev::Prompt { cookie: cookie.into(), prompt: rest, echo: head.ends_with("ON") });
                match rx.recv() {
                    Ok(Some(mut p)) => {
                        if cancelled.load(Ordering::SeqCst) {
                            yami_px::ui::wipe(&mut p);
                            out = Out::Cancel;
                            break;
                        }
                        let ok = writeln!(w, "{p}").and_then(|_| w.flush()).is_ok();
                        yami_px::ui::wipe(&mut p);
                        if !ok {
                            out = if cancelled.load(Ordering::SeqCst) { Out::Cancel } else { Out::Bad };
                            break;
                        }
                    }
                    _ => {
                        out = Out::Cancel;
                        break;
                    }
                }
            }
            "PAM_ERROR_MSG" | "PAM_TEXT_INFO" => send(Ev::Info { cookie: cookie.into(), text: rest }),
            "SUCCESS" => {
                out = if cancelled.load(Ordering::SeqCst) { Out::Cancel } else { Out::Ok };
                break;
            }
            "FAILURE" => {
                out = if cancelled.load(Ordering::SeqCst) { Out::Cancel } else { Out::Bad };
                break;
            }
            _ => {}
        }
    }
    *abort.lock().unwrap_or_else(|e| e.into_inner()) = None;
    drop(w);
    if let Some(mut ch) = child {
        // помощник сам выйдет, когда закроем ему вход; ждём его в фоне, чтобы не было зомби
        std::thread::spawn(move || {
            let _ = ch.wait();
        });
    }
    if cancelled.load(Ordering::SeqCst) {
        return Out::Cancel;
    }
    out
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Agent {
    #[allow(clippy::too_many_arguments)]
    async fn begin_authentication(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, #[zbus(connection)] conn: &zbus::Connection, action_id: String, message: String, _icon_name: String, _details: HashMap<String, String>, cookie: String, identities: Vec<(String, HashMap<String, OwnedValue>)>) -> Result<(), PkError> {
        // окно пароля открывает только сам polkitd: чужой процесс на шине не нарисует «фишинг»
        if !from_polkit(&hdr, conn).await {
            return Err(PkError::Failed("not polkitd".into()));
        }
        let Some(user) = pick(&identities) else { return Err(PkError::Failed("no unix-user identity".into())) };
        let (ptx, prx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let abort: AbortFn = Arc::new(Mutex::new(None));
        REPLY.lock().unwrap_or_else(|e| e.into_inner()).push(Pending { cookie: cookie.clone(), tx: ptx, cancelled: cancelled.clone(), abort: abort.clone() });
        let (done_tx, done_rx) = async_channel::bounded::<Result<(), PkError>>(1);
        let tx = self.tx.clone();
        let _ = tx.send(Msg::Auth(Ev::Begin { cookie: cookie.clone(), message, action: action_id, user: user.clone() }));
        std::thread::spawn(move || {
            let mut res = Err(PkError::Failed("authentication failed".into()));
            for _ in 0..TRIES {
                match session(&user, &cookie, &tx, &prx, &cancelled, &abort) {
                    Out::Ok if !cancelled.load(Ordering::SeqCst) => {
                        res = Ok(());
                        break;
                    }
                    Out::Ok | Out::Cancel => {
                        res = Err(PkError::Cancelled("cancelled".into()));
                        break;
                    }
                    Out::Bad => {
                        let _ = tx.send(Msg::Auth(Ev::Fail { cookie: cookie.clone() }));
                    }
                }
            }
            {
                let mut pending = REPLY.lock().unwrap_or_else(|e| e.into_inner());
                if cancelled.load(Ordering::SeqCst) {
                    res = Err(PkError::Cancelled("cancelled".into()));
                }
                pending.retain(|p| p.cookie != cookie);
            }
            // дочистить пароли, которые могли остаться в канале при выходе до чтения
            while let Ok(Some(mut p)) = prx.try_recv() {
                yami_px::ui::wipe(&mut p);
            }
            let _ = tx.send(Msg::Auth(Ev::End { cookie }));
            let _ = done_tx.send_blocking(res);
        });
        done_rx.recv().await.unwrap_or(Err(PkError::Cancelled("agent stopped".into())))
    }

    async fn cancel_authentication(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, #[zbus(connection)] conn: &zbus::Connection, cookie: String) {
        if from_polkit(&hdr, conn).await {
            reply(&cookie, None);
        }
    }
}

/// вызов пришёл от владельца имени org.freedesktop.PolicyKit1
async fn from_polkit(hdr: &zbus::message::Header<'_>, conn: &zbus::Connection) -> bool {
    let Some(sender) = hdr.sender() else { return false };
    let Ok(dbus) = zbus::fdo::DBusProxy::new(conn).await else { return false };
    let Ok(name) = zbus::names::BusName::try_from("org.freedesktop.PolicyKit1") else { return false };
    dbus.get_name_owner(name).await.map(|o| o.as_str() == sender.as_str()).unwrap_or(false)
}

/// пароль (или None — отмена) нити запроса
pub fn reply(cookie: &str, mut pass: Option<String>) {
    let is_cancel = pass.is_none();
    let found = REPLY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|p| p.cookie == cookie)
        .map(|p| {
            if is_cancel {
                p.cancelled.store(true, Ordering::SeqCst);
            }
            if let Err(mpsc::SendError(Some(mut password))) = p.tx.send(pass.take()) {
                yami_px::ui::wipe(&mut password);
            }
            p.abort.clone()
        });
    if let Some(abort) = found.filter(|_| is_cancel) {
        let mut callback = abort.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = callback.take() {
            f();
        }
    }
    if let Some(mut p) = pass {
        yami_px::ui::wipe(&mut p);
    }
}

fn session_id(c: &Connection) -> Option<String> {
    if let Ok(id) = std::env::var("XDG_SESSION_ID") {
        if !id.is_empty() {
            return Some(id);
        }
    }
    // шелл запущен из niri.service, вне области сеанса: берём графический сеанс пользователя
    let p = zbus::blocking::Proxy::new(c, "org.freedesktop.login1", "/org/freedesktop/login1/user/self", "org.freedesktop.login1.User").ok()?;
    p.get_property::<(String, zbus::zvariant::OwnedObjectPath)>("Display").ok().map(|d| d.0).filter(|s| !s.is_empty())
}

/// зарегистрироваться агентом сеанса; если агент уже есть (чужой) — уступаем ему
pub fn spawn(tx: Sender<Msg>) {
    std::thread::Builder::new()
        .name("polkit".into())
        .spawn(move || {
            let Ok(c) = Connection::system() else { return };
            let Some(sid) = session_id(&c) else { return };
            if c.object_server().at(PATH, Agent { tx }).is_err() {
                return;
            }
            let locale = std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into());
            // агент может быть ещё занят: прежний шелл уходит при обновлении, чужой агент — при смене настроек
            for attempt in 0..12 {
                let mut d: HashMap<&str, Value> = HashMap::new();
                d.insert("session-id", Value::from(sid.as_str()));
                let r = c.call_method(Some("org.freedesktop.PolicyKit1"), "/org/freedesktop/PolicyKit1/Authority", Some("org.freedesktop.PolicyKit1.Authority"), "RegisterAuthenticationAgent", &(("unix-session", d), locale.as_str(), PATH));
                match r {
                    // соединение держит объект агента на шине: живёт, пока жив процесс
                    Ok(_) => {
                        std::mem::forget(c);
                        return;
                    }
                    Err(e) if attempt == 11 => eprintln!("{}", crate::tf!("polkit: агент не зарегистрирован: {e}", "polkit: agent not registered: {e}", "polkit: agente não registrado: {e}")),
                    Err(_) => std::thread::sleep(std::time::Duration::from_secs(5)),
                }
            }
        })
        .ok();
}

pub fn draw(ui: &mut Ui, auth: &[Req], w: i32, h: i32) {
    let t = ui.t;
    let Some(r) = auth.first() else { return };
    let mut fr = R::new(0, 0, w - 6, h - 6);
    if let Some(s) = r.shake {
        let e = s.elapsed().as_millis() as i32;
        if e < 420 {
            fr.x += [6, -6, 4, -4, 2, -2, 0][(e / 60) as usize % 7];
            ui.anim = true;
        }
    }
    ui.frame(fr, true);
    let more = if auth.len() > 1 { crate::tf!("ещё {}", "{} more", "mais {}", auth.len() - 1) } else { String::new() };
    ui.header(R::new(fr.x + 1, 1, fr.w - 2, 30), "lock", "нужен пароль", &more);
    let x = fr.x + 16;
    let iw = fr.w - 32;
    // сообщение polkit уже на языке сеанса: не переводим
    ui.cv.text_wrap(ui.f, PX, R::new(x, 42, iw, 40), &r.message, t.text, 2);
    ui.cv.text_in(ui.f, PX, R::new(x, 84, iw, 18), &r.action, t.text_faint);
    ui.cv.icon("user", x, 112, 2, t.red);
    ui.cv.text_in(ui.f, PX, R::new(x + 22, 108, iw - 22, 20), &r.user, t.text);
    let fl = R::new(x, 134, iw, 32);
    ui.cv.pxbox(R::new(fl.x - 4, fl.y - 4, fl.w + 8, fl.h + 8), &BoxStyle::new(t.glass_panel(), t.border));
    let ph = if r.prompt.is_empty() || r.prompt.to_lowercase().starts_with("password") { "пароль" } else { r.prompt.as_str() };
    ui.field(fl, &r.field, ph, !r.busy, !r.echo, Act::AuthField);
    let (status, sc) = if r.busy {
        ("проверяю…".to_string(), t.text_faint)
    } else if !r.info.is_empty() {
        (r.info.clone(), t.ember)
    } else if r.fails > 0 {
        (crate::tf!("неверно ×{}", "wrong ×{}", "incorreta ×{}", r.fails), t.ember)
    } else {
        ("enter — подтвердить".to_string(), t.text_faint)
    };
    ui.text_in(PX, R::new(x, 176, iw, 20), &status, sc);
    let by = fr.h - 40;
    ui.button(R::new(fr.x + fr.w - 16 - 220, by, 104, 28), "отмена", "close", Tone::Plain, false, !(r.unlock.is_some() && r.busy), Act::AuthCancel);
    ui.button(R::new(fr.x + fr.w - 16 - 104, by, 104, 28), "ок", "check", Tone::Primary, false, !r.busy, Act::AuthOk);
}

impl App {
    pub fn on_auth(&mut self, e: Ev) {
        match e {
            Ev::Begin { cookie, message, action, user } => {
                self.auth.push(Req { cookie, message, action, user, prompt: String::new(), echo: false, info: String::new(), fails: 0, busy: true, field: Field::default(), shake: None, unlock: None, _guard: crate::reload::Busy::take() });
            }
            Ev::Prompt { cookie, prompt, echo } => {
                if let Some(r) = self.auth.iter_mut().find(|r| r.cookie == cookie) {
                    (r.prompt, r.echo, r.busy) = (prompt, echo, false);
                }
            }
            Ev::Info { cookie, text } => {
                if let Some(r) = self.auth.iter_mut().find(|r| r.cookie == cookie) {
                    r.info = text;
                }
            }
            Ev::Fail { cookie } => {
                if let Some(r) = self.auth.iter_mut().find(|r| r.cookie == cookie) {
                    r.fails += 1;
                    r.field.wipe();
                    r.info.clear();
                    r.shake = Some(Instant::now());
                }
            }
            Ev::End { cookie } => self.auth.retain(|r| r.cookie != cookie),
        }
        self.sync_panel();
        self.dirty();
    }

    /// окно закрыли (Esc, «отмена»): отказ текущему запросу
    pub fn auth_cancel(&mut self) {
        let Some(r) = self.auth.first() else { return };
        if r.unlock.is_some() {
            // пока udisksctl unlock работает в фоне, не роняем запрос и Busy-защиту
            if r.busy {
                return;
            }
            self.auth.remove(0);
            self.sync_panel();
        } else {
            reply(&r.cookie, None);
        }
    }

    pub fn auth_submit(&mut self) {
        let Some(r) = self.auth.first_mut() else { return };
        if r.busy {
            return;
        }
        r.busy = true;
        r.info.clear();
        let mut p = r.field.text.clone();
        r.field.wipe();
        if let Some(dev) = r.unlock.clone() {
            let (tx, cookie) = (self.tx.clone(), r.cookie.clone());
            std::thread::spawn(move || {
                let res = crate::automount::unlock(&dev, &p);
                yami_px::ui::wipe(&mut p);
                let _ = tx.send(Msg::Unlocked(cookie, res));
            });
        } else {
            reply(&r.cookie, Some(p));
        }
        self.dirty();
    }

    pub fn auth_key(&mut self, e: &KeyEvent) {
        match e.keysym {
            Keysym::Return | Keysym::KP_Enter => self.auth_submit(),
            Keysym::Escape => self.auth_cancel(),
            _ => {
                let mods = self.mods;
                if let Some(r) = self.auth.first_mut() {
                    if !r.busy {
                        crate::screen::edit_field(&mut r.field, e, &mods);
                    }
                }
            }
        }
        self.dirty();
    }
}
