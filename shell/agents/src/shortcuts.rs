// Бэкенд xdg-desktop-portal: org.freedesktop.impl.portal.GlobalShortcuts — глобальные клавиши
// приложений (рация в Discord, запись в OBS). Клавишу выбирает само приложение в своих настройках
// (preferred_trigger: «z», «ALT+F13»); сменить её — там же, здесь ничего не правится. Слушаем:
// - niri: его org.freedesktop.a11y.KeyboardMonitor (WatchKeyboard: клавиша доходит до окна как обычно),
//   и только пока что-то привязано;
// - Hyprland: hyprland.rs (его протокол глобальных клавиш и привязка на лету, тоже без перехвата);
// - другие композиторы: интерфейс не берём (screencast::serve), клавиши остаются их порталу.
// Новое приложение разрешает человек кнопкой в уведомлении; разрешённое — ~/.config/yami/shortcuts.json
// ({"приложение": {"id": "ALT+z"}}): новую клавишу уже разрешённого приложения не спрашиваем, кроме
// клавиш печати (`typing`: по ним из всех окон видно набираемое) — за них спрашиваем всякий раз, и их у
// приложения не больше MAX_TYPING на все его сеансы. Забыть приложение — настройки шелла → службы. Под замком нажатия не передаются. `--reload` сеансы не рвёт:
// перед exec они ложатся в $XDG_RUNTIME_DIR/yami-agents.keys.json (keep), новый процесс поднимает их
// снова (restore) — приложению не нужно перезапускаться после обновления.

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

use crate::screencast::PATH;
const IFACE: &str = "org.freedesktop.impl.portal.GlobalShortcuts";
const A11Y: &str = "org.freedesktop.a11y.Manager";
const A11Y_PATH: &str = "/org/freedesktop/a11y/Manager";
const KBMON: &str = "org.freedesktop.a11y.KeyboardMonitor";
/// Shift, Control, Alt (Mod1), Super (Mod4): Caps и NumLock не в счёт
pub const MODS: u32 = 1 | 4 | 8 | 64;

/// откуда приходят нажатия
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Src {
    Niri,
    Hypr,
}

/// у какого композитора клавиши умеем; None — интерфейс не берём
pub fn source() -> Option<Src> {
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    if set("HYPRLAND_INSTANCE_SIGNATURE") {
        Some(Src::Hypr)
    } else if set("NIRI_SOCKET") {
        Some(Src::Niri)
    } else {
        None
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Bound {
    session: String,
    id: String,
    /// номер привязки, свой у каждой за весь вход (Hyprland знает её как yami-agents:N)
    pub n: u32,
    /// evdev-код клавиши: раскладка (русская) не мешает
    pub code: u32,
    pub mods: u32,
    desc: String,
    trigger: String,
    #[serde(skip)]
    down: bool,
}

#[derive(Default, Serialize, Deserialize)]
pub struct St {
    /// сеанс портала → приложение
    apps: HashMap<String, String>,
    binds: Vec<Bound>,
    /// следующий номер привязки
    next: u32,
    #[serde(skip)]
    watching: bool,
    #[serde(skip)]
    session_ids: HashMap<String, Arc<()>>,
}

pub type Shared = Arc<Mutex<St>>;

static STATE: OnceLock<Shared> = OnceLock::new();
static HYPR: OnceLock<crate::hyprland::Poke> = OnceLock::new();

fn shared() -> Shared {
    STATE.get_or_init(Default::default).clone()
}

pub struct Shortcuts {
    st: Shared,
}

/// объект интерфейса для сервера портала (screencast::serve)
pub fn backend() -> Shortcuts {
    Shortcuts { st: shared() }
}

/// имя бэкенда занято: слушать клавиши своего композитора, поднять сеансы прошлого процесса
pub fn start(conn: &zbus::Connection) {
    let st = shared();
    match source() {
        Some(Src::Niri) => conn.executor().spawn(listen(conn.clone(), st.clone()), "keys").detach(),
        Some(Src::Hypr) => {
            let _ = HYPR.set(crate::hyprland::start(conn.clone(), st.clone()));
        }
        None => return,
    }
    let c = conn.clone();
    conn.executor().spawn(async move { restore(&c, &st).await }, "keys-restore").detach();
}

/// «ALT+z», «CTRL+SHIFT+F1», «z» (имена клавиш — как у xkb) → (код evdev, модификаторы)
pub fn parse(trigger: &str) -> Option<(u32, u32)> {
    let mut mods = 0;
    let mut code = None;
    for p in trigger.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match p.to_ascii_uppercase().as_str() {
            "CTRL" | "CONTROL" => mods |= 4,
            "ALT" => mods |= 8,
            "SHIFT" => mods |= 1,
            "LOGO" | "SUPER" | "META" => mods |= 64,
            "NUM" => {}
            _ => code = Some(key_code(p)?),
        }
    }
    Some((code?, mods))
}

fn key_code(k: &str) -> Option<u32> {
    const ROW: &[(&str, u32)] = &[
        ("q", 16), ("w", 17), ("e", 18), ("r", 19), ("t", 20), ("y", 21), ("u", 22), ("i", 23), ("o", 24), ("p", 25),
        ("a", 30), ("s", 31), ("d", 32), ("f", 33), ("g", 34), ("h", 35), ("j", 36), ("k", 37), ("l", 38),
        ("z", 44), ("x", 45), ("c", 46), ("v", 47), ("b", 48), ("n", 49), ("m", 50),
        ("1", 2), ("2", 3), ("3", 4), ("4", 5), ("5", 6), ("6", 7), ("7", 8), ("8", 9), ("9", 10), ("0", 11),
        ("space", 57), ("tab", 15), ("return", 28), ("enter", 28), ("escape", 1), ("backspace", 14), ("grave", 41), ("minus", 12), ("equal", 13),
        ("bracketleft", 26), ("bracketright", 27), ("backslash", 43), ("semicolon", 39), ("apostrophe", 40), ("less", 86),
        ("comma", 51), ("period", 52), ("slash", 53), ("caps_lock", 58), ("num_lock", 69), ("insert", 110), ("delete", 111),
        ("home", 102), ("end", 107), ("prior", 104), ("page_up", 104), ("next", 109), ("page_down", 109),
        ("up", 103), ("down", 108), ("left", 105), ("right", 106), ("pause", 119), ("print", 99), ("sys_req", 99), ("scroll_lock", 70), ("menu", 127),
        ("control_l", 29), ("control_r", 97), ("shift_l", 42), ("shift_r", 54), ("alt_l", 56), ("alt_r", 100), ("super_l", 125), ("super_r", 126),
        ("kp_0", 82), ("kp_1", 79), ("kp_2", 80), ("kp_3", 81), ("kp_4", 75), ("kp_5", 76), ("kp_6", 77), ("kp_7", 71), ("kp_8", 72), ("kp_9", 73),
        ("kp_decimal", 83), ("kp_add", 78), ("kp_subtract", 74), ("kp_multiply", 55), ("kp_divide", 98), ("kp_enter", 96),
        ("f11", 87), ("f12", 88),
    ];
    let l = k.to_ascii_lowercase();
    if let Some(n) = l.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return match n {
            1..=10 => Some(58 + n),
            13..=24 => Some(170 + n),
            _ => ROW.iter().find(|r| r.0 == l).map(|r| r.1),
        };
    }
    ROW.iter().find(|r| r.0 == l).map(|r| r.1)
}

/// клавиш печати у одного приложения, на все его сеансы: рация — одна-две, не клавиатура целиком
const MAX_TYPING: usize = 3;

/// клавиша печати: буква, цифра, знак, пробел, Enter, Tab, Backspace, цифровой блок — без модификаторов
/// или с одним Shift. Такую приложение получает из всех окон, то есть видит, что набирают
fn typing(code: u32, mods: u32) -> bool {
    mods & !1 == 0 && matches!(code, 2..=28 | 30..=41 | 43..=53 | 55 | 57 | 71..=83 | 86 | 96 | 98)
}

/// текст приложения в уведомлении: одной строкой, без разметки, коротко (не спрятать клавишу за переносами)
fn plain(s: &str, max: usize) -> String {
    let t: String = s.chars().map(|c| if c.is_control() || matches!(c, '<' | '>' | '&') { ' ' } else { c }).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > max { t.chars().take(max - 1).collect::<String>() + "…" } else { t }
}

/// «ALT+z» → «Alt+Z»: как клавишу пишут люди
pub fn pretty(trigger: &str) -> String {
    trigger.split('+').map(str::trim).filter(|p| !p.is_empty()).map(|p| match p.to_ascii_uppercase().as_str() {
        "CTRL" | "CONTROL" => "Ctrl".to_string(),
        "ALT" => "Alt".to_string(),
        "SHIFT" => "Shift".to_string(),
        "LOGO" | "SUPER" | "META" => "Super".to_string(),
        _ if p.chars().count() == 1 => p.to_uppercase(),
        _ => p.to_string(),
    }).collect::<Vec<_>>().join("+")
}

fn file() -> PathBuf {
    yami_px::paths::config_dir().join("yami/shortcuts.json")
}

type Allowed = BTreeMap<String, BTreeMap<String, String>>;

fn allowed() -> Allowed {
    std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn ov(v: Value) -> Option<OwnedValue> {
    OwnedValue::try_from(v).ok()
}

/// кто просит: app_id портала, у программ без него — полный путь к исполняемому файлу отправителя
/// (чтобы копия в /tmp/discord не получала права настоящего /usr/bin/discord)
async fn app_name(conn: &zbus::Connection, app_id: &str, session: &str) -> String {
    if !app_id.is_empty() {
        return app_id.to_string();
    }
    let sender = session.split('/').rev().nth(1).map(|s| format!(":{}", s.replace('_', "."))).unwrap_or_default();
    let pid = async {
        let p = zbus::fdo::DBusProxy::new(conn).await.ok()?;
        p.get_connection_unix_process_id(zbus::names::BusName::try_from(sender.as_str()).ok()?).await.ok()
    }
    .await;
    pid.and_then(|p| std::fs::read_link(format!("/proc/{p}/exe")).ok())
        .map(|e| {
            let s = e.to_string_lossy();
            s.strip_suffix(" (deleted)").unwrap_or(&s).to_string()
        })
        .filter(|s| !s.is_empty())
        // неопознанный процесс не делит права с другими неопознанными через общий ключ "?"
        .unwrap_or_else(|| format!("unknown:{session}"))
}

// ── источники нажатий ────────────────────────────────────────────────────────

/// привязки поменялись: niri — слушать клавиатуру, только пока есть что; Hyprland — его привязки
async fn changed(conn: &zbus::Connection, st: &Shared) {
    match source() {
        Some(Src::Niri) => sync_watch(conn, st).await,
        Some(Src::Hypr) => {
            if let Some(p) = HYPR.get() {
                p.poke();
            }
        }
        None => {}
    }
}

async fn sync_watch(conn: &zbus::Connection, st: &Shared) {
    loop {
        let want = {
            let s = st.lock().unwrap_or_else(|e| e.into_inner());
            let want = !s.binds.is_empty();
            if want == s.watching {
                return;
            }
            want
        };
        let m = if want { "WatchKeyboard" } else { "UnwatchKeyboard" };
        match conn.call_method(Some(A11Y), A11Y_PATH, Some(KBMON), m, &()).await {
            Ok(_) => {
                let mut s = st.lock().unwrap_or_else(|e| e.into_inner());
                s.watching = want;
                // если за время вызова список привязок успел измениться — догоняем
                if (!s.binds.is_empty()) == s.watching {
                    return;
                }
            }
            Err(e) => {
                eprintln!("yami-agents: {m}: {e}");
                return;
            }
        }
    }
}

/// клавиша нажата (pressed) или отпущена: каким сеансам что послать. hit — какие привязки она задевает.
/// Отпускание доходит до каждой нажатой; нажатие под замком — ни до какой (locked вычисляется вне замка st)
fn edges(st: &Shared, pressed: bool, locked: bool, hit: impl Fn(&Bound) -> bool) -> Vec<(String, String, &'static str)> {
    let mut out = vec![];
    let mut s = st.lock().unwrap_or_else(|e| e.into_inner());
    for b in s.binds.iter_mut().filter(|b| hit(b)) {
        if !pressed && b.down {
            b.down = false;
            out.push((b.session.clone(), b.id.clone(), "Deactivated"));
        } else if pressed && !b.down && !locked {
            b.down = true;
            out.push((b.session.clone(), b.id.clone(), "Activated"));
        }
    }
    out
}

async fn emit(conn: &zbus::Connection, fire: Vec<(String, String, &'static str)>) {
    if fire.is_empty() {
        return;
    }
    let Some(dst) = crate::screencast::portal_owner(conn).await else { return };
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    for (sess, id, sig) in fire {
        let Ok(p) = ObjectPath::try_from(sess.as_str()) else { continue };
        let _ = conn.emit_signal(Some(&dst), PATH, IFACE, sig, &(p, id.as_str(), ms, HashMap::<&str, Value>::new())).await;
    }
}

/// niri: KeyEvent его монитора клавиатуры → Activated / Deactivated сеансам с этой клавишей
async fn listen(conn: zbus::Connection, st: Shared) {
    let Ok(rule) = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(A11Y)
        .and_then(|b| b.interface(KBMON))
        .and_then(|b| b.member("KeyEvent"))
        .map(|b| b.build())
    else {
        return;
    };
    let Ok(mut stream) = zbus::MessageStream::for_match_rule(rule, &conn, Some(64)).await else { return };
    while let Some(Ok(m)) = stream.next().await {
        let Ok((released, state, _sym, _ch, code)) = m.body().deserialize::<(bool, u32, u32, u32, u16)>() else { continue };
        let code = u32::from(code).saturating_sub(8);
        let pressed = !released;
        let hit = |b: &Bound| b.code == code && (released || state & MODS == b.mods);
        let locked = if pressed && st.lock().unwrap_or_else(|e| e.into_inner()).binds.iter().any(|b| !b.down && hit(b)) {
            blocking::unblock(crate::automount::session_locked).await
        } else {
            false
        };
        let fire = edges(&st, pressed, locked, hit);
        emit(&conn, fire).await;
    }
}

/// Hyprland: ярлык привязки n нажат или отпущен (нить hyprland.rs — не блокируем Wayland)
pub fn hyprland_hit(conn: &zbus::Connection, st: &Shared, n: u32, pressed: bool) {
    let bus = conn.clone();
    let st = st.clone();
    conn.executor()
        .spawn(
            async move {
                let locked = if pressed { blocking::unblock(crate::automount::session_locked).await } else { false };
                let fire = edges(&st, pressed, locked, |b| b.n == n);
                emit(&bus, fire).await;
            },
            "hypr-hit",
        )
        .detach();
}

/// для Hyprland: (номер, код evdev, модификаторы, подпись «приложение: что делает»)
pub fn wanted(st: &Shared) -> Vec<(u32, u32, u32, String)> {
    let s = st.lock().unwrap_or_else(|e| e.into_inner());
    s.binds.iter().map(|b| {
        let app = s.apps.get(&b.session).map(String::as_str).unwrap_or("?");
        (b.n, b.code, b.mods, format!("{app}: {}", if b.desc.is_empty() { &b.id } else { &b.desc }))
    }).collect()
}

// ── переезд при --reload ─────────────────────────────────────────────────────

fn kept() -> Option<PathBuf> {
    Some(yami_px::paths::runtime_dir()?.join("yami-agents.keys.json"))
}

/// перед exec нового бинаря (true): сеансы и привязки — в файл для него; exec не вышел (false) — файл убрать
pub fn keep(on: bool) {
    let Some(p) = kept() else { return };
    if !on {
        let _ = std::fs::remove_file(p);
        return;
    }
    let Some(st) = STATE.get() else { return };
    let s = st.lock().unwrap_or_else(|e| e.into_inner());
    if s.apps.is_empty() {
        return;
    }
    if let Ok(t) = serde_json::to_string(&*s) {
        let _ = yami_px::paths::write_atomic(&p, &t);
    }
}

/// сеанс ещё открыт у самого портала (приложение не закрылось, пока процесс менялся). Портал не
/// запущен — сеанса нет: не будим его ради вопроса
async fn frontend_has(conn: &zbus::Connection, sess: &str) -> bool {
    let p = async {
        zbus::proxy::Builder::<zbus::Proxy>::new(conn)
            .destination("org.freedesktop.portal.Desktop")?
            .path(sess)?
            .interface("org.freedesktop.DBus.Properties")?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
    };
    let Ok(p) = p.await else { return false };
    p.call_with_flags::<_, _, OwnedValue>("Get", zbus::proxy::MethodFlags::NoAutoStart.into(), &("org.freedesktop.portal.Session", "version")).await.is_ok()
}

/// сеансы прошлого процесса (keep): живые у портала и всё ещё разрешённые — снова наши
async fn restore(conn: &zbus::Connection, st: &Shared) {
    let Some(p) = kept() else { return };
    let Ok(t) = std::fs::read_to_string(&p) else { return };
    let _ = std::fs::remove_file(&p);
    let Ok(old) = serde_json::from_str::<St>(&t) else { return };
    let ok = allowed();
    let mut alive = HashMap::new();
    let mut alive_ids = HashMap::new();
    for (sess, app) in old.apps {
        if !frontend_has(conn, &sess).await {
            continue;
        }
        let id = Arc::new(());
        if conn.object_server().at(sess.as_str(), KSession { st: st.clone(), key: sess.clone(), id: id.clone() }).await.unwrap_or(false) {
            alive.insert(sess.clone(), app);
            alive_ids.insert(sess, id);
        }
    }
    {
        let mut s = st.lock().unwrap_or_else(|e| e.into_inner());
        s.next = s.next.max(old.next);
        // разрешение забрали (настройки → службы) — клавишу не возвращаем; приложение спросит снова
        let keep = |b: &Bound| alive.get(&b.session).and_then(|app| ok.get(app)).and_then(|m| m.get(&b.id)) == Some(&b.trigger);
        let back: Vec<Bound> = old.binds.into_iter().filter(keep).collect();
        s.binds.extend(back);
        s.apps.extend(alive);
        s.session_ids.extend(alive_ids);
    }
    changed(conn, st).await;
}

// ── интерфейсы портала ───────────────────────────────────────────────────────

struct KSession {
    st: Shared,
    key: String,
    id: Arc<()>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Session")]
impl KSession {
    async fn close(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, #[zbus(object_server)] server: &zbus::ObjectServer, #[zbus(connection)] conn: &zbus::Connection) {
        if !crate::screencast::from_portal(&hdr, conn).await {
            return;
        }
        {
            let mut s = self.st.lock().unwrap_or_else(|e| e.into_inner());
            if s.session_ids.get(&self.key).is_none_or(|cur| !Arc::ptr_eq(cur, &self.id)) {
                return;
            }
            s.session_ids.remove(&self.key);
            s.binds.retain(|b| b.session != self.key);
            s.apps.remove(&self.key);
        }
        changed(conn, &self.st).await;
        let _ = server.remove::<KSession, _>(self.key.as_str()).await;
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

fn listing(st: &St, session: &str) -> Vec<(String, HashMap<String, OwnedValue>)> {
    st.binds.iter().filter(|b| b.session == session).map(|b| {
        let mut m = HashMap::new();
        for (k, v) in [("description", b.desc.clone()), ("trigger_description", pretty(&b.trigger))] {
            if let Some(v) = ov(Value::from(v)) {
                m.insert(k.to_string(), v);
            }
        }
        (b.id.clone(), m)
    }).collect()
}

fn save_allowed(ok: &Allowed) {
    let _ = yami_px::paths::write_atomic(&file(), &(serde_json::to_string_pretty(ok).unwrap_or_default() + "\n"));
}

type WantShortcut = (String, String, String, Option<(u32, u32)>);

const MAX_SESSIONS: usize = 64;
const MAX_PER_CALL: usize = 32;

#[zbus::interface(name = "org.freedesktop.impl.portal.GlobalShortcuts")]
impl Shortcuts {
    #[allow(clippy::too_many_arguments)]
    async fn create_session(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, _handle: ObjectPath<'_>, session_handle: ObjectPath<'_>, app_id: &str, _options: HashMap<String, OwnedValue>, #[zbus(object_server)] server: &zbus::ObjectServer, #[zbus(connection)] conn: &zbus::Connection) -> (u32, HashMap<String, OwnedValue>) {
        if !crate::screencast::from_portal(&hdr, conn).await {
            return (2, HashMap::new());
        }
        let key = session_handle.to_string();
        let id = Arc::new(());
        // резервируем слот под замком до .await: конкурентные create_session не обойдут MAX_SESSIONS
        {
            let mut s = self.st.lock().unwrap_or_else(|e| e.into_inner());
            if s.session_ids.contains_key(&key) || s.session_ids.len() >= MAX_SESSIONS {
                return (2, HashMap::new());
            }
            s.session_ids.insert(key.clone(), id.clone());
        }
        let app = app_name(conn, app_id, &key).await;
        {
            let mut s = self.st.lock().unwrap_or_else(|e| e.into_inner());
            if s.session_ids.get(&key).is_none_or(|cur| !Arc::ptr_eq(cur, &id)) {
                return (2, HashMap::new());
            }
            s.apps.insert(key.clone(), app);
        }
        if !matches!(server.at(key.as_str(), KSession { st: self.st.clone(), key: key.clone(), id: id.clone() }).await, Ok(true)) {
            let mut s = self.st.lock().unwrap_or_else(|e| e.into_inner());
            if s.session_ids.get(&key).is_some_and(|cur| Arc::ptr_eq(cur, &id)) {
                s.session_ids.remove(&key);
                s.apps.remove(&key);
            }
            return (2, HashMap::new());
        }
        let mut r = HashMap::new();
        if let Some(v) = ov(Value::from(key)) {
            r.insert("session_handle".to_string(), v);
        }
        (0, r)
    }

    #[allow(clippy::too_many_arguments)]
    async fn bind_shortcuts(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, _handle: ObjectPath<'_>, session_handle: ObjectPath<'_>, shortcuts: Vec<(String, HashMap<String, OwnedValue>)>, _parent_window: &str, _options: HashMap<String, OwnedValue>, #[zbus(connection)] conn: &zbus::Connection) -> (u32, HashMap<String, OwnedValue>) {
        if !crate::screencast::from_portal(&hdr, conn).await {
            return (2, HashMap::new());
        }
        if shortcuts.len() > MAX_PER_CALL {
            return (2, HashMap::new());
        }
        let key = session_handle.to_string();
        let Some(app) = self.st.lock().unwrap_or_else(|e| e.into_inner()).apps.get(&key).cloned() else { return (2, HashMap::new()) };
        let text = |m: &HashMap<String, OwnedValue>, k: &str| m.get(k).and_then(|v| String::try_from(v.try_clone().ok()?).ok()).unwrap_or_default();
        // (id, описание до 200 символов, клавиша как просили, разобранная)
        let want: Vec<WantShortcut> = shortcuts.iter().map(|(id, m)| {
            let tr: String = text(m, "preferred_trigger").chars().take(128).collect();
            let desc: String = text(m, "description").chars().take(200).collect();
            (id.clone(), desc, tr.clone(), parse(&tr))
        }).collect();
        let is_typing = |p: &Option<(u32, u32)>| p.is_some_and(|(c, m)| typing(c, m));
        let want_typing = want.iter().filter(|w| is_typing(&w.3)).count();
        // клавиши печати: эти и уже привязанные в других сеансах того же приложения
        let others = {
            let s = self.st.lock().unwrap_or_else(|e| e.into_inner());
            s.binds.iter().filter(|b| b.session != key && s.apps.get(&b.session) == Some(&app) && typing(b.code, b.mods)).count()
        };
        if others + want_typing > MAX_TYPING {
            eprintln!("yami-agents: shortcuts: {app} asked for more than {MAX_TYPING} typing keys for every window: refused");
            return (2, HashMap::new());
        }
        let unknown_app = app.starts_with("unknown:");
        let known = if unknown_app { BTreeMap::new() } else { allowed().get(&app).cloned().unwrap_or_default() };
        let new: Vec<&WantShortcut> = want.iter().filter(|w| w.3.is_some() && known.get(&w.0) != Some(&w.2)).collect();
        // приложение уже разрешали: смена клавиши в его настройках не спрашивает снова — кроме клавиши печати и неопознанных
        if !new.is_empty() && (unknown_app || known.is_empty() || new.iter().any(|w| is_typing(&w.3))) {
            let body = new.iter().map(|w| format!("{} — {}", plain(if w.1.is_empty() { &w.0 } else { &w.1 }, 60), pretty(&w.2))).collect::<Vec<_>>().join("\n");
            let app_t = plain(if unknown_app { "?" } else { &app }, 40);
            let summary = crate::tf!("{}: клавиша для всех окон", "{}: a key for every window", "{}: uma tecla para todas as janelas", app_t);
            let allow = crate::tf!("разрешить", "allow", "permitir");
            let yes = blocking::unblock(move || crate::notify::send_ex(&summary, &body, "input-keyboard", Some(&allow), 120, 0)).await;
            if !yes {
                return (1, HashMap::new());
            }
        }
        // после ожидания ответа перепроверяем сеанс и потолок клавиш печати под замком (защита от TOCTOU)
        let out = {
            let mut s = self.st.lock().unwrap_or_else(|e| e.into_inner());
            if !s.apps.contains_key(&key) {
                return (1, HashMap::new());
            }
            let others_now = s.binds.iter().filter(|b| b.session != key && s.apps.get(&b.session) == Some(&app) && typing(b.code, b.mods)).count();
            if others_now + want_typing > MAX_TYPING {
                return (2, HashMap::new());
            }
            s.binds.retain(|b| b.session != key);
            for (id, desc, tr, p) in &want {
                if let Some((code, mods)) = p {
                    s.next += 1;
                    let n = s.next;
                    s.binds.push(Bound { session: key.clone(), id: id.clone(), n, code: *code, mods: *mods, desc: desc.clone(), trigger: tr.clone(), down: false });
                }
            }
            // клавишу, которую не разобрали, приложение увидит без trigger_description
            let mut out = listing(&s, &key);
            for (id, desc, _, p) in &want {
                if p.is_none() {
                    let mut m = HashMap::new();
                    if let Some(v) = ov(Value::from(desc.as_str())) {
                        m.insert("description".to_string(), v);
                    }
                    out.push((id.clone(), m));
                }
            }
            out
        };
        if !new.is_empty() && !unknown_app {
            static FILE_LOCK: Mutex<()> = Mutex::new(());
            let _g = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            // перечитываем файл перед сохранением, чтобы не затереть правки из настроек за время ожидания
            let mut ok = allowed();
            let e = ok.entry(app.clone()).or_default();
            for w in &new {
                e.insert(w.0.clone(), w.2.clone());
            }
            save_allowed(&ok);
        }
        changed(conn, &self.st).await;
        let mut r = HashMap::new();
        if let Some(v) = ov(Value::from(out)) {
            r.insert("shortcuts".to_string(), v);
        }
        (0, r)
    }

    async fn list_shortcuts(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, #[zbus(connection)] conn: &zbus::Connection, _handle: ObjectPath<'_>, session_handle: ObjectPath<'_>) -> (u32, HashMap<String, OwnedValue>) {
        if !crate::screencast::from_portal(&hdr, conn).await {
            return (2, HashMap::new());
        }
        let out = listing(&self.st.lock().unwrap_or_else(|e| e.into_inner()), session_handle.as_str());
        let mut r = HashMap::new();
        if let Some(v) = ov(Value::from(out)) {
            r.insert("shortcuts".to_string(), v);
        }
        (0, r)
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn triggers() {
        assert_eq!(super::parse("z"), Some((44, 0)));
        assert_eq!(super::parse("ALT+z"), Some((44, 8)));
        assert_eq!(super::parse("CTRL+SHIFT+F1"), Some((59, 5)));
        assert_eq!(super::parse("LOGO+F13"), Some((183, 64)));
        assert_eq!(super::parse("KP_Add"), Some((78, 0)));
        assert_eq!(super::parse("ALT+"), None);
        assert_eq!(super::parse("ALT+nosuchkey"), None);
    }

    #[test]
    fn typing_keys() {
        // z, Shift+z, пробел, цифровой блок — печать; Alt+z, F13, Ctrl+Shift+z — нет
        assert!(super::typing(44, 0) && super::typing(44, 1) && super::typing(57, 0) && super::typing(79, 0));
        assert!(!super::typing(44, 8) && !super::typing(183, 0) && !super::typing(44, 5) && !super::typing(29, 0));
        assert_eq!(super::plain("Push\n\n\nto <b>talk</b>", 60), "Push to b talk /b");
        assert_eq!(super::plain(&"x".repeat(80), 10).chars().count(), 10);
    }

    #[test]
    fn pretty() {
        assert_eq!(super::pretty("z"), "Z");
        assert_eq!(super::pretty("CTRL+SHIFT+F1"), "Ctrl+Shift+F1");
        assert_eq!(super::pretty("LOGO+space"), "Super+space");
    }

    #[test]
    fn press_release_and_lock() {
        let st: super::Shared = Default::default();
        st.lock().unwrap().binds.push(super::Bound { session: "/s/1".into(), id: "ptt".into(), n: 1, code: 44, mods: 8, desc: String::new(), trigger: "ALT+z".into(), down: false });
        // отпускание без нажатия — ничего
        assert!(super::edges(&st, false, false, |b| b.code == 44).is_empty());
        // под замком нажатие не уходит
        assert!(super::edges(&st, true, true, |b| b.n == 1).is_empty());
        let on = super::edges(&st, true, false, |b| b.n == 1);
        assert_eq!(on.len(), 1);
        assert_eq!(on[0].2, "Activated");
        // повтор нажатия (автоповтор) — не второй раз
        assert!(super::edges(&st, true, false, |b| b.n == 1).is_empty());
        let off = super::edges(&st, false, true, |b| b.n == 1);
        assert_eq!(off[0].2, "Deactivated");
    }
}
