// Бэкенд xdg-desktop-portal: org.freedesktop.impl.portal.ScreenCast. OBS, Discord/Equibop,
// браузеры просят показ экрана — окно выбора рисует этот же процесс (screen.rs), а сам поток делает
// niri через свой Mutter ScreenCast API. PipeWire-удалёнку приложению открывает уже сам
// xdg-desktop-portal по номерам узлов из ответа Start.

use std::collections::HashMap;
use crate::app::Msg;
use calloop::channel::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

static CONN: OnceLock<Connection> = OnceLock::new();

/// имя бэкенда на шине (config/yami-agents.portal) и путь его объектов
pub const NAME: &str = "org.freedesktop.impl.portal.desktop.yamiagents";
pub const PATH: &str = "/org/freedesktop/portal/desktop";

const MUTTER: &str = "org.gnome.Mutter.ScreenCast";

/// портал: 1 — монитор, 2 — окно; курсор: 1 — скрыт, 2 — в кадре, 4 — отдельно (метаданные)
const SOURCES: u32 = 1 | 2;
const CURSORS: u32 = 1 | 2 | 4;

struct Sess {
    id: Arc<()>,
    pick_id: u64,
    types: u32,
    cursor: u32,
    starting: bool,
    /// сеанс у niri (после Start)
    mutter: Option<OwnedObjectPath>,
}

static PICK_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

type Sessions = Arc<Mutex<HashMap<String, Sess>>>;

pub struct ScreenCast {
    sessions: Sessions,
    tx: Arc<Mutex<Sender<Msg>>>,
}

/// владелец имени org.freedesktop.portal.Desktop на сессионной шине
pub(crate) async fn portal_owner(conn: &zbus::Connection) -> Option<zbus::names::OwnedUniqueName> {
    let dbus = zbus::fdo::DBusProxy::new(conn).await.ok()?;
    let name = zbus::names::BusName::try_from("org.freedesktop.portal.Desktop").ok()?;
    dbus.get_name_owner(name).await.ok()
}

/// вызов пришёл от самого xdg-desktop-portal, а не от произвольного приложения на шине
pub(crate) async fn from_portal(hdr: &zbus::message::Header<'_>, conn: &zbus::Connection) -> bool {
    let Some(sender) = hdr.sender() else { return false };
    portal_owner(conn).await.is_some_and(|o| o.as_str() == sender.as_str())
}

/// занять имя бэкенда на шине сеанса; не вышло — показ экрана и клавиши достанутся другому порталу.
/// cast — показ экрана (только под niri), keys — глобальные клавиши (shortcuts.rs: только у niri
/// и Hyprland); ни того ни другого — имя не занимаем
pub fn serve(tx: Sender<Msg>, cast: bool, keys: bool) {
    let cast = cast && std::env::var_os("NIRI_SOCKET").is_some();
    let keys = keys && crate::shortcuts::source().is_some();
    if !cast && !keys {
        return;
    }
    std::thread::spawn(move || {
        let built = zbus::blocking::connection::Builder::session()
            .and_then(|b| if cast { b.serve_at(PATH, ScreenCast { sessions: Arc::new(Mutex::new(HashMap::new())), tx: Arc::new(Mutex::new(tx)) }) } else { Ok(b) })
            .and_then(|b| if keys { b.serve_at(PATH, crate::shortcuts::backend()) } else { Ok(b) })
            .and_then(|b| b.name(NAME))
            .and_then(|b| b.build());
        match built {
            Ok(c) => {
                if keys {
                    crate::shortcuts::start(c.inner());
                }
                let _ = CONN.set(c);
            }
            Err(e) => eprintln!("yami-agents: {NAME}: {e}"),
        }
    });
}

/// объект сеанса портала: приложение закрывает его — останавливаем поток у niri
struct Session {
    sessions: Sessions,
    tx: Arc<Mutex<Sender<Msg>>>,
    key: String,
    id: Arc<()>,
    /// пока сеанс открыт, портал не перезапускается на новый бинарь
    _busy: crate::reload::Busy,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Session")]
impl Session {
    async fn close(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, #[zbus(connection)] conn: &zbus::Connection, #[zbus(object_server)] server: &zbus::ObjectServer) {
        if !from_portal(&hdr, conn).await {
            return;
        }
        let s = {
            let mut all = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if all.get(&self.key).is_none_or(|s| !Arc::ptr_eq(&s.id, &self.id)) {
                return;
            }
            all.remove(&self.key)
        };
        if let Some(s) = s {
            if s.pick_id > 0 {
                let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::CancelScreen(s.pick_id));
            }
            if let Some(m) = s.mutter {
                stop(conn, &m).await;
            }
        }
        let _ = server.remove::<Session, _>(self.key.as_str()).await;
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

async fn stop(conn: &zbus::Connection, m: &OwnedObjectPath) {
    let _ = conn.call_method(Some(MUTTER), m.as_str(), Some("org.gnome.Mutter.ScreenCast.Session"), "Stop", &()).await;
}

fn opt_u32(o: &HashMap<String, OwnedValue>, k: &str) -> Option<u32> {
    o.get(k).and_then(|v| u32::try_from(v).ok())
}

struct Started {
    mutter: OwnedObjectPath,
    node: u32,
    kind: u32,
    pos: Option<(i32, i32)>,
    size: Option<(i32, i32)>,
}

/// поток у niri: сеанс Mutter, запись монитора или окна, номер узла PipeWire.
/// Асинхронно на соединении портала: при таймауте MessageStream сбрасывается сам (убирает match rule и не течёт нить),
/// а .sender(MUTTER) не даёт чужому процессу подделать PipeWireStreamAdded.
async fn record(conn: &zbus::Connection, pick: &str, cursor: u32) -> Option<Started> {
    let (kind, rest) = pick.split_once(' ')?;
    let sc = zbus::Proxy::new(conn, MUTTER, "/org/gnome/Mutter/ScreenCast", MUTTER).await.ok()?;
    let sess: OwnedObjectPath = sc.call("CreateSession", &(HashMap::<&str, Value>::new(),)).await.ok()?;
    let sp = zbus::proxy::Builder::<zbus::Proxy>::new(conn)
        .destination(MUTTER).ok()?
        .path(sess.as_str()).ok()?
        .interface("org.gnome.Mutter.ScreenCast.Session").ok()?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build().await.ok()?;
    let started = record_stream(conn, &sp, kind, rest, cursor).await;
    if started.is_none() {
        let _ = sp.call_method("Stop", &()).await;
    }
    let (node, pos, size) = started?;
    Some(Started { mutter: sess, node, kind: if kind == "window" { 2 } else { 1 }, pos, size })
}

type Geometry = Option<(i32, i32)>;

async fn record_stream(conn: &zbus::Connection, session: &zbus::Proxy<'_>, kind: &str, rest: &str, cursor: u32) -> Option<(u32, Geometry, Geometry)> {
    use futures_util::StreamExt;
    // курсор портала → курсор Mutter: 1 скрыт → 0, 2 в кадре → 1, 4 метаданные → 2
    let cm: u32 = match cursor {
        1 => 0,
        4 => 2,
        _ => 1,
    };
    let try_record = |cm: u32| {
        async move {
            let mut props: HashMap<&str, Value> = HashMap::new();
            props.insert("cursor-mode", Value::from(cm));
            if kind == "window" {
                props.insert("window-id", Value::from(rest.parse::<u64>().ok()?));
                session.call::<_, _, OwnedObjectPath>("RecordWindow", &(props,)).await.ok()
            } else {
                session.call::<_, _, OwnedObjectPath>("RecordMonitor", &(rest, props)).await.ok()
            }
        }
    };
    // метаданные курсора умеют не все — тогда курсор в кадре
    let mut stream = try_record(cm).await;
    if stream.is_none() && cm == 2 {
        stream = try_record(1).await;
    }
    let stream = stream?;
    // сигнал о номере узла слушаем до Start, только от владельца MUTTER, ждём не дольше 5 с
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(MUTTER)
        .ok()?
        .interface("org.gnome.Mutter.ScreenCast.Stream")
        .ok()?
        .member("PipeWireStreamAdded")
        .ok()?
        .path(stream.as_str())
        .ok()?
        .build();
    let mut ms = zbus::MessageStream::for_match_rule(rule, conn, Some(4)).await.ok()?;
    session.call_method("Start", &()).await.ok()?;
    let wait_node = async {
        while let Some(m) = ms.next().await {
            if let Ok(m) = m {
                if let Ok(n) = m.body().deserialize::<u32>() {
                    return Some(n);
                }
            }
        }
        None
    };
    // отменяемый таймаут: при быстром ответе поток из пула blocking освобождается мгновенно (drop cancel_tx)
    let (cancel_tx, cancel_rx) = std::sync::mpsc::channel::<()>();
    let timeout = blocking::unblock(move || {
        let _ = cancel_rx.recv_timeout(std::time::Duration::from_secs(5));
    });
    futures_util::pin_mut!(wait_node, timeout);
    let node = match futures_util::future::select(wait_node, timeout).await {
        futures_util::future::Either::Left((n, _)) => n,
        futures_util::future::Either::Right(_) => None,
    };
    drop(cancel_tx);
    drop(ms);
    let node = node?;
    let st = zbus::proxy::Builder::<zbus::Proxy>::new(conn)
        .destination(MUTTER).ok()?
        .path(stream.as_str()).ok()?
        .interface("org.gnome.Mutter.ScreenCast.Stream").ok()?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build().await.ok()?;
    let params: HashMap<String, OwnedValue> = st.get_property("Parameters").await.unwrap_or_default();
    let pair = |k: &str| params.get(k).and_then(|v| <(i32, i32)>::try_from(v.try_clone().ok()?).ok());
    Some((node, pair("position"), pair("size")))
}

const MAX_SESSIONS: usize = 32;

#[zbus::interface(name = "org.freedesktop.impl.portal.ScreenCast")]
impl ScreenCast {
    #[allow(clippy::too_many_arguments)]
    async fn create_session(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, #[zbus(connection)] conn: &zbus::Connection, _handle: ObjectPath<'_>, session_handle: ObjectPath<'_>, _app_id: &str, _options: HashMap<String, OwnedValue>, #[zbus(object_server)] server: &zbus::ObjectServer) -> (u32, HashMap<String, OwnedValue>) {
        if !from_portal(&hdr, conn).await {
            return (2, HashMap::new());
        }
        let key = session_handle.to_string();
        let id = Arc::new(());
        let busy = crate::reload::Busy::take();
        {
            let mut all = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if all.len() >= MAX_SESSIONS || all.contains_key(&key) {
                return (2, HashMap::new());
            }
            all.insert(key.clone(), Sess { id: id.clone(), pick_id: 0, types: 1, cursor: 2, starting: false, mutter: None });
        }
        if !matches!(server.at(key.as_str(), Session { sessions: self.sessions.clone(), tx: self.tx.clone(), key: key.clone(), id: id.clone(), _busy: busy }).await, Ok(true)) {
            let mut all = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if all.get(&key).is_some_and(|s| Arc::ptr_eq(&s.id, &id)) {
                all.remove(&key);
            }
            return (2, HashMap::new());
        }
        let mut r = HashMap::new();
        if let Ok(v) = OwnedValue::try_from(Value::from(key)) {
            r.insert("session_id".to_string(), v);
        }
        (0, r)
    }

    async fn select_sources(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, #[zbus(connection)] conn: &zbus::Connection, _handle: ObjectPath<'_>, session_handle: ObjectPath<'_>, _app_id: &str, options: HashMap<String, OwnedValue>) -> (u32, HashMap<String, OwnedValue>) {
        if !from_portal(&hdr, conn).await {
            return (2, HashMap::new());
        }
        let mut all = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = all.get_mut(session_handle.as_str()) else { return (2, HashMap::new()) };
        s.types = opt_u32(&options, "types").map(|t| t & SOURCES).filter(|t| *t != 0).unwrap_or(1);
        s.cursor = opt_u32(&options, "cursor_mode").filter(|c| CURSORS & c != 0).unwrap_or(2);
        (0, HashMap::new())
    }

    #[allow(clippy::too_many_arguments)]
    async fn start(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, #[zbus(connection)] conn: &zbus::Connection, _handle: ObjectPath<'_>, session_handle: ObjectPath<'_>, _app_id: &str, _parent_window: &str, _options: HashMap<String, OwnedValue>) -> (u32, HashMap<String, OwnedValue>) {
        if !from_portal(&hdr, conn).await {
            return (2, HashMap::new());
        }
        let key = session_handle.to_string();
        let pick_id = PICK_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (id, types, cursor) = {
            let mut all = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = all.get_mut(&key) else { return (2, HashMap::new()) };
            if s.starting || s.mutter.is_some() {
                return (2, HashMap::new());
            }
            s.starting = true;
            s.pick_id = pick_id;
            (s.id.clone(), s.types, s.cursor)
        };
        let (ptx, prx) = async_channel::bounded(1);
        let sent = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::PickScreen(pick_id, types, ptx)).is_ok();
        let started = async {
            if !sent {
                return Err(2);
            }
            let pick = prx.recv().await.ok().flatten().ok_or(1u32)?;
            if self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(&key).is_none_or(|s| !Arc::ptr_eq(&s.id, &id)) {
                return Err(1);
            }
            record(conn, &pick, cursor).await.ok_or(2)
        }.await;
        let attached = {
            let mut all = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = all.get_mut(&key).filter(|s| Arc::ptr_eq(&s.id, &id)) {
                s.starting = false;
                s.mutter = started.as_ref().ok().map(|s| s.mutter.clone());
                true
            } else {
                false
            }
        };
        let started = match started {
            Ok(started) => started,
            Err(code) => return (code, HashMap::new()),
        };
        if !attached {
            // сеанс закрыли, пока выбирали экран — останавливаем поток у niri, чтобы не висел
            stop(conn, &started.mutter).await;
            return (1, HashMap::new());
        }
        let mut props: HashMap<String, OwnedValue> = HashMap::new();
        let mut put = |k: &str, v: Value| {
            if let Ok(v) = OwnedValue::try_from(v) {
                props.insert(k.to_string(), v);
            }
        };
        put("source_type", Value::from(started.kind));
        if let Some(p) = started.pos {
            put("position", Value::from(p));
        }
        if let Some(sz) = started.size {
            put("size", Value::from(sz));
        }
        let streams = vec![(started.node, props)];
        let mut r = HashMap::new();
        if let Ok(v) = OwnedValue::try_from(Value::from(streams)) {
            r.insert("streams".to_string(), v);
        }
        if let Ok(v) = OwnedValue::try_from(Value::from(0u32)) {
            r.insert("persist_mode".to_string(), v);
        }
        (0, r)
    }

    #[zbus(property)]
    fn available_source_types(&self) -> u32 {
        SOURCES
    }

    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 {
        CURSORS
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        5
    }
}
